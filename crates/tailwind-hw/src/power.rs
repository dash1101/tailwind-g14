//! AC adapter and battery (`/sys/class/power_supply`).

use crate::{
    error::{HwError, Result},
    Sysfs,
};
use serde::{Deserialize, Serialize};

const PS: &str = "/sys/class/power_supply";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Battery {
    pub name: String,
    /// "Charging", "Discharging", "Full", "Not charging"
    pub status: String,
    pub capacity_pct: u8,
    /// Positive while charging or discharging; the sign is in `status`.
    pub power_w: Option<f64>,
    pub energy_wh: Option<f64>,
    pub energy_full_wh: Option<f64>,
    pub energy_design_wh: Option<f64>,
    pub cycles: Option<u32>,
    /// `charge_control_end_threshold`, percent
    pub charge_limit_pct: Option<u8>,
    #[serde(default)]
    pub voltage_v: Option<f64>,
}

/// What is charging the laptop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Charger {
    /// "USB-C" or "AC adapter"
    pub kind: String,
    /// e.g. "PD", "PD_PPS" for USB-C Power Delivery
    pub protocol: Option<String>,
    pub current_a: Option<f64>,
    pub voltage_v: Option<f64>,
    /// Only when the charger reports both voltage and current.
    pub power_w: Option<f64>,
}

/// The connected charger, if any. USB-C supplies come from UCSI; the barrel adapter
/// only reports that it is online.
pub fn charger(fs: &Sysfs) -> Result<Option<Charger>> {
    for u in supplies_of_type(fs, "USB")? {
        let d = format!("{PS}/{u}");
        if fs.read_opt(format!("{d}/online"))?.as_deref() != Some("1") {
            continue;
        }
        let micro = |f: &str| -> Result<Option<f64>> {
            Ok(fs.read_parse_opt::<i64>(format!("{d}/{f}"))?.map(|v| v as f64 / 1e6).filter(|v| *v > 0.0))
        };
        let (current_a, voltage_v) = (micro("current_now")?, micro("voltage_now")?);
        // usb_type looks like "C [PD] PD_PPS": the bracketed one is in use
        let protocol = fs
            .read_opt(format!("{d}/usb_type"))?
            .and_then(|t| t.split_whitespace().find(|w| w.starts_with('[')).map(|w| w.trim_matches(['[', ']']).to_string()));
        return Ok(Some(Charger {
            kind: "USB-C".into(),
            protocol,
            current_a,
            voltage_v,
            power_w: current_a.zip(voltage_v).map(|(i, v)| i * v),
        }));
    }
    if on_ac(fs)? == Some(true) {
        return Ok(Some(Charger { kind: "AC adapter".into(), protocol: None, current_a: None, voltage_v: None, power_w: None }));
    }
    Ok(None)
}

impl Battery {
    /// Wear: full charge capacity relative to design capacity.
    pub fn health_pct(&self) -> Option<f64> {
        Some(self.energy_full_wh? / self.energy_design_wh? * 100.0)
    }

    /// Hours until empty (discharging) or full (charging), from the present power draw.
    pub fn hours_left(&self) -> Option<f64> {
        let p = self.power_w.filter(|p| *p > 0.5)?;
        match self.status.as_str() {
            "Discharging" => Some(self.energy_wh? / p),
            "Charging" => Some((self.energy_full_wh? - self.energy_wh?).max(0.0) / p),
            _ => None,
        }
    }
}

fn supplies_of_type(fs: &Sysfs, ty: &str) -> Result<Vec<String>> {
    Ok(fs
        .list(PS)?
        .into_iter()
        .filter(|n| fs.read_opt(format!("{PS}/{n}/type")).ok().flatten().as_deref() == Some(ty))
        .collect())
}

/// `Some(true)` on mains power. `None` when the machine has no mains supply entry.
pub fn on_ac(fs: &Sysfs) -> Result<Option<bool>> {
    let mains = supplies_of_type(fs, "Mains")?;
    if mains.is_empty() {
        return Ok(None);
    }
    for m in mains {
        if fs.read_opt(format!("{PS}/{m}/online"))?.as_deref() == Some("1") {
            return Ok(Some(true));
        }
    }
    Ok(Some(false))
}

pub fn battery(fs: &Sysfs) -> Result<Option<Battery>> {
    let Some(name) = supplies_of_type(fs, "Battery")?.into_iter().next() else {
        return Ok(None);
    };
    let d = format!("{PS}/{name}");
    let micro = |f: &str| -> Result<Option<f64>> {
        Ok(fs.read_parse_opt::<i64>(format!("{d}/{f}"))?.map(|v| v.abs() as f64 / 1e6))
    };
    // Some batteries report current/voltage instead of power.
    let power_w = match micro("power_now")? {
        Some(p) => Some(p),
        None => match (micro("current_now")?, micro("voltage_now")?) {
            (Some(i), Some(v)) => Some(i * v),
            _ => None,
        },
    };
    Ok(Some(Battery {
        status: fs.read(format!("{d}/status"))?,
        capacity_pct: fs.read_parse(format!("{d}/capacity"))?,
        power_w,
        energy_wh: micro("energy_now")?,
        energy_full_wh: micro("energy_full")?,
        energy_design_wh: micro("energy_full_design")?,
        cycles: fs.read_parse_opt(format!("{d}/cycle_count"))?,
        charge_limit_pct: fs.read_parse_opt(format!("{d}/charge_control_end_threshold"))?,
        voltage_v: micro("voltage_now")?,
        name,
    }))
}

/// Set the charge limit. ASUS firmware accepts 20–100 %.
pub fn set_charge_limit(fs: &Sysfs, pct: u8) -> Result<()> {
    if !(20..=100).contains(&pct) {
        return Err(HwError::Invalid { what: "charge limit", value: pct.to_string(), allowed: "20-100".into() });
    }
    let b = battery(fs)?.ok_or(HwError::Unsupported("battery"))?;
    let p = format!("{PS}/{}/charge_control_end_threshold", b.name);
    if !fs.exists(&p) {
        return Err(HwError::Unsupported("charge limit"));
    }
    fs.write(p, &pct.to_string())
}
