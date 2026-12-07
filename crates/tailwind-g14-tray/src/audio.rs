//! Volume for the touchpad gestures: set directly through PipeWire (wpctl), so there is
//! no volume-key feedback click, and shown with Plasma's own volume OSD.
//!
//! Swipes arrive as many small steps a second. They go to one task ([`spawn`]) that adds up
//! whatever arrived while the previous change was being applied and sets the total in one
//! go, with the popup updated first: the volume keeps up with the fingers instead of
//! queueing three wpctl runs per step behind them.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::mpsc;

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

async fn wpctl(args: &[&str]) -> Result<String, String> {
    let out = Command::new("wpctl").args(args).output().await.map_err(|e| format!("wpctl: {e}"))?;
    if !out.status.success() {
        return Err(format!("wpctl {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// "Volume: 0.42" / "Volume: 0.42 [MUTED]" -> (42, muted)
pub fn parse_volume(s: &str) -> Option<(u32, bool)> {
    let v: f64 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some(((v * 100.0).round() as u32, s.contains("[MUTED]")))
}

pub async fn get() -> Result<(u32, bool), String> {
    parse_volume(&wpctl(&["get-volume", SINK]).await?).ok_or_else(|| "cannot read the volume".into())
}

pub async fn toggle_mute() -> Result<(u32, bool), String> {
    wpctl(&["set-mute", SINK, "toggle"]).await?;
    get().await
}

/// `steps` x `step` % from `cur`, landing on multiples of `step` (43 % +2 -> 44 %, like
/// Windows), within 0-100 %.
pub fn snap(cur: u32, steps: i32, step: u32) -> u32 {
    let (c, s) = (cur as i64, step.max(1) as i64);
    let base = if steps > 0 { c.div_euclid(s) * s } else { (c + s - 1).div_euclid(s) * s };
    (base + steps as i64 * s).clamp(0, 100) as u32
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GestureCfg {
    pub step: u32,
    pub swipe: bool,
    pub tap: bool,
}

pub enum VolCmd {
    Step(i32),
    Mute,
}

/// Plasma's volume popup (0 shows as muted).
async fn osd(sess: &zbus::Connection, pct: u32, muted: bool) {
    let _ = sess
        .call_method(Some("org.kde.plasmashell"), "/org/kde/osdService", Some("org.kde.osdService"), "volumeChanged", &(if muted { 0 } else { pct as i32 }))
        .await;
}

/// The gesture volume task; send it steps and mute toggles.
pub fn spawn(sess: zbus::Connection, cfg: Arc<Mutex<GestureCfg>>) -> mpsc::UnboundedSender<VolCmd> {
    let (tx, mut rx) = mpsc::unbounded_channel::<VolCmd>();
    tokio::spawn(async move {
        // What we last set; trusted for a moment (other apps may change the volume too).
        let mut known: Option<(u32, bool, Instant)> = None;
        while let Some(first) = rx.recv().await {
            let c = *cfg.lock().unwrap();
            let (mut steps, mut mute) = (0i32, false);
            let mut take = |m: VolCmd| match m {
                VolCmd::Step(n) => steps += n,
                VolCmd::Mute => mute = !mute,
            };
            take(first);
            while let Ok(m) = rx.try_recv() {
                take(m);
            }
            if mute && c.tap {
                match toggle_mute().await {
                    Ok((v, m)) => {
                        osd(&sess, v, m).await;
                        known = Some((v, m, Instant::now()));
                    }
                    Err(e) => eprintln!("tailwind-g14-tray: {e}"),
                }
            }
            if steps == 0 || !c.swipe {
                continue;
            }
            let (cur, muted) = match known {
                Some((v, m, t)) if t.elapsed() < Duration::from_secs(2) => (v, m),
                _ => match get().await {
                    Ok(x) => x,
                    Err(e) => {
                        eprintln!("tailwind-g14-tray: {e}");
                        continue;
                    }
                },
            };
            let target = snap(cur, steps, c.step);
            // Turning it up unmutes, like the volume keys; down while muted stays muted.
            let muted_after = muted && steps < 0;
            osd(&sess, target, muted_after).await;
            let r = async {
                if muted && steps > 0 {
                    wpctl(&["set-mute", SINK, "0"]).await?;
                }
                wpctl(&["set-volume", "-l", "1.0", SINK, &format!("{:.2}", target as f64 / 100.0)]).await
            }
            .await;
            match r {
                Ok(_) => known = Some((target, muted_after, Instant::now())),
                Err(e) => {
                    eprintln!("tailwind-g14-tray: {e}");
                    known = None;
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::{parse_volume, snap};

    #[test]
    fn snaps_to_the_step_grid() {
        assert_eq!(snap(43, 1, 2), 44);
        assert_eq!(snap(44, 1, 2), 46);
        assert_eq!(snap(43, -1, 2), 42);
        assert_eq!(snap(44, -1, 2), 42);
        assert_eq!(snap(44, 3, 2), 50);
        assert_eq!(snap(99, 1, 5), 100);
        assert_eq!(snap(100, 4, 2), 100);
        assert_eq!(snap(1, -1, 2), 0);
        assert_eq!(snap(0, -3, 5), 0);
    }

    #[test]
    fn parses_wpctl_output() {
        assert_eq!(parse_volume("Volume: 0.42\n"), Some((42, false)));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]\n"), Some((100, true)));
        assert_eq!(parse_volume("garbage"), None);
    }
}
