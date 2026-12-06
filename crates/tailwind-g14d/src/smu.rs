//! Power limits below the firmware's minimum (PL1 15 W, PL2 25 W, PL3 35 W on the
//! GA402X), set directly in the CPU's SMU with RyzenAdj, like G-Helper does on Windows.
//!
//! Mapping (as G-Helper): PL1/SPL -> STAPM limit, PL2/sPPT -> slow limit, PL3/fPPT ->
//! fast limit. The firmware's own limit writes and profile switches override these, so
//! the daemon re-sends them after every reconcile and every 10 s while in use.
//! RyzenAdj can't read the limits back without /dev/mem access (iomem=relaxed), so this
//! is write-only.

use tailwind_hw::Sysfs;
use std::process::Command;

/// Installed by packaging/install.sh (built from FlyGoat/RyzenAdj v0.19.0).
pub const RYZENADJ: &str = "/usr/local/libexec/tailwind-g14/ryzenadj";
/// Never accepted below this, whatever the UI sends.
pub const FLOOR_W: u32 = 5;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub stapm_w: Option<u32>,
    pub slow_w: Option<u32>,
    pub fast_w: Option<u32>,
}

impl Limits {
    pub fn is_empty(&self) -> bool {
        self.stapm_w.is_none() && self.slow_w.is_none() && self.fast_w.is_none()
    }

    fn args(&self) -> Vec<String> {
        let mut a = Vec::new();
        for (flag, w) in [("--stapm-limit", self.stapm_w), ("--slow-limit", self.slow_w), ("--fast-limit", self.fast_w)] {
            if let Some(w) = w {
                a.push(format!("{flag}={}", w.max(FLOOR_W) * 1000));
            }
        }
        a
    }
}

pub fn available(fs: &Sysfs) -> bool {
    fs.path(RYZENADJ).is_file()
}

pub fn apply(fs: &Sysfs, l: &Limits) -> Result<(), String> {
    if l.is_empty() {
        return Ok(());
    }
    if !available(fs) {
        return Err(format!("limits below the firmware minimum need RyzenAdj ({RYZENADJ} is missing)"));
    }
    if fs.is_dry_run() {
        eprintln!("tailwind-g14d: [dry-run] would run ryzenadj {}", l.args().join(" "));
        return Ok(());
    }
    let out = Command::new(fs.path(RYZENADJ)).args(l.args()).output().map_err(|e| format!("ryzenadj: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let ok = text.matches("Successfully set").count();
    if !out.status.success() || ok != l.args().len() {
        return Err(format!(
            "ryzenadj set {ok} of {} limits: {}{}",
            l.args().len(),
            text.trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}
