//! tailwind-g14-tray: quick actions in the system tray. Runs in the user session.
//!
//! Event-driven: wakes on menu clicks, daemon/profile/power/keyboard signals, and a
//! 30-second tick that refreshes the battery figures in the tooltip.

mod api;
mod audio;
mod config;
mod dbus;
mod screen;
mod sound;
mod tray;
mod xmodes;

use dbus::{ControlProxy, KbdBacklightProxy, NotificationsProxy, PowerProfilesProxy, UPowerProxy};
use futures_util::StreamExt;
use tailwind_hw::{Snapshot, Sysfs};
use tailwind_ipc::{GpuMode, Status};
use ksni::TrayMethods;
use std::{collections::HashMap, process::ExitCode, time::Duration};
use tokio::{
    io::AsyncBufReadExt,
    signal::unix::{signal, SignalKind},
};
use tray::{Cmd, G14Tray, State};
use zbus::Connection;

struct Ctx<'a> {
    sess: Connection,
    ctl: ControlProxy<'a>,
    ppd: PowerProfilesProxy<'a>,
    upower: UPowerProxy<'a>,
    kbd: KbdBacklightProxy<'a>,
    notes: NotificationsProxy<'a>,
    fs: Sysfs,
    /// Shared with the gesture volume task.
    gestures: std::sync::Arc<std::sync::Mutex<audio::GestureCfg>>,
}

