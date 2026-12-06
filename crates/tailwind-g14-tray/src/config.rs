//! Tray-only preferences (~/.config/tailwind-g14/tray.json). Machine-wide settings
//! live in the daemon.

use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TrayConfig {
    /// 60 Hz on battery, the panel's maximum on AC.
    pub auto_refresh: bool,
    pub battery_hz: u32,
    /// Rate picked by hand (used when automatic switching is off). Re-applied at login,
    /// since the added X11 rates don't exist until the tray creates them.
    pub manual_hz: Option<u32>,
    /// Volume change per touchpad-swipe step, in percent.
    pub gesture_volume_step: u32,
    /// 3-finger swipe up/down changes the volume.
    pub gesture_swipe: bool,
    /// 3-finger tap mutes (instead of a middle click).
    pub gesture_tap: bool,
    /// Speaker sound profile (crate::sound::Profile name).
    pub sound_profile: String,
    /// Custom EQ, dB per band (31 Hz .. 16 kHz).
    pub sound_custom: [f64; 10],
    /// Also use the profile on headphones (otherwise flat there).
    pub sound_headphones: bool,
    /// Keep the app loaded in the background so it opens instantly.
    pub preload_app: bool,
}

impl Default for TrayConfig {
    fn default() -> Self {
        TrayConfig { auto_refresh: true, battery_hz: 60, manual_hz: None, gesture_volume_step: 5, gesture_swipe: true, gesture_tap: true, sound_profile: "speakers".into(), sound_custom: [0.0; 10], sound_headphones: false, preload_app: true }
    }
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("tailwind-g14/tray.json"))
}

/// The KWin gestures plugin reads its on/off switches from here (KConfig, watched live).
fn kwin_plugin_config() -> Option<PathBuf> {
    Some(path()?.parent()?.parent()?.join("tailwind-g14rc"))
}

impl TrayConfig {
    /// Mirror the gesture switches into tailwind-g14rc for the KWin plugin.
    pub fn write_plugin_config(&self) {
        let Some(p) = kwin_plugin_config() else { return };
        let text = format!("[Gestures]\nSwipeVolume={}\nTapMute={}\n", self.gesture_swipe, self.gesture_tap);
        if fs::read_to_string(&p).ok().as_deref() != Some(text.as_str()) {
            if let Err(e) = fs::write(&p, text) {
                eprintln!("tailwind-g14-tray: writing {}: {e}", p.display());
            }
        }
    }

    pub fn load() -> Self {
        path().and_then(|p| fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(d) = p.parent() {
            let _ = fs::create_dir_all(d);
        }
        if let Err(e) = fs::write(&p, serde_json::to_string_pretty(self).expect("config serializes")) {
            eprintln!("tailwind-g14-tray: saving {}: {e}", p.display());
        }
    }
}
