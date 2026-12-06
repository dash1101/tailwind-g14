//! Volume for the touchpad gestures: set directly through PipeWire (wpctl), so there is
//! no volume-key feedback click, and shown with Plasma's own volume OSD.

use tokio::process::Command;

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

/// Change by `steps` x `pct_per_step` (negative = down), capped at 100 %. Turning it up
/// unmutes, like the volume keys. Returns the new state.
pub async fn step(steps: i32, pct_per_step: u32) -> Result<(u32, bool), String> {
    if steps > 0 {
        wpctl(&["set-mute", SINK, "0"]).await?;
    }
    let delta = steps.unsigned_abs() * pct_per_step;
    let arg = format!("{delta}%{}", if steps > 0 { "+" } else { "-" });
    wpctl(&["set-volume", "-l", "1.0", SINK, &arg]).await?;
    get().await
}

pub async fn toggle_mute() -> Result<(u32, bool), String> {
    wpctl(&["set-mute", SINK, "toggle"]).await?;
    get().await
}

#[cfg(test)]
mod tests {
    use super::parse_volume;

    #[test]
    fn parses_wpctl_output() {
        assert_eq!(parse_volume("Volume: 0.42\n"), Some((42, false)));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]\n"), Some((100, true)));
        assert_eq!(parse_volume("garbage"), None);
    }
}
