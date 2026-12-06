//! CPU frequency policy: amd-pstate mode, energy-performance preference (EPP), boost.

use crate::{
    error::{HwError, Result},
    Sysfs,
};
use serde::{Deserialize, Serialize};

const CPU: &str = "/sys/devices/system/cpu";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cpu {
    /// amd-pstate mode: "active", "passive", "guided" (None if not amd-pstate)
    pub pstate_mode: Option<String>,
    pub governor: Option<String>,
    /// EPP of cpu0 (all CPUs are set together)
    pub epp: Option<String>,
    pub epp_choices: Vec<String>,
    pub boost: Option<bool>,
    pub max_mhz: Option<u32>,
}

fn cpu_dirs(fs: &Sysfs) -> Result<Vec<String>> {
    Ok(fs
        .list(CPU)?
        .into_iter()
        .filter(|n| n.strip_prefix("cpu").is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit())))
        .map(|n| format!("{CPU}/{n}/cpufreq"))
        .filter(|d| fs.exists(d))
        .collect())
}

pub fn read(fs: &Sysfs) -> Result<Cpu> {
    let c0 = format!("{CPU}/cpu0/cpufreq");
    Ok(Cpu {
        pstate_mode: fs.read_opt(format!("{CPU}/amd_pstate/status"))?,
        governor: fs.read_opt(format!("{c0}/scaling_governor"))?,
        epp: fs.read_opt(format!("{c0}/energy_performance_preference"))?,
        epp_choices: fs
            .read_opt(format!("{c0}/energy_performance_available_preferences"))?
            .map(|s| s.split_whitespace().map(String::from).collect())
            .unwrap_or_default(),
        // Newer kernels have per-policy boost, which power-profiles-daemon flips; the
        // global file can say "on" while every policy has it off.
        boost: match fs.read_opt(format!("{c0}/boost"))? {
            Some(v) => Some(v == "1"),
            None => fs.read_opt(format!("{CPU}/cpufreq/boost"))?.map(|s| s == "1"),
        },
        max_mhz: fs.read_parse_opt::<u32>(format!("{c0}/cpuinfo_max_freq"))?.map(|khz| khz / 1000),
    })
}

/// Set EPP on every CPU. amd-pstate rejects EPP changes while the governor is
/// "performance", so that is reported as an error rather than half-applied.
pub fn set_epp(fs: &Sysfs, epp: &str) -> Result<()> {
    let cur = read(fs)?;
    if cur.epp_choices.is_empty() {
        return Err(HwError::Unsupported("energy performance preference"));
    }
    if !cur.epp_choices.iter().any(|c| c == epp) || epp == "default" {
        return Err(HwError::Invalid { what: "EPP", value: epp.into(), allowed: cur.epp_choices.join(" ") });
    }
    if cur.governor.as_deref() == Some("performance") && epp != "performance" {
        return Err(HwError::Unsafe(
            "governor is 'performance', which pins EPP; switch governor to 'powersave' first".into(),
        ));
    }
    for d in cpu_dirs(fs)? {
        fs.write(format!("{d}/energy_performance_preference"), epp)?;
    }
    Ok(())
}

/// Turn turbo boost on/off: per policy where the kernel offers it, else globally.
/// The global switch must be on for per-policy boost to take effect.
pub fn set_boost(fs: &Sysfs, on: bool) -> Result<()> {
    let v = if on { "1" } else { "0" };
    let global = format!("{CPU}/cpufreq/boost");
    let per_policy: Vec<String> =
        cpu_dirs(fs)?.into_iter().map(|d| format!("{d}/boost")).filter(|p| fs.exists(p)).collect();
    if per_policy.is_empty() {
        if !fs.exists(&global) {
            return Err(HwError::Unsupported("CPU boost control"));
        }
        return fs.write(global, v);
    }
    if on && fs.read_opt(&global)?.as_deref() == Some("0") {
        fs.write(&global, "1")?;
    }
    for p in per_policy {
        fs.write(p, v)?;
    }
    Ok(())
}
