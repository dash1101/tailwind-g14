//! Custom fan curves (asus-wmi hwmon `asus_custom_fan_curve`): 8 points of
//! (temperature °C, PWM 0-255) for the CPU fan (pwm1) and GPU fan (pwm2).
//!
//! Firmware behaviour on the GA402X, measured:
//! - `pwmN_enable` 1 = custom curve, 2 = the profile's built-in curve. Changing the
//!   platform profile switches custom curves off again (enable back to 2), so the
//!   daemon re-applies them after every profile change and resume.
//! - With enable = 2 the points read back the built-in curve of the current profile.
//! - PPT limits can only be written while a custom curve is active (asus-armoury:
//!   "PPT change requires an active fan curve on this model").

use crate::{
    error::{HwError, Result},
    Sysfs,
};
use serde::{Deserialize, Serialize};

pub const POINTS: usize = 8;
const HWMON: &str = "/sys/class/hwmon";
const NAME: &str = "asus_custom_fan_curve";

/// Lowest PWM allowed at or above [`HOT_C`], and at the last point.
pub const HOT_C: u8 = 85;
pub const HOT_MIN_PWM: u8 = 51; // 20 %
pub const LAST_MIN_PWM: u8 = 77; // 30 %
pub const TEMP_RANGE: std::ops::RangeInclusive<u8> = 20..=105;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fan {
    Cpu,
    Gpu,
}

impl Fan {
    pub const ALL: [Fan; 2] = [Fan::Cpu, Fan::Gpu];

    fn index(self) -> u8 {
        match self {
            Fan::Cpu => 1,
            Fan::Gpu => 2,
        }
    }
}

/// (°C, PWM 0-255), serialized as `[temp, pwm]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point(pub u8, pub u8);

pub type Curve = [Point; POINTS];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FanCurve {
    pub fan: Fan,
    pub points: Curve,
    /// Custom curve active (false: the profile's built-in curve, shown in `points`).
    pub custom: bool,
}

fn dir(fs: &Sysfs) -> Result<Option<String>> {
    for h in fs.list(HWMON)? {
        let d = format!("{HWMON}/{h}");
        if fs.read_opt(format!("{d}/name"))?.as_deref() == Some(NAME) {
            return Ok(Some(d));
        }
    }
    Ok(None)
}

fn read_one(fs: &Sysfs, d: &str, fan: Fan) -> Result<Option<FanCurve>> {
    let n = fan.index();
    let Some(enable) = fs.read_parse_opt::<u8>(format!("{d}/pwm{n}_enable"))? else { return Ok(None) };
    let mut points = [Point(0, 0); POINTS];
    for (i, p) in points.iter_mut().enumerate() {
        let k = i + 1;
        *p = Point(
            fs.read_parse(format!("{d}/pwm{n}_auto_point{k}_temp"))?,
            fs.read_parse(format!("{d}/pwm{n}_auto_point{k}_pwm"))?,
        );
    }
    Ok(Some(FanCurve { fan, points, custom: enable == 1 }))
}

/// Both curves, or empty if the firmware has no custom fan curve support.
pub fn read(fs: &Sysfs) -> Result<Vec<FanCurve>> {
    let Some(d) = dir(fs)? else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for fan in Fan::ALL {
        out.extend(read_one(fs, &d, fan)?);
    }
    Ok(out)
}

/// Reject curves that could let the machine cook: temperatures must rise, PWM must not
/// fall, and the hot end must keep the fan meaningfully on.
pub fn validate(c: &Curve) -> Result<()> {
    let bad = |why: String| Err(HwError::Invalid { what: "fan curve", value: format_curve(c), allowed: why });
    for (i, p) in c.iter().enumerate() {
        if !TEMP_RANGE.contains(&p.0) {
            return bad(format!("temperatures {}-{} °C", TEMP_RANGE.start(), TEMP_RANGE.end()));
        }
        if i > 0 {
            if p.0 <= c[i - 1].0 {
                return bad("temperatures rising from point to point".into());
            }
            if p.1 < c[i - 1].1 {
                return bad("fan speed never dropping as temperature rises".into());
            }
        }
        if p.0 >= HOT_C && p.1 < HOT_MIN_PWM {
            return bad(format!("at least {} % fan from {HOT_C} °C", pct(HOT_MIN_PWM)));
        }
    }
    if c[POINTS - 1].1 < LAST_MIN_PWM {
        return bad(format!("at least {} % fan at the last point", pct(LAST_MIN_PWM)));
    }
    Ok(())
}

fn pct(pwm: u8) -> u32 {
    (pwm as u32 * 100 + 127) / 255
}

fn format_curve(c: &Curve) -> String {
    c.iter().map(|p| format!("{}°C:{}%", p.0, pct(p.1))).collect::<Vec<_>>().join(" ")
}

/// Write `curve` and switch the fan to it.
pub fn apply(fs: &Sysfs, fan: Fan, curve: &Curve) -> Result<()> {
    validate(curve)?;
    let d = dir(fs)?.ok_or(HwError::Unsupported("custom fan curves"))?;
    let n = fan.index();
    for (i, p) in curve.iter().enumerate() {
        let k = i + 1;
        fs.write(format!("{d}/pwm{n}_auto_point{k}_temp"), &p.0.to_string())?;
        fs.write(format!("{d}/pwm{n}_auto_point{k}_pwm"), &p.1.to_string())?;
    }
    fs.write(format!("{d}/pwm{n}_enable"), "1")
}

/// Make the curve currently loaded (the built-in one, when not custom) the active
/// custom curve, without changing its points.
pub fn activate(fs: &Sysfs, fan: Fan) -> Result<()> {
    let d = dir(fs)?.ok_or(HwError::Unsupported("custom fan curves"))?;
    fs.write(format!("{d}/pwm{}_enable", fan.index()), "1")
}

/// Back to the platform profile's built-in curve.
pub fn use_builtin(fs: &Sysfs, fan: Fan) -> Result<()> {
    let d = dir(fs)?.ok_or(HwError::Unsupported("custom fan curves"))?;
    fs.write(format!("{d}/pwm{}_enable", fan.index()), "2")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(p: [(u8, u8); 8]) -> Curve {
        p.map(|(t, w)| Point(t, w))
    }

    const FACTORY: [(u8, u8); 8] =
        [(50, 2), (55, 33), (60, 76), (64, 81), (74, 112), (78, 130), (82, 150), (97, 255)];

    #[test]
    fn factory_curve_is_valid() {
        validate(&c(FACTORY)).unwrap();
    }

    #[test]
    fn rejects_unsafe_curves() {
        let mut f = FACTORY;
        f[7] = (97, 60);
        assert!(validate(&c(f)).is_err(), "weak at the top");
        let mut f = FACTORY;
        f[3] = (59, 81);
        assert!(validate(&c(f)).is_err(), "temperature not rising");
        let mut f = FACTORY;
        f[4] = (74, 70);
        assert!(validate(&c(f)).is_err(), "pwm drops");
        // Quiet curves down to the floors are allowed: 24 % at 88 °C, 39 % at the top.
        let quiet = [(40, 0), (50, 10), (60, 20), (70, 30), (80, 40), (88, 60), (95, 80), (100, 100)];
        validate(&c(quiet)).unwrap();
        let mut f = quiet;
        f[5] = (88, 45); // 18 %
        assert!(validate(&c(f)).is_err(), "too slow when hot");
        let mut f = FACTORY;
        f[7] = (110, 255);
        assert!(validate(&c(f)).is_err(), "out of range");
    }
}
