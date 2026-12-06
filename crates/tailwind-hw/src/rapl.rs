//! CPU package energy (RAPL, `intel-rapl:0` also on AMD): processor cores, Radeon
//! graphics and the SoC. Root-only since the PLATYPUS fixes, so tailwind-g14d reads it.

use crate::Sysfs;

const PKG: &str = "/sys/class/powercap/intel-rapl:0";

/// (energy in microjoules, counter range for wrap-around)
pub fn energy_uj(fs: &Sysfs) -> Option<(u64, u64)> {
    Some((fs.read_parse(format!("{PKG}/energy_uj")).ok()?, fs.read_parse(format!("{PKG}/max_energy_range_uj")).ok()?))
}

/// Average watts between two readings `dt_s` apart.
pub fn watts(before: (u64, u64), after: (u64, u64), dt_s: f64) -> Option<f64> {
    if dt_s <= 0.0 {
        return None;
    }
    let delta = if after.0 >= before.0 { after.0 - before.0 } else { after.1 - before.0 + after.0 };
    Some(delta as f64 / 1e6 / dt_s)
}

#[cfg(test)]
mod tests {
    #[test]
    fn handles_wrap() {
        assert_eq!(super::watts((100, 1000), (300, 1000), 2.0), Some(0.0001));
        assert_eq!(super::watts((900, 1000), (100, 1000), 1.0), Some(0.0002));
    }
}
