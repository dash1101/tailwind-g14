//! Extra refresh rates on X11 (90/100/120/144 Hz).
//!
//! The panel is variable-refresh capable (58-165 Hz), so any rate in that range can be
//! produced the way FreeSync does it: keep the 165 Hz mode's pixel clock and horizontal
//! timing and lengthen the vertical blanking. These modes are added with xrandr at
//! startup (they vanish when the X server restarts). Wayland gets dynamic refresh
//! through adaptive sync instead.

use tokio::process::Command;

pub const TARGETS: [u32; 4] = [90, 100, 120, 144];

#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    pub output: String,
    pub clock_mhz: f64,
    pub h: [u32; 4],
    pub v: [u32; 4],
    pub hz: f64,
    pub flags: Vec<String>,
}

impl Timing {
    /// vtotal giving `hz` at the same pixel clock and htotal.
    pub fn vtotal_for(&self, hz: u32) -> u32 {
        (self.clock_mhz * 1e6 / (self.h[3] as f64 * hz as f64)).round() as u32
    }
}

fn nums(line: &str, keys: &[&str]) -> Option<Vec<u32>> {
    let w: Vec<&str> = line.split_whitespace().collect();
    keys.iter().map(|k| w.iter().position(|x| x == k).and_then(|i| w.get(i + 1)?.parse().ok())).collect()
}

/// From `xrandr --verbose`: the connected eDP output, whether it is VRR capable, and
/// the timing of its fastest mode at the native resolution.
pub fn parse(verbose: &str) -> Option<(Timing, bool)> {
    let mut lines = verbose.lines().peekable();
    let mut output = None;
    let mut vrr = false;
    let mut best: Option<Timing> = None;
    while let Some(l) = lines.next() {
        if !l.starts_with(char::is_whitespace) {
            if output.is_some() {
                break; // past the eDP section
            }
            if l.starts_with("eDP") && l.contains(" connected") {
                output = Some(l.split_whitespace().next()?.to_string());
            }
            continue;
        }
        if output.is_none() {
            continue;
        }
        let t = l.trim();
        if t.starts_with("vrr_capable:") {
            vrr = t.ends_with('1');
        }
        // "2560x1600 (0x5c) 777.330MHz -HSync -VSync *current +preferred"
        let w: Vec<&str> = t.split_whitespace().collect();
        if w.len() >= 3 && w[1].starts_with("(0x") && w[2].ends_with("MHz") {
            let (Some(h), Some(v)) = (lines.next(), lines.next()) else { break };
            let h = nums(h, &["width", "start", "end", "total"])?;
            let vv = nums(v, &["height", "start", "end", "total"])?;
            let hz: f64 = v.split_whitespace().find_map(|x| x.strip_suffix("Hz")?.parse().ok())?;
            let cand = Timing {
                output: output.clone()?,
                clock_mhz: w[2].trim_end_matches("MHz").parse().ok()?,
                h: [h[0], h[1], h[2], h[3]],
                v: [vv[0], vv[1], vv[2], vv[3]],
                hz,
                flags: w[3..].iter().filter(|f| f.ends_with("Sync")).map(|f| f.to_lowercase()).collect(),
            };
            // largest resolution first, then highest refresh
            let key = |t: &Timing| (t.h[0] * t.v[0], t.hz);
            if best.as_ref().is_none_or(|b| key(&cand) > key(b)) {
                best = Some(cand);
            }
        }
    }
    best.map(|b| (b, vrr))
}

/// Add the missing rates. `existing` are the rates KScreen already lists at the native size.
pub async fn ensure(existing: &[u32]) {
    if std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("x11") {
        return;
    }
    let Ok(out) = Command::new("xrandr").arg("--verbose").output().await else { return };
    let Some((t, vrr)) = parse(&String::from_utf8_lossy(&out.stdout)) else { return };
    if !vrr {
        return; // only stretch timings on panels that declare variable refresh
    }
    for hz in TARGETS {
        if existing.contains(&hz) || hz as f64 >= t.hz - 1.0 {
            continue;
        }
        let name = format!("{}x{}_{hz}", t.h[0], t.v[0]);
        let mut args = vec!["--newmode".to_string(), name.clone(), format!("{:.3}", t.clock_mhz)];
        args.extend(t.h.iter().map(u32::to_string));
        args.extend([t.v[0], t.v[1], t.v[2], t.vtotal_for(hz)].iter().map(u32::to_string));
        args.extend(t.flags.iter().cloned());
        // --newmode fails harmlessly if the mode exists from an earlier run
        let _ = Command::new("xrandr").args(&args).output().await;
        match Command::new("xrandr").args(["--addmode", &t.output, &name]).output().await {
            Ok(o) if o.status.success() => eprintln!("tailwind-g14-tray: added {name}"),
            Ok(o) => eprintln!("tailwind-g14-tray: xrandr --addmode {name}: {}", String::from_utf8_lossy(&o.stderr).trim()),
            Err(e) => eprintln!("tailwind-g14-tray: xrandr: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Screen 0: minimum 320 x 200
eDP connected primary 2560x1600+0+0 (0x5c) normal
\tIdentifier: 0x52
\tvrr_capable: 1 
\t\trange: (0, 1)
  2560x1600 (0x5c) 777.330MHz -HSync -VSync *current +preferred
        h: width  2560 start 2608 end 2640 total 2720 skew    0 clock 285.78KHz
        v: height 1600 start 1603 end 1609 total 1732           clock 165.00Hz
  2560x1600 (0x5d) 282.670MHz +HSync -VSync +preferred
        h: width  2560 start 2608 end 2640 total 2720 skew    0 clock 103.92KHz
        v: height 1600 start 1603 end 1609 total 1732           clock  60.00Hz
  1920x1200 (0x5e) 777.330MHz -HSync -VSync
        h: width  1920 start 2608 end 2640 total 2720 skew    0 clock 285.78KHz
        v: height 1200 start 1603 end 1609 total 1732           clock 165.00Hz
DisplayPort-0 disconnected (normal left inverted right x axis y axis)
";

    #[test]
    fn picks_fastest_native_mode() {
        let (t, vrr) = parse(SAMPLE).unwrap();
        assert!(vrr);
        assert_eq!(t.output, "eDP");
        assert_eq!((t.h[0], t.v[0], t.v[3]), (2560, 1600, 1732));
        assert!((t.hz - 165.0).abs() < 0.01);
        assert_eq!(t.flags, ["-hsync", "-vsync"]);
    }

    #[test]
    fn stretched_vblank_gives_target_rates() {
        let (t, _) = parse(SAMPLE).unwrap();
        for hz in TARGETS {
            let vt = t.vtotal_for(hz);
            let real = t.clock_mhz * 1e6 / (2720.0 * vt as f64);
            assert!((real - hz as f64).abs() < 0.1, "{hz}: {real}");
            assert!(vt > 1732);
        }
        assert_eq!(t.vtotal_for(120), 2382);
    }
}
