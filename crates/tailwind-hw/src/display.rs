//! Panel backlight. Which device actually drives the panel depends on whether the
//! dGPU was enabled at boot (`nvidia_wmi_ec_backlight`) or not (`amdgpu_bl0`).

use crate::{error::Result, Sysfs};
use serde::{Deserialize, Serialize};

const BL: &str = "/sys/class/backlight";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Backlight {
    pub name: String,
    /// "raw", "platform" or "firmware"
    pub kind: Option<String>,
    pub brightness: u32,
    pub max: u32,
}

impl Backlight {
    pub fn percent(&self) -> f64 {
        if self.max == 0 {
            0.0
        } else {
            self.brightness as f64 / self.max as f64 * 100.0
        }
    }
}

pub fn backlights(fs: &Sysfs) -> Result<Vec<Backlight>> {
    let mut out = Vec::new();
    for name in fs.list(BL)? {
        let d = format!("{BL}/{name}");
        let (Some(brightness), Some(max)) =
            (fs.read_parse_opt(format!("{d}/brightness"))?, fs.read_parse_opt(format!("{d}/max_brightness"))?)
        else {
            continue;
        };
        out.push(Backlight { kind: fs.read_opt(format!("{d}/type"))?, brightness, max, name });
    }
    Ok(out)
}
