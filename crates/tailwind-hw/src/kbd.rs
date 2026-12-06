//! Keyboard backlight brightness (`asus::kbd_backlight`, levels 0-3).
//! Colour and effects go over USB HID and live in a separate module later.

use crate::{
    error::{HwError, Result},
    Sysfs,
};
use serde::{Deserialize, Serialize};

const LEDS: &str = "/sys/class/leds";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KbdBacklight {
    pub name: String,
    pub level: u32,
    pub max: u32,
}

fn led_name(fs: &Sysfs) -> Result<Option<String>> {
    Ok(fs.list(LEDS)?.into_iter().find(|n| n.ends_with("kbd_backlight")))
}

pub fn read(fs: &Sysfs) -> Result<Option<KbdBacklight>> {
    let Some(name) = led_name(fs)? else { return Ok(None) };
    let d = format!("{LEDS}/{name}");
    Ok(Some(KbdBacklight {
        level: fs.read_parse(format!("{d}/brightness"))?,
        max: fs.read_parse(format!("{d}/max_brightness"))?,
        name,
    }))
}

pub fn set_level(fs: &Sysfs, level: u32) -> Result<()> {
    let k = read(fs)?.ok_or(HwError::Unsupported("keyboard backlight"))?;
    if level > k.max {
        return Err(HwError::Invalid {
            what: "keyboard backlight",
            value: level.to_string(),
            allowed: format!("0-{}", k.max),
        });
    }
    fs.write(format!("{LEDS}/{}/brightness", k.name), &level.to_string())
}
