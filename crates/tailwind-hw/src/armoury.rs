//! ASUS firmware attributes (`/sys/class/firmware-attributes/asus-armoury`):
//! power limits (PPT), panel overdrive, NVIDIA temperature target, and the GPU
//! switches. Ranges reported by the firmware change with the platform profile and
//! AC state, so they are re-read before every write.

use crate::{
    error::{HwError, Result},
    Sysfs,
};
use serde::{Deserialize, Serialize};

pub const BASE: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";

pub const PPT_PL1: &str = "ppt_pl1_spl";
pub const PPT_PL2: &str = "ppt_pl2_sppt";
pub const PPT_PL3: &str = "ppt_pl3_fppt";
pub const PANEL_OVERDRIVE: &str = "panel_overdrive";
pub const NV_TEMP_TARGET: &str = "nv_temp_target";
pub const DGPU_DISABLE: &str = "dgpu_disable";
pub const GPU_MUX_MODE: &str = "gpu_mux_mode";

/// Attributes that can cut the panel off from its GPU. Only [`crate::gpu`] may write them.
const GUARDED: &[&str] = &[DGPU_DISABLE, GPU_MUX_MODE];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attr {
    pub name: String,
    pub current: String,
    pub default: Option<String>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub possible: Vec<String>,
}

impl Attr {
    pub fn current_i64(&self) -> Option<i64> {
        self.current.parse().ok()
    }

    fn check(&self, value: &str) -> Result<()> {
        if let (Some(min), Some(max)) = (self.min, self.max) {
            return match value.parse::<i64>() {
                Ok(v) if (min..=max).contains(&v) => Ok(()),
                _ => Err(HwError::Invalid {
                    what: "firmware attribute",
                    value: value.into(),
                    allowed: format!("{} {min}-{max}", self.name),
                }),
            };
        }
        if !self.possible.is_empty() && !self.possible.iter().any(|p| p == value) {
            return Err(HwError::Invalid {
                what: "firmware attribute",
                value: value.into(),
                allowed: format!("{} {}", self.name, self.possible.join("/")),
            });
        }
        Ok(())
    }
}

pub fn available(fs: &Sysfs) -> bool {
    fs.exists(BASE)
}

pub fn list(fs: &Sysfs) -> Result<Vec<String>> {
    fs.list(BASE)
}

pub fn attr(fs: &Sysfs, name: &str) -> Result<Option<Attr>> {
    let d = format!("{BASE}/{name}");
    let Some(current) = fs.read_opt(format!("{d}/current_value"))? else {
        return Ok(None);
    };
    Ok(Some(Attr {
        current,
        default: fs.read_opt(format!("{d}/default_value"))?,
        min: fs.read_parse_opt(format!("{d}/min_value"))?,
        max: fs.read_parse_opt(format!("{d}/max_value"))?,
        possible: fs
            .read_opt(format!("{d}/possible_values"))?
            .map(|s| s.split(';').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect())
            .unwrap_or_default(),
        name: name.to_string(),
    }))
}

/// Write an attribute after validating against the firmware's current range.
pub fn set(fs: &Sysfs, name: &str, value: &str) -> Result<()> {
    if GUARDED.contains(&name) {
        return Err(HwError::Unsafe(format!("{name} must be changed through the gpu module")));
    }
    set_unguarded(fs, name, value)
}

pub(crate) fn set_unguarded(fs: &Sysfs, name: &str, value: &str) -> Result<()> {
    let a = attr(fs, name)?.ok_or(HwError::Unsupported("firmware attribute"))?;
    a.check(value)?;
    fs.write(format!("{BASE}/{name}/current_value"), value)
}
