//! Session-bus API (`io.github.dash1101.TailwindG14.Tray` at /io/github/dash1101/TailwindG14/Tray) so the control center can
//! use the tray's refresh-rate logic instead of duplicating it. The tray owns it.

use crate::tray::Cmd;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;
use zbus::{fdo, interface, object_server::SignalEmitter};

pub const NAME: &str = "io.github.dash1101.TailwindG14.Tray";
pub const PATH: &str = "/io/github/dash1101/TailwindG14/Tray";

#[derive(Default, Clone, PartialEq)]
pub struct View {
    pub current_hz: u32,
    pub rates: Vec<u32>,
    pub auto: bool,
    /// "never" / "automatic" / "always"; empty if the session can't do VRR
    pub vrr: String,
}

pub struct SessionApi {
    pub tx: UnboundedSender<Cmd>,
    /// Gesture volume task (kept off the main loop so it never waits behind a refresh).
    pub vol: UnboundedSender<crate::audio::VolCmd>,
    pub view: Arc<Mutex<View>>,
}

#[interface(name = "io.github.dash1101.TailwindG14.Tray1")]
impl SessionApi {
    /// (current Hz, available Hz at the current resolution, automatic switching on,
    /// adaptive sync policy or "" if unavailable). Reads the panel fresh.
    async fn get_refresh(&self) -> (u32, Vec<u32>, bool, String) {
        if let Some(p) = crate::screen::read().await {
            let mut v = self.view.lock().unwrap();
            v.current_hz = p.current_hz;
            v.rates = p.rates;
            v.vrr = p.vrr.map(|x| x.as_str().to_string()).unwrap_or_default();
        }
        let v = self.view.lock().unwrap();
        (v.current_hz, v.rates.clone(), v.auto, v.vrr.clone())
    }

    /// "never", "automatic" or "always" (Wayland only).
    fn set_vrr(&self, policy: &str) -> fdo::Result<()> {
        let p = crate::screen::Vrr::parse(policy).ok_or_else(|| fdo::Error::InvalidArgs(format!("unknown policy {policy:?}")))?;
        self.tx.send(Cmd::Vrr(p)).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// Choose a rate; this turns automatic switching off.
    fn set_refresh_rate(&self, hz: u32) -> fdo::Result<()> {
        self.tx.send(Cmd::RefreshRate(hz)).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// From the KWin gestures plugin: 3-finger swipe, in steps (negative = down).
    fn gesture_volume(&self, steps: i32) -> fdo::Result<()> {
        self.vol.send(crate::audio::VolCmd::Step(steps)).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// (volume step %, swipe enabled, tap enabled)
    fn get_gestures(&self) -> (u32, bool, bool) {
        let c = crate::config::TrayConfig::load();
        (c.gesture_volume_step, c.gesture_swipe, c.gesture_tap)
    }

    /// Swipe speed: 1 slower, 2 normal, 3 faster.
    fn get_gesture_speed(&self) -> u32 {
        crate::config::TrayConfig::load().gesture_speed
    }

    fn set_gesture_speed(&self, speed: u32) -> fdo::Result<()> {
        if !(1..=3).contains(&speed) {
            return Err(fdo::Error::InvalidArgs("speed must be 1-3".into()));
        }
        self.tx.send(Cmd::GestureSpeed(speed)).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    fn set_gestures(&self, step: u32, swipe: bool, tap: bool) -> fdo::Result<()> {
        if !(1..=20).contains(&step) {
            return Err(fdo::Error::InvalidArgs("step must be 1-20 %".into()));
        }
        self.tx.send(Cmd::Gestures { step, swipe, tap }).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// (profile, custom EQ dB x10, EQ on headphones, headphones in use now,
    ///  the selected profile's bands dB x10 for display)
    async fn get_sound(&self) -> (String, Vec<f64>, bool, bool, Vec<f64>) {
        let c = crate::config::TrayConfig::load();
        let p = crate::sound::Profile::parse(&c.sound_profile).unwrap_or(crate::sound::Profile::Speakers);
        let bands = p.tuning(&c.sound_custom).bands_db.to_vec();
        (c.sound_profile, c.sound_custom.to_vec(), c.sound_headphones, crate::sound::on_headphones().await, bands)
    }

    fn set_sound(&self, profile: &str, custom: Vec<f64>, headphones: bool) -> fdo::Result<()> {
        if crate::sound::Profile::parse(profile).is_none() {
            return Err(fdo::Error::InvalidArgs(format!("unknown profile {profile:?}")));
        }
        let custom: [f64; 10] = custom.try_into().map_err(|_| fdo::Error::InvalidArgs("10 band gains expected".into()))?;
        if custom.iter().any(|g| !(-12.0..=12.0).contains(g)) {
            return Err(fdo::Error::InvalidArgs("band gains must be -12..12 dB".into()));
        }
        self.tx
            .send(Cmd::Sound { profile: profile.to_string(), custom, headphones })
            .map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// From the KWin gestures plugin: 3-finger tap.
    fn gesture_mute(&self) -> fdo::Result<()> {
        self.vol.send(crate::audio::VolCmd::Mute).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    fn set_auto_refresh(&self, enabled: bool) -> fdo::Result<()> {
        self.tx.send(Cmd::AutoRefresh(enabled)).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    #[zbus(signal)]
    pub async fn changed(e: &SignalEmitter<'_>) -> zbus::Result<()>;
}
