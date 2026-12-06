//! Temperatures and fan speeds from hwmon. The dGPU temperature is deliberately not
//! read: querying it would wake the GPU from D3.

use crate::{error::Result, Sysfs};
use serde::{Deserialize, Serialize};

const HWMON: &str = "/sys/class/hwmon";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fan {
    pub label: String,
    pub rpm: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Thermal {
    /// k10temp Tctl, °C
    pub cpu_c: Option<f64>,
    /// amdgpu edge, °C
    pub igpu_c: Option<f64>,
    pub fans: Vec<Fan>,
}

fn hwmon_named(fs: &Sysfs, name: &str) -> Result<Option<String>> {
    for h in fs.list(HWMON)? {
        if fs.read_opt(format!("{HWMON}/{h}/name"))?.as_deref() == Some(name) {
            return Ok(Some(format!("{HWMON}/{h}")));
        }
    }
    Ok(None)
}

fn temp(fs: &Sysfs, hwmon: &str) -> Result<Option<f64>> {
    Ok(match hwmon_named(fs, hwmon)? {
        Some(d) => fs.read_parse_opt::<i64>(format!("{d}/temp1_input"))?.map(|m| m as f64 / 1000.0),
        None => None,
    })
}

pub fn read(fs: &Sysfs) -> Result<Thermal> {
    let mut fans = Vec::new();
    if let Some(d) = hwmon_named(fs, "asus")? {
        for i in 1..=3 {
            if let Some(rpm) = fs.read_parse_opt::<u32>(format!("{d}/fan{i}_input"))? {
                let label = fs.read_opt(format!("{d}/fan{i}_label"))?.unwrap_or_else(|| format!("fan{i}"));
                fans.push(Fan { label, rpm });
            }
        }
    }
    Ok(Thermal { cpu_c: temp(fs, "k10temp")?, igpu_c: temp(fs, "amdgpu")?, fans })
}