impl Ctx<'_> {
    async fn notify(&self, summary: &str, body: &str, icon: &str) {
        let _ = self.notes.notify("Tailwind G14", 0, icon, summary, body, &[], HashMap::new(), 6000).await;
    }

    /// Show the app: D-Bus activation reaches the preloaded instance at once (and starts it
    /// through its D-Bus service file if it isn't running); spawning is the fallback.
    async fn open_app(&self) -> Result<(), String> {
        let platform_data: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        let r = self
            .sess
            .call_method(Some(APP_ID), APP_PATH, Some("org.freedesktop.Application"), "Activate", &(platform_data,))
            .await;
        if r.is_ok() {
            return Ok(());
        }
        start_app(&[]).map_err(|e| format!("cannot start tailwind-g14-app: {e}"))
    }

    /// Persistent, critical notification with a "Don't hibernate" button.
    async fn hibernate_warning(&self, seconds: u32, reason: &str, closing: &[String]) -> Option<u32> {
        let pretty: Vec<&str> = closing
            .iter()
            .map(|n| if n.to_lowercase().contains("bitwarden") { "Bitwarden" } else { n.as_str() })
            .collect();
        let mut body = format!("Hibernating in {seconds} seconds to keep your work safe. Plug in the charger or press \"Don't hibernate\" to stop it.");
        if !pretty.is_empty() {
            body += &format!(" {} will be closed first.", pretty.join(", "));
        }
        let mut hints = HashMap::new();
        hints.insert("urgency", zbus::zvariant::Value::U8(2));
        self.notes
            .notify("Tailwind G14", 0, "battery-caution", &format!("{reason}: hibernating soon"), &body, &["cancel", "Don't hibernate"], hints, 0)
            .await
            .map_err(|e| eprintln!("tailwind-g14-tray: notification: {e}"))
            .ok()
    }

    /// Persistent, critical notification with a "Don't shut down" button (hibernation is
    /// locked in Game mode, so a nearly empty battery means a clean shutdown).
    async fn shutdown_warning(&self, seconds: u32, reason: &str) -> Option<u32> {
        let body = format!(
            "Shutting down in {seconds} seconds so the battery doesn't run flat. Save your work. \
             Plug in the charger or press \"Don't shut down\" to stop it."
        );
        let mut hints = HashMap::new();
        hints.insert("urgency", zbus::zvariant::Value::U8(2));
        self.notes
            .notify("Tailwind G14", 0, "battery-caution", &format!("{reason}: shutting down soon"), &body, &["cancel", "Don't shut down"], hints, 0)
            .await
            .map_err(|e| eprintln!("tailwind-g14-tray: notification: {e}"))
            .ok()
    }

    async fn daemon(&self) -> Option<Status> {
        let json = self.ctl.get_status().await.ok()?;
        Status::from_json(&json).map_err(|e| eprintln!("tailwind-g14-tray: bad status from tailwind-g14d: {e}")).ok()
    }

    async fn kbd(&self) -> Option<(i32, i32)> {
        Some((self.kbd.get_brightness().await.ok()?, self.kbd.get_max_brightness().await.ok()?))
    }

    async fn refresh(&self, st: &mut State) {
        st.local = Some(Snapshot::read(&self.fs));
        st.daemon = self.daemon().await;
        st.profile = self.ppd.active_profile().await.ok();
        st.panel = screen::read().await;
        st.kbd = self.kbd().await;
    }

    /// 60 Hz on battery, maximum on AC (if automatic refresh is on).
    async fn auto_refresh(&self, st: &mut State) {
        if !st.config.auto_refresh {
            return;
        }
        let Some(panel) = screen::read().await else { return };
        let on_battery = self.upower.on_battery().await.unwrap_or(false);
        let want = if on_battery { panel.closest(st.config.battery_hz) } else { panel.max_hz() };
        if want != panel.current_hz {
            eprintln!("tailwind-g14-tray: {}: {} Hz -> {want} Hz", if on_battery { "battery" } else { "AC" }, panel.current_hz);
            if let Err(e) = screen::set(&panel, want).await {
                eprintln!("tailwind-g14-tray: {e}");
            }
        }
        st.panel = screen::read().await;
    }

    /// Push the configured sound profile into the filter (flat on headphones unless enabled).
    async fn apply_sound(&self, st: &State) {
        let profile = sound::Profile::parse(&st.config.sound_profile).unwrap_or(sound::Profile::Speakers);
        let flat = !st.config.sound_headphones && sound::on_headphones().await;
        let t = if flat { sound::Tuning::FLAT } else { profile.tuning(&st.config.sound_custom) };
        if let Err(e) = sound::apply(&t).await {
            eprintln!("tailwind-g14-tray: sound: {e}");
        }
    }

    async fn run(&self, st: &mut State, cmd: Cmd) -> bool {
        // Gestures arrive many times a second: handle them without the full refresh below.
        match cmd {
            Cmd::Sound { profile, custom, headphones } => {
                st.config.sound_profile = profile;
                st.config.sound_custom = custom;
                st.config.sound_headphones = headphones;
                st.config.save();
                self.apply_sound(st).await;
                return true;
            }
            Cmd::SoundReapply => {
                self.apply_sound(st).await;
                return true;
            }
            Cmd::Gestures { step, swipe, tap } => {
                st.config.gesture_volume_step = step;
                st.config.gesture_swipe = swipe;
                st.config.gesture_tap = tap;
                *self.gestures.lock().unwrap() = audio::GestureCfg { step: step.clamp(1, 20), swipe, tap };
                st.config.save();
                st.config.write_plugin_config();
                config::notify_plugin(&self.sess).await;
                return true;
            }
            Cmd::GestureSpeed(speed) => {
                st.config.gesture_speed = speed;
                st.config.save();
                st.config.write_plugin_config();
                config::notify_plugin(&self.sess).await;
                return true;
            }
            _ => {}
        }
        let res: Result<(), String> = match cmd {
            Cmd::Gestures { .. } | Cmd::GestureSpeed(_) | Cmd::Sound { .. } | Cmd::SoundReapply => Ok(()),
            Cmd::Refresh => {
                self.refresh(st).await;
                Ok(())
            }
            Cmd::Quit => return false,
            Cmd::OpenApp => self.open_app().await,
            // Through tailwind-g14d, which handles Custom and ending it; PPD directly if tailwind-g14d is down.
            Cmd::Profile(p) => {
                let name = if p == "custom" { p } else { tailwind_ipc::platform_name(p).unwrap_or(p) };
                match self.ctl.set_profile(name).await {
                    Ok(()) => Ok(()),
                    // tailwind-g14d not running: built-in profiles still work through PPD
                    Err(e) if p != "custom" && e.to_string().contains("ServiceUnknown") => {
                        self.ppd.set_active_profile(p).await.map_err(|e| e.to_string())
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Cmd::GpuMode(m) => match self.ctl.set_gpu_mode(m.as_str()).await {
                Ok(()) => {
                    let d = self.daemon().await;
                    let apps: Vec<String> =
                        d.iter().flat_map(|d| d.app_gpu_users().map(|u| u.name.clone())).collect();
                    let pending = d.as_ref().and_then(|d| d.gpu_pending_reboot);
                    let effective = d.as_ref().is_none_or(|d| d.gpu_lock_effective);
                    let body = match (m, pending) {
                        (GpuMode::Integrated, Some(_)) => "The NVIDIA GPU is locked now and will be powered fully off when you restart.".to_string(),
                        (GpuMode::Integrated, None) => "The NVIDIA GPU is off.".into(),
                        (GpuMode::Eco, _) if !effective => "Locked, but apps can still wake it until you restart once (a driver setting changed).".to_string(),
                        (GpuMode::Eco, _) if !apps.is_empty() => format!(
                            "Locked: new apps will use the integrated GPU. Still using it until closed: {}.",
                            apps.join(", ")
                        ),
                        (GpuMode::Eco, _) => "Locked: apps will use the integrated GPU, so the NVIDIA GPU stays asleep.".into(),
                        (GpuMode::Auto, Some(_)) => "The NVIDIA GPU will be turned back on when you restart.".into(),
                        (GpuMode::Auto, None) => "The NVIDIA GPU sleeps when unused and wakes for apps that need it.".into(),
                        (GpuMode::Ultimate, Some(_)) => "The NVIDIA GPU will drive the screen after you restart. It uses much more power, so battery life will be short.".into(),
                        (GpuMode::Ultimate, None) => "The NVIDIA GPU drives the screen; every app uses it.".into(),
                    };
                    self.notify(&format!("GPU mode: {}", m.label()), &body, "video-display").await;
                    Ok(())
                }
                Err(e) => Err(e.to_string()),
            },
            Cmd::EcoOnBattery(b) => self.ctl.set_eco_on_battery(b).await.map_err(|e| e.to_string()),
            Cmd::Overdrive { on_ac, on_battery } => {
                self.ctl.set_panel_overdrive(on_ac, on_battery).await.map_err(|e| e.to_string())
            }
            Cmd::Kbd(v) => self.kbd.set_brightness(v).await.map_err(|e| e.to_string()),
            Cmd::RefreshRate(hz) => {
                // Picking a rate by hand turns automatic switching off.
                st.config.auto_refresh = false;
                st.config.manual_hz = Some(hz);
                st.config.save();
                screen::set_rate(hz).await
            }
            Cmd::Vrr(v) => screen::set_vrr(v).await,
            Cmd::AutoRefresh(on) => {
                st.config.auto_refresh = on;
                st.config.save();
                self.auto_refresh(st).await;
                Ok(())
            }
            Cmd::Restart => self
                .sess
                .call_method(Some("org.kde.LogoutPrompt"), "/LogoutPrompt", Some("org.kde.LogoutPrompt"), "promptReboot", &())
                .await
                .map(|_| ())
                .map_err(|e| e.to_string()),
        };
        if let Err(e) = res {
            eprintln!("tailwind-g14-tray: {e}");
            self.notify("Tailwind G14", &e, "dialog-error").await;
        }
        self.refresh(st).await;
        true
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tailwind-g14-tray: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Start the app and reap it when it exits, so no zombie stays behind.
fn start_app(args: &[&str]) -> std::io::Result<()> {
    let mut child = std::process::Command::new("tailwind-g14-app").args(args).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

const APP_ID: &str = "io.github.dash1101.TailwindG14";
const APP_PATH: &str = "/io/github/dash1101/TailwindG14";

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let sys = Connection::system().await?;
    let sess = Connection::session().await?;
    let ctx = Ctx {
        ctl: ControlProxy::new(&sys).await?,
        ppd: PowerProfilesProxy::new(&sys).await?,
        upower: UPowerProxy::new(&sys).await?,
        kbd: KbdBacklightProxy::new(&sys).await?,
        notes: NotificationsProxy::new(&sess).await?,
        fs: Sysfs::system(),
        sess,
        gestures: Default::default(),
    };

    let mut st = State { config: config::TrayConfig::load(), ..Default::default() };
    *ctx.gestures.lock().unwrap() = audio::GestureCfg { step: st.config.gesture_volume_step.clamp(1, 20), swipe: st.config.gesture_swipe, tap: st.config.gesture_tap };
    let vol = audio::spawn(ctx.sess.clone(), ctx.gestures.clone());
    if let Some(p) = screen::read().await {
        xmodes::ensure(&p.rates).await;
        if let (false, Some(hz)) = (st.config.auto_refresh, st.config.manual_hz) {
            if let Some(p) = screen::read().await.filter(|p| p.current_hz != hz && p.rates.contains(&hz)) {
                eprintln!("tailwind-g14-tray: restoring {hz} Hz");
                if let Err(e) = screen::set(&p, hz).await {
                    eprintln!("tailwind-g14-tray: {e}");
                }
            }
        }
    }
    ctx.auto_refresh(&mut st).await;
    ctx.refresh(&mut st).await;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let tx_sound = tx.clone();
    let view = std::sync::Arc::new(std::sync::Mutex::new(api::View::default()));
    let to_view = |st: &State| api::View {
        current_hz: st.panel.as_ref().map(|p| p.current_hz).unwrap_or(0),
        rates: st.panel.as_ref().map(|p| p.rates.clone()).unwrap_or_default(),
        auto: st.config.auto_refresh,
        vrr: st.panel.as_ref().and_then(|p| p.vrr).map(|v| v.as_str().to_string()).unwrap_or_default(),
    };
    *view.lock().unwrap() = to_view(&st);
    ctx.sess.object_server().at(api::PATH, api::SessionApi { tx: tx.clone(), vol, view: view.clone() }).await?;
    if let Err(e) = ctx.sess.request_name(api::NAME).await {
        eprintln!("tailwind-g14-tray: {}: {e} (is another tray running?)", api::NAME);
        return Err(e.into());
    }
    let handle = G14Tray { st: st.clone(), tx }.spawn().await?;

    st.config.write_plugin_config();
    config::notify_plugin(&ctx.sess).await;
    let mut daemon_changed = ctx.ctl.receive_changed().await?;
    let mut hibernate_warning = ctx.ctl.receive_hibernate_warning().await?;
    let mut shutdown_warning = ctx.ctl.receive_shutdown_warning().await?;
    let mut note_actions = ctx.notes.receive_action_invoked().await?;
    let mut warning_id: Option<u32> = None;
    // Preload the app hidden a little after login, so the ROG key and the tray only have to
    // show a window that already exists.
    if st.config.preload_app {
        let sess = ctx.sess.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(8)).await;
            let running = match zbus::fdo::DBusProxy::new(&sess).await {
                Ok(p) => p.name_has_owner(APP_ID.try_into().expect("valid bus name")).await.unwrap_or(false),
                Err(_) => false,
            };
            if !running {
                let _ = start_app(&["--background"]);
            }
        });
    }
    // Sound: apply once the filter is up, then follow audio device events (headphones
    // plugged in or out, the filter restarted by PipeWire).
    {
        let tx = tx_sound.clone();
        tokio::spawn(async move {
            match sound::ensure_filter().await {
                Ok(true) => eprintln!("tailwind-g14-tray: speaker tuning filter installed for this machine"),
                Ok(false) => {}
                Err(e) => {
                    eprintln!("tailwind-g14-tray: sound: {e}");
                    return;
                }
            }
            for _ in 0..30 {
                if sound::node_id().await.is_some() {
                    let _ = tx.send(Cmd::SoundReapply);
                    return;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            eprintln!("tailwind-g14-tray: sound: speaker tuning filter not found");
        });
    }
    let mut audio_events = tokio::process::Command::new("pactl")
        .arg("subscribe")
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()
        .and_then(|mut c| {
            let out = c.stdout.take()?;
            Some((c, tokio::io::BufReader::new(out).lines()))
        });
    let mut last_port: Option<bool> = None;
    // Update notices already shown (only new ones notify).
    let mut seen_notices: Vec<String> = st.daemon.as_ref().map(|d| d.notices.clone()).unwrap_or_default();
    let mut daemon_owner = ctx.ctl.inner().receive_owner_changed().await?;
    let mut profile = ctx.ppd.receive_active_profile_changed().await;
    let mut on_battery = ctx.upower.receive_on_battery_changed().await;
    let mut kbd = ctx.kbd.receive_brightness_changed().await?;
    // No "skip the initial value" awaits here: a stream only yields one if the value was
    // already cached, so awaiting it could block forever and leave every menu action and
    // D-Bus call queued but never run. Repeated values are filtered below instead.
    let mut last_on_battery: Option<bool> = None;
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    tick.tick().await;
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;

    loop {
        tokio::select! {
            Some(cmd) = rx.recv() => {
                if !ctx.run(&mut st, cmd).await {
                    break;
                }
            }
            Some(line) = async {
                match audio_events.as_mut() {
                    Some((_, lines)) => lines.next_line().await.ok().flatten(),
                    None => std::future::pending().await,
                }
            } => {
                // "Event 'new' on sink #75" (filter came back) / "'change' on sink" (port)
                if line.contains("on sink") || line.contains("on card") {
                    let hp = sound::on_headphones().await;
                    if line.contains("'new'") || last_port != Some(hp) {
                        last_port = Some(hp);
                        ctx.apply_sound(&st).await;
                    }
                }
            }
            Some(_) = daemon_changed.next() => st.daemon = ctx.daemon().await,
            Some(w) = hibernate_warning.next() => {
                if let Ok(a) = w.args() {
                    warning_id = ctx.hibernate_warning(*a.seconds(), a.reason(), a.closing()).await;
                }
            }
            Some(w) = shutdown_warning.next() => {
                if let Ok(a) = w.args() {
                    warning_id = ctx.shutdown_warning(*a.seconds(), a.reason()).await;
                }
            }
            Some(a) = note_actions.next() => {
                if let Ok(a) = a.args() {
                    if Some(*a.id()) == warning_id && a.action_key() == "cancel" {
                        warning_id = None;
                        match ctx.ctl.cancel_hibernate().await {
                            Ok(()) => ctx.notify("Cancelled", "It won't ask again until the battery has been charged.", "battery-caution").await,
                            Err(e) => ctx.notify("Tailwind G14", &format!("Couldn't cancel: {e}"), "dialog-error").await,
                        }
                    }
                }
            }
            Some(_) = daemon_owner.next() => st.daemon = ctx.daemon().await,
            Some(p) = profile.next() => st.profile = p.get().await.ok(),
            Some(_) = kbd.next() => st.kbd = ctx.kbd().await,
            Some(c) = on_battery.next() => {
                let now = c.get().await.ok();
                let first = last_on_battery.is_none();
                if now != last_on_battery {
                    last_on_battery = now;
                    if !first {
                        // Chargers can flap while negotiating; act once it has settled.
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        ctx.auto_refresh(&mut st).await;
                        st.local = Some(Snapshot::read(&ctx.fs));
                    }
                }
            }
            _ = tick.tick() => {
                st.local = Some(Snapshot::read(&ctx.fs));
                st.daemon = ctx.daemon().await;
                if let Some(d) = &st.daemon {
                    for n in d.notices.iter().filter(|n| !seen_notices.contains(n)) {
                        ctx.notify("Tailwind G14: after updates", n, "system-software-update").await;
                    }
                    seen_notices = d.notices.clone();
                }
            }
            _ = term.recv() => break,
            _ = int.recv() => break,
        }
        let snapshot = st.clone();
        handle.update(move |t| t.st = snapshot).await;
        let new_view = to_view(&st);
        let changed = {
            let mut v = view.lock().unwrap();
            let changed = *v != new_view;
            *v = new_view;
            changed
        };
        if changed {
            if let Ok(i) = ctx.sess.object_server().interface::<_, api::SessionApi>(api::PATH).await {
                api::SessionApi::changed(i.signal_emitter()).await.ok();
            }
        }
    }
    handle.shutdown().await;
    Ok(())
}
