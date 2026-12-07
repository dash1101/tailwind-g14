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
    /// Swipe speed: 1 slower, 2 normal, 3 faster (finger travel per percent, the same
    /// whatever the step size).
    pub gesture_speed: u32,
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
        TrayConfig { auto_refresh: true, battery_hz: 60, manual_hz: None, gesture_volume_step: 5, gesture_speed: 2, gesture_swipe: true, gesture_tap: true, sound_profile: "speakers".into(), sound_custom: [0.0; 10], sound_headphones: false, preload_app: true }
    }
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("tailwind-g14/tray.json"))
}

/// The KWin gestures plugin reads its settings from here (KConfig, watched live: see
/// [`notify_plugin`]).
fn kwin_plugin_config() -> Option<PathBuf> {
    Some(path()?.parent()?.parent()?.join("tailwind-g14rc"))
}

impl TrayConfig {
    /// KWin gesture units (about device pixels) of finger travel per volume percent.
    pub fn units_per_percent(&self) -> u32 {
        match self.gesture_speed {
            1 => 24,
            3 => 12,
            _ => 18, // 90 units per 5 %, the original feel
        }
    }

    /// Mirror the gesture settings into tailwind-g14rc for the KWin plugin. Follow with
    /// [`notify_plugin`] so the running plugin re-reads it.
    pub fn write_plugin_config(&self) {
        let Some(p) = kwin_plugin_config() else { return };
        let text = format!(
            "[Gestures]\nSwipeVolume={}\nTapMute={}\nUnitsPerStep={}\n",
            self.gesture_swipe,
            self.gesture_tap,
            self.units_per_percent() * self.gesture_volume_step.clamp(1, 20)
        );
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

/// Tell the running KWin plugin that tailwind-g14rc changed. Its KConfigWatcher only hears
/// KConfig's own change broadcast (what `kwriteconfig6 --notify` sends), not plain writes
/// to the file: without this, gesture settings applied only after KWin restarted.
pub async fn notify_plugin(sess: &zbus::Connection) {
    let keys: Vec<Vec<u8>> = ["SwipeVolume", "TapMute", "UnitsPerStep"].iter().map(|k| k.as_bytes().to_vec()).collect();
    let changed = std::collections::HashMap::from([("Gestures".to_string(), keys)]);
    // KConfig turns the file name into an object path: "-" and "." become "_".
    if let Err(e) = sess.emit_signal(None::<&str>, "/tailwind_g14rc", "org.kde.kconfig.notify", "ConfigChanged", &(changed,)).await {
        eprintln!("tailwind-g14-tray: telling the gestures plugin: {e}");
    }
}
