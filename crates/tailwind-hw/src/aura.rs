//! Keyboard RGB ("Aura") through the N-KEY controller (USB 0b05:19b6), HID report 0x5d.
//!
//! Protocol as implemented by asusctl (rog-aura builtin_modes.rs, usb.rs; asusd
//! aura_laptop): an effect packet `5d b3 zone mode r g b speed direction 00 r2 g2 b2`
//! (17 bytes), then SET `5d b5` and APPLY `5d b4`, each padded to the 64-byte report
//! size. asusctl lists Static, Breathe, RainbowCycle, RainbowWave and Pulse for the
//! GA402X. Brightness stays with the kernel (asus::kbd_backlight).

use crate::{
    error::{HwError, Result},
    Sysfs,
};
use serde::{Deserialize, Serialize};
use std::io::Write;

const HID_ID: &str = "HID_ID=0003:00000B05:000019B6";
const REPORT: u8 = 0x5d;
const LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Static,
    Breathe,
    RainbowCycle,
    RainbowWave,
    Pulse,
}

impl Mode {
    fn code(self) -> u8 {
        match self {
            Mode::Static => 0,
            Mode::Breathe => 1,
            Mode::RainbowCycle => 2,
            Mode::RainbowWave => 3,
            Mode::Pulse => 10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    Low,
    Med,
    High,
}

impl Speed {
    fn code(self) -> u8 {
        match self {
            Speed::Low => 0xe1,
            Speed::Med => 0xeb,
            Speed::High => 0xf5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Right,
    Left,
    Up,
    Down,
}

impl Direction {
    fn code(self) -> u8 {
        match self {
            Direction::Right => 0,
            Direction::Left => 1,
            Direction::Up => 2,
            Direction::Down => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effect {
    pub mode: Mode,
    /// RGB
    pub colour: [u8; 3],
    /// Second colour (Breathe alternates between the two).
    pub colour2: [u8; 3],
    pub speed: Speed,
    pub direction: Direction,
}

impl Default for Effect {
    fn default() -> Self {
        Effect { mode: Mode::Static, colour: [255, 255, 255], colour2: [0, 0, 0], speed: Speed::Med, direction: Direction::Right }
    }
}

impl Effect {
    pub fn packet(&self) -> [u8; LEN] {
        let mut p = [0u8; LEN];
        let [r, g, b] = self.colour;
        let [r2, g2, b2] = self.colour2;
        p[..13].copy_from_slice(&[
            REPORT,
            0xb3,
            0, // zone: whole keyboard
            self.mode.code(),
            r,
            g,
            b,
            self.speed.code(),
            self.direction.code(),
            0,
            r2,
            g2,
            b2,
        ]);
        p
    }
}

fn short(cmd: u8) -> [u8; LEN] {
    let mut p = [0u8; LEN];
    p[0] = REPORT;
    p[1] = cmd;
    p
}

/// `/dev/hidrawN` of the N-KEY controller, if present.
pub fn device(fs: &Sysfs) -> Result<Option<String>> {
    for h in fs.list("/sys/class/hidraw")? {
        if let Some(u) = fs.read_opt(format!("/sys/class/hidraw/{h}/device/uevent"))? {
            if u.lines().any(|l| l.trim().eq_ignore_ascii_case(HID_ID)) {
                return Ok(Some(format!("/dev/{h}")));
            }
        }
    }
    Ok(None)
}

/// Send the effect, then SET and APPLY so it sticks.
pub fn apply(fs: &Sysfs, e: &Effect) -> Result<()> {
    let dev = device(fs)?.ok_or(HwError::Unsupported("keyboard RGB (N-KEY controller not found)"))?;
    let packets = [e.packet(), short(0xb5), short(0xb4)];
    if fs.is_dry_run() {
        return Ok(());
    }
    let path = fs.path(&dev);
    let io = |source| HwError::Io { path: path.clone(), source };
    let mut f = std::fs::OpenOptions::new().write(true).open(&path).map_err(io)?;
    for p in packets {
        f.write_all(&p).map_err(io)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_matches_asusctl_layout() {
        // asusctl's test vector: 5d b3 00 00 ff 11 dd eb 00 00 a6 00 00 00 00 00 00
        let e = Effect { colour: [0xff, 0x11, 0xdd], colour2: [0xa6, 0, 0], ..Default::default() };
        let p = e.packet();
        assert_eq!(&p[..17], &[0x5d, 0xb3, 0, 0, 0xff, 0x11, 0xdd, 0xeb, 0, 0, 0xa6, 0, 0, 0, 0, 0, 0]);
        assert_eq!(p.len(), 64);
        assert!(p[17..].iter().all(|b| *b == 0));
    }

    #[test]
    fn mode_codes() {
        let e = Effect { mode: Mode::Pulse, speed: Speed::High, direction: Direction::Left, ..Default::default() };
        let p = e.packet();
        assert_eq!((p[3], p[7], p[8]), (10, 0xf5, 1));
    }
}
