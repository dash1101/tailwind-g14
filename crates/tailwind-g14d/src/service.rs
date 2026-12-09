//! The D-Bus object `io.github.dash1101.TailwindG14.Daemon1` and the shared daemon state.

use crate::{gpulock, hibernate, policy, polkit::authorize, ppd, LoginProxy};
use tailwind_hw::{gpu, power, Snapshot, Sysfs};
use tailwind_ipc::{CustomProfile, GpuMode, GpuUser, Settings, Status};
use std::{
    fs, io,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::sync::Mutex;
use zbus::{fdo, interface, message::Header, object_server::SignalEmitter, Connection};

pub struct Daemon {
    pub fs: Sysfs,
    settings_path: PathBuf,
    /// Also serializes reconciles.
    settings: Mutex<Settings>,
    /// Wake alarm set for the current sleep (epoch seconds).
    alarm: Mutex<Option<i64>>,
    /// The wake alarm leads to a clean shutdown (hibernation locked), not a hibernation.
    alarm_shutdown: AtomicBool,
    /// The sleep in progress is our own hibernate.
    hibernating: AtomicBool,
    /// Low-battery hibernate already tried for this discharge.
    critical_done: AtomicBool,
    /// The user cancelled the pending low-battery hibernate.
    cancel: AtomicBool,
    /// The hibernation in progress is the low-battery one.
    hibernating_critical: AtomicBool,
    /// zram swap switched off for the hibernation: (device, priority), to switch back on.
    zram_off: Mutex<Vec<(String, i32)>>,
    /// A hibernation failed and we went back to sleep instead: don't arm another
    /// hibernate alarm for that sleep, and check that the sleep itself worked.
    resleeping: AtomicBool,
    rapl: std::sync::Mutex<RaplState>,
    /// Last scan for dGPU users: (when, dGPU address, users). Status polls from the app
    /// and the tray share it.
    gpu_users: std::sync::Mutex<Option<GpuUsersScan>>,
    /// Until then, a profile switch is taken as automatic (Plasma's power settings switch
    /// profiles on plug/unplug, at login and on resume) and doesn't end Custom.
    auto_switch_until: std::sync::Mutex<Option<std::time::Instant>>,
}

/// A scan for dGPU users: when, for which dGPU address, and who.
type GpuUsersScan = (std::time::Instant, Option<String>, Vec<GpuUser>);

/// Last RAPL reading (time, (energy, range)) and the power computed from it.
type RaplReading = (std::time::Instant, (u64, u64));
type RaplState = (Option<RaplReading>, Option<f64>);

impl Daemon {
    pub fn new(fs: Sysfs, settings_path: PathBuf) -> Self {
        let settings = match fs::read_to_string(&settings_path) {
            Ok(t) => serde_json::from_str(&t).unwrap_or_else(|e| {
                eprintln!("tailwind-g14d: {}: {e}; using defaults", settings_path.display());
                Settings::default()
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(e) => {
                eprintln!("tailwind-g14d: {}: {e}; using defaults", settings_path.display());
                Settings::default()
            }
        };
        Daemon {
            fs,
            settings_path,
            settings: Mutex::new(settings),
            alarm: Mutex::new(None),
            alarm_shutdown: AtomicBool::new(false),
            hibernating: AtomicBool::new(false),
            critical_done: AtomicBool::new(false),
            hibernating_critical: AtomicBool::new(false),
            zram_off: Mutex::new(Vec::new()),
            resleeping: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            rapl: std::sync::Mutex::new((None, None)),
            gpu_users: std::sync::Mutex::new(None),
            auto_switch_until: std::sync::Mutex::new(None),
        }
    }

    fn save(&self, s: &Settings) -> io::Result<()> {
        if self.fs.is_dry_run() {
            return Ok(());
        }
        if let Some(dir) = self.settings_path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.settings_path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(s).expect("settings serialize") + "\n")?;
        fs::rename(tmp, &self.settings_path)
    }

    /// Re-apply the current settings (after AC change, resume, login, startup).
    pub async fn reconcile(&self, why: &str) {
        let s = self.settings.lock().await;
        match policy::reconcile(&self.fs, &s) {
            Ok(c) if c.is_empty() => {}
            Ok(c) => eprintln!("tailwind-g14d: {why}: {}", c.join(", ")),
            Err(e) => eprintln!("tailwind-g14d: {why}: {e}"),
        }
    }

    /// Change settings, apply, and persist only if applying worked.
    async fn update(&self, what: &str, f: impl FnOnce(&mut Settings)) -> fdo::Result<()> {
        let mut cur = self.settings.lock().await;
        let mut next = cur.clone();
        f(&mut next);
        let changed = policy::reconcile(&self.fs, &next).map_err(fdo::Error::Failed)?;
        self.save(&next).map_err(|e| fdo::Error::Failed(format!("saving settings: {e}")))?;
        *cur = next;
        eprintln!("tailwind-g14d: {what}{}", if changed.is_empty() { String::new() } else { format!(": {}", changed.join(", ")) });
        Ok(())
    }

    /// quiet / balanced / performance, or "custom".
    pub async fn set_profile(&self, conn: &Connection, name: &str) -> fdo::Result<()> {
        if name == "custom" {
            let base = {
                let mut cur = self.settings.lock().await;
                cur.custom.validate().map_err(fdo::Error::InvalidArgs)?;
                let mut next = cur.clone();
                next.custom_active = true;
                self.save(&next).map_err(|e| fdo::Error::Failed(format!("saving settings: {e}")))?;
                *cur = next;
                cur.custom.base.clone()
            };
            let r = match ppd::switch(conn, &self.fs, &base).await {
                Ok(()) => {
                    let s = self.settings.lock().await;
                    let mut changed = Vec::new();
                    let on_ac = tailwind_hw::power::on_ac(&self.fs).ok().flatten().unwrap_or(true);
                    policy::apply_custom(&self.fs, &s.custom, on_ac, &mut changed).map(|()| changed)
                }
                Err(e) => Err(e),
            };
            return match r {
                Ok(c) => {
                    eprintln!("tailwind-g14d: profile custom (on {base}){}", if c.is_empty() { String::new() } else { format!(": {}", c.join(", ")) });
                    Ok(())
                }
                Err(e) => {
                    // don't leave a half-applied Custom behind
                    self.end_custom("custom profile failed").await;
                    Err(fdo::Error::Failed(e))
                }
            };
        }
        if tailwind_ipc::ppd_name(name).is_none() {
            return Err(fdo::Error::InvalidArgs(format!("unknown profile {name:?}")));
        }
        // Limits set in the SMU outlive the firmware's own limit writes; only a real
        // profile switch makes the firmware re-send its values (measured). So if Custom
        // used any, pass through another profile on the way.
        let used_smu = {
            let s = self.settings.lock().await;
            s.custom_active && !policy::low_limits(&self.fs, &s.custom).is_empty()
        };
        self.end_custom(&format!("profile {name}")).await;
        if used_smu {
            let current = tailwind_hw::platform::profile(&self.fs).ok().flatten();
            if current.as_deref() == Some(name) {
                let other = if name == "balanced" { "quiet" } else { "balanced" };
                ppd::switch(conn, &self.fs, other).await.map_err(fdo::Error::Failed)?;
            }
        }
        ppd::switch(conn, &self.fs, name).await.map_err(fdo::Error::Failed)?;
        eprintln!("tailwind-g14d: profile {name}");
        Ok(())
    }

    /// Store the custom profile; re-apply it if it is the active one.
    pub async fn set_custom(&self, conn: &Connection, c: CustomProfile) -> fdo::Result<()> {
        c.validate().map_err(fdo::Error::InvalidArgs)?;
        let active = {
            let mut cur = self.settings.lock().await;
            let mut next = cur.clone();
            next.custom = c;
            self.save(&next).map_err(|e| fdo::Error::Failed(format!("saving settings: {e}")))?;
            *cur = next;
            cur.custom_active
        };
        eprintln!("tailwind-g14d: custom profile saved");
        if active {
            self.set_profile(conn, "custom").await?;
        }
        Ok(())
    }

    /// Keyboard lighting: apply, then remember (re-sent at startup).
    pub async fn set_aura(&self, e: tailwind_hw::aura::Effect) -> fdo::Result<()> {
        let mut cur = self.settings.lock().await;
        tailwind_hw::aura::apply(&self.fs, &e).map_err(|e| fdo::Error::Failed(e.to_string()))?;
        let mut next = cur.clone();
        next.aura = Some(e);
        self.save(&next).map_err(|e| fdo::Error::Failed(format!("saving settings: {e}")))?;
        *cur = next;
        eprintln!("tailwind-g14d: keyboard lighting {:?}", cur.aura.as_ref().map(|a| a.mode));
        Ok(())
    }

    /// logind is about to suspend: arm the wake alarm that leads to hibernation.
    pub async fn before_sleep(&self) {
        if self.hibernating.load(Ordering::SeqCst) {
            return; // this sleep *is* the hibernation
        }
        if self.resleeping.load(Ordering::SeqCst) {
            eprintln!("tailwind-g14d: sleeping again after a failed hibernation; no hibernate timer this time");
            return;
        }
        let locked = hibernate::locked_down(&self.fs);
        let (mins, what) = {
            let s = self.settings.lock().await;
            if locked { (s.shutdown_after_min, "shut down") } else { (s.hibernate_after_min, "hibernate") }
        };
        if mins == 0 || (!locked && !hibernate::configured(&self.fs)) {
            return; // no point waking up later if the kernel can't resume from disk
        }
        let at = hibernate::now() + i64::from(mins) * 60;
        match hibernate::set_alarm(&self.fs, at) {
            Ok(()) => {
                *self.alarm.lock().await = Some(at);
                self.alarm_shutdown.store(locked, Ordering::SeqCst);
                eprintln!("tailwind-g14d: sleeping; will {what} after {mins} min if still asleep on battery");
            }
            Err(e) => eprintln!("tailwind-g14d: wake alarm: {e}"),
        }
    }

    /// Back from sleep. Woken by our alarm: hibernate (or sleep again on AC).
    pub async fn after_sleep(&self, login: &LoginProxy<'_>) {
        let was_hibernating = self.hibernating.swap(false, Ordering::SeqCst);
        let critical = self.hibernating_critical.swap(false, Ordering::SeqCst);
        self.zram_back_on().await;
        if was_hibernating && !sleep_succeeded("systemd-hibernate.service").await {
            self.hibernate_failed(login, critical).await;
            return;
        }
        if self.resleeping.swap(false, Ordering::SeqCst) && !sleep_succeeded("systemd-suspend.service").await {
            // Sleep is refused too (after a failed hibernation the NVIDIA driver can reject
            // every sleep until it is reloaded). Awake with the lid closed, the battery
            // runs flat; a clean shutdown is the better outcome.
            let on_battery = !power::on_ac(&self.fs).ok().flatten().unwrap_or(false);
            if on_battery && hibernate::lid_closed(&self.fs) {
                eprintln!("tailwind-g14d: can't sleep or hibernate, on battery with the lid closed: powering off");
                let _ = login.power_off(false).await;
            } else {
                eprintln!("tailwind-g14d: can't sleep or hibernate (a restart usually fixes this)");
            }
            return;
        }
        let Some(at) = self.alarm.lock().await.take() else { return };
        if let Err(e) = hibernate::clear_alarm(&self.fs) {
            eprintln!("tailwind-g14d: clearing wake alarm: {e}");
        }
        if hibernate::now() < at - 60 {
            return; // woken by the user
        }
        let on_ac = power::on_ac(&self.fs).ok().flatten().unwrap_or(false);
        if self.alarm_shutdown.swap(false, Ordering::SeqCst) {
            if on_ac {
                eprintln!("tailwind-g14d: shutdown timer reached on AC power: back to sleep");
                let _ = login.suspend(false).await;
            } else {
                self.shutdown_after_sleep(login).await;
            }
            return;
        }
        if on_ac && !self.settings.lock().await.hibernate_on_ac {
            eprintln!("tailwind-g14d: hibernate timer reached on AC power: back to sleep");
            if let Err(e) = login.suspend(false).await {
                eprintln!("tailwind-g14d: suspend: {e}");
            }
            return;
        }
        self.hibernate_now(login, "asleep long enough", false).await;
    }

    /// Asleep long enough on battery with hibernation locked: shut down cleanly, Tailwind's
    /// stand-in for hibernating. Not while something important runs (package installs,
    /// virtual machines, apps that asked logind not to be interrupted): then back to sleep,
    /// and the timer starts again.
    async fn shutdown_after_sleep(&self, login: &LoginProxy<'_>) {
        let mut busy = hibernate::busy_programs(&self.fs);
        busy.extend(app_inhibitors(login).await);
        if !busy.is_empty() {
            eprintln!("tailwind-g14d: asleep long enough, but {} running: back to sleep", busy.join(", "));
            let _ = login.suspend(false).await;
            return;
        }
        self.power_off(login, "asleep long enough on battery").await;
    }

    /// Save the desktop session (Plasma reopens its apps at the next login), then power off.
    pub async fn power_off(&self, login: &LoginProxy<'_>, why: &str) {
        eprintln!("tailwind-g14d: {why}: shutting down");
        if self.fs.is_dry_run() {
            return;
        }
        save_desktop_sessions().await;
        if let Err(e) = login.power_off(false).await {
            eprintln!("tailwind-g14d: power off: {e}");
        }
    }

    /// The hibernation we asked for didn't happen (logged by systemd-sleep and the kernel).
    async fn hibernate_failed(&self, login: &LoginProxy<'_>, critical: bool) {
        let on_battery = !power::on_ac(&self.fs).ok().flatten().unwrap_or(false);
        if critical && on_battery {
            eprintln!("tailwind-g14d: hibernation failed with the battery nearly empty: powering off");
            let _ = login.power_off(false).await;
            return;
        }
        eprintln!("tailwind-g14d: hibernation failed; sleeping again (no hibernate timer this time)");
        self.resleeping.store(true, Ordering::SeqCst);
        if let Err(e) = login.suspend(false).await {
            self.resleeping.store(false, Ordering::SeqCst);
            eprintln!("tailwind-g14d: suspend: {e}");
        }
    }

    /// Move zram swap out of the way for the hibernation image (see `hibernate.rs`), if the
    /// disk swap has room for what it holds.
    async fn zram_off(&self) {
        if self.fs.is_dry_run() {
            return;
        }
        let (size, used) = hibernate::disk_swap_kib(&self.fs);
        let mut room = size.saturating_sub(used);
        let mut off = Vec::new();
        for (dev, prio) in hibernate::zram_swaps(&self.fs) {
            let data = hibernate::zram_data_kib(&self.fs, &dev);
            if data + 512 * 1024 > room {
                eprintln!("tailwind-g14d: keeping {dev} on: its {} MiB don't fit in the disk swap", data / 1024);
                continue;
            }
            let t = std::time::Instant::now();
            match tokio::process::Command::new("swapoff").arg(&dev).status().await {
                Ok(s) if s.success() => {
                    eprintln!("tailwind-g14d: {dev} off for the hibernation ({} MiB moved, {:.1} s)", data / 1024, t.elapsed().as_secs_f32());
                    room -= data;
                    off.push((dev, prio));
                }
                r => eprintln!("tailwind-g14d: swapoff {dev}: {r:?}"),
            }
        }
        *self.zram_off.lock().await = off;
    }

    async fn zram_back_on(&self) {
        let off = std::mem::take(&mut *self.zram_off.lock().await);
        for (dev, prio) in off {
            match tokio::process::Command::new("swapon").args(["-p", &prio.to_string(), &dev]).status().await {
                Ok(s) if s.success() => eprintln!("tailwind-g14d: {dev} back on"),
                r => eprintln!("tailwind-g14d: swapon {dev}: {r:?}"),
            }
        }
    }

    /// Close what blocks hibernation, then hibernate. Falls back to sleeping.
    pub async fn hibernate_now(&self, login: &LoginProxy<'_>, why: &str, critical: bool) {
        let fs = Sysfs::with_root(self.fs.path("/")).dry_run(self.fs.is_dry_run());
        let closed = tokio::task::spawn_blocking(move || hibernate::close_blockers(&fs, std::time::Duration::from_secs(8)))
            .await
            .unwrap_or_default();
        if !closed.is_empty() {
            eprintln!("tailwind-g14d: closed before hibernating: {}", closed.join(", "));
        }
        if !hibernate::available(&self.fs) {
            eprintln!("tailwind-g14d: {why}, but hibernation is unavailable; sleeping instead");
            let _ = login.suspend(false).await;
            return;
        }
        eprintln!("tailwind-g14d: {why}: hibernating");
        self.zram_off().await;
        self.hibernating.store(true, Ordering::SeqCst);
        self.hibernating_critical.store(critical, Ordering::SeqCst);
        if let Err(e) = login.hibernate(false).await {
            self.hibernating.store(false, Ordering::SeqCst);
            self.zram_back_on().await;
            eprintln!("tailwind-g14d: hibernate failed ({e}); sleeping instead");
            let _ = login.suspend(false).await;
        }
    }

    /// Awake on battery and nearly empty: hibernate before the critical shutdown.
    /// Warns first (`HibernateWarning` signal, shown by the tray) and waits
    /// [`hibernate::WARNING_SECS`]; plugging in or `CancelHibernate` stops it. Once
    /// stopped or done, it waits for the battery to be charged above the threshold.
    pub async fn check_battery(&self, conn: &Connection, login: &LoginProxy<'_>) {
        let low = |fs: &Sysfs| -> Option<u8> {
            let b = power::battery(fs).ok().flatten()?;
            (b.status.eq_ignore_ascii_case("discharging") && b.capacity_pct <= hibernate::CRITICAL_PCT).then_some(b.capacity_pct)
        };
        let Some(pct) = low(&self.fs) else {
            self.critical_done.store(false, Ordering::SeqCst);
            return;
        };
        let locked = hibernate::locked_down(&self.fs);
        // Locked (Game mode): always shut down cleanly rather than run flat.
        if (!locked && self.settings.lock().await.hibernate_after_min == 0) || self.critical_done.swap(true, Ordering::SeqCst) {
            return;
        }
        self.cancel.store(false, Ordering::SeqCst);
        if locked {
            let reason = format!("Battery at {pct} %");
            eprintln!("tailwind-g14d: {reason}: shutting down in {} s unless plugged in or cancelled", hibernate::WARNING_SECS);
            if let Ok(i) = conn.object_server().interface::<_, Control>(tailwind_ipc::PATH).await {
                Control::shutdown_warning(i.signal_emitter(), hibernate::WARNING_SECS, &reason).await.ok();
            }
            for _ in 0..hibernate::WARNING_SECS {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                if self.cancel.load(Ordering::SeqCst) {
                    eprintln!("tailwind-g14d: low-battery shutdown cancelled");
                    return;
                }
                if low(&self.fs).is_none() {
                    eprintln!("tailwind-g14d: plugged in; not shutting down");
                    return;
                }
            }
            self.power_off(login, &reason).await;
            return;
        }
        let closing: Vec<String> = hibernate::blockers(&self.fs).into_iter().map(|(_, n)| n).collect();
        let reason = format!("Battery at {pct} %");
        eprintln!("tailwind-g14d: {reason}: hibernating in {} s unless plugged in or cancelled", hibernate::WARNING_SECS);
        if let Ok(i) = conn.object_server().interface::<_, Control>(tailwind_ipc::PATH).await {
            Control::hibernate_warning(i.signal_emitter(), hibernate::WARNING_SECS, &reason, closing).await.ok();
        }
        for _ in 0..hibernate::WARNING_SECS {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if self.cancel.load(Ordering::SeqCst) {
                eprintln!("tailwind-g14d: low-battery hibernate cancelled");
                return;
            }
            if low(&self.fs).is_none() {
                eprintln!("tailwind-g14d: plugged in; not hibernating");
                return;
            }
        }
        self.hibernate_now(login, &reason, true).await;
    }

    pub fn cancel_hibernate(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub async fn set_hibernate(&self, after_min: u32, on_ac: bool) -> fdo::Result<()> {
        if after_min > 24 * 60 {
            return Err(fdo::Error::InvalidArgs("at most 24 hours".into()));
        }
        self.update(&format!("hibernate after {after_min} min (on AC: {on_ac})"), |s| {
            s.hibernate_after_min = after_min;
            s.hibernate_on_ac = on_ac;
        })
        .await
    }

    pub async fn set_shutdown_after(&self, after_min: u32) -> fdo::Result<()> {
        if after_min > 24 * 60 {
            return Err(fdo::Error::InvalidArgs("at most 24 hours".into()));
        }
        self.update(&format!("shut down after sleeping {after_min} min (hibernation locked)"), |s| s.shutdown_after_min = after_min).await
    }

    /// Every 10 s: re-send SMU power limits if Custom uses any (the firmware can drop them).
    pub async fn reapply_low_limits(&self) {
        let s = self.settings.lock().await;
        if !s.custom_active || tailwind_hw::platform::profile(&self.fs).ok().flatten().as_deref() != Some(s.custom.base.as_str()) {
            return;
        }
        let l = policy::low_limits(&self.fs, &s.custom);
        if let Err(e) = crate::smu::apply(&self.fs, &l) {
            eprintln!("tailwind-g14d: low power limits: {e}");
        }
    }

    /// Re-send the saved lighting (startup; the controller may have lost it).
    pub async fn restore_aura(&self) {
        let s = self.settings.lock().await;
        if let Some(e) = &s.aura {
            if let Err(err) = tailwind_hw::aura::apply(&self.fs, e) {
                eprintln!("tailwind-g14d: keyboard lighting: {err}");
            }
        }
    }

    /// Leave Custom (limits and fans back to firmware control). No-op if not active.
    async fn end_custom(&self, why: &str) {
        let mut cur = self.settings.lock().await;
        if !cur.custom_active {
            return;
        }
        let released = policy::release_custom(&self.fs).unwrap_or_else(|e| vec![format!("release failed: {e}")]);
        let mut next = cur.clone();
        next.custom_active = false;
        if let Err(e) = self.save(&next) {
            eprintln!("tailwind-g14d: saving settings: {e}");
        }
        *cur = next;
        eprintln!("tailwind-g14d: {why}: custom profile off{}", if released.is_empty() { String::new() } else { format!(" ({})", released.join(", ")) });
    }

    /// Something is about to switch profiles on its own for the next `secs` (power source
    /// changed, login, resume): such a switch keeps Custom instead of ending it.
    pub fn expect_auto_switch(&self, secs: u64) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        let mut a = self.auto_switch_until.lock().unwrap();
        *a = Some(a.map_or(until, |t| t.max(until)));
    }

    fn in_auto_window(&self) -> bool {
        self.auto_switch_until.lock().unwrap().is_some_and(|t| std::time::Instant::now() < t)
    }

    /// power-profiles-daemon switched profile (our own request, Fn+F5, the Plasma battery
    /// applet, Plasma's automatic per-power-source profile...). A switch away from Custom's
    /// base ends Custom, except right after plugging in/unplugging, login or resume: that
    /// is Plasma's automatic switch, and Custom switches back to its base instead.
    /// Returns whether Custom ended.
    pub async fn profile_changed(&self, conn: &Connection, ppd_profile: &str) -> bool {
        let base = {
            let s = self.settings.lock().await;
            if !s.custom_active {
                return false;
            }
            s.custom.base.clone()
        };
        if tailwind_ipc::platform_name(ppd_profile) == Some(base.as_str()) {
            return false;
        }
        if self.in_auto_window() {
            match ppd::switch(conn, &self.fs, &base).await {
                Ok(()) => {
                    eprintln!("tailwind-g14d: automatic switch to {ppd_profile}: keeping Custom (back on {base})");
                    return false;
                }
                Err(e) => eprintln!("tailwind-g14d: keeping Custom after an automatic switch failed: {e}"),
            }
        }
        self.end_custom(&format!("profile changed to {ppd_profile}")).await;
        true
    }

    /// Package watts since the previous call (callers poll every few seconds; readings
    /// closer than 0.5 s apart keep the last value).
    fn package_w(&self) -> Option<f64> {
        let now = std::time::Instant::now();
        let reading = tailwind_hw::rapl::energy_uj(&self.fs)?;
        let mut r = self.rapl.lock().unwrap();
        match r.0 {
            Some((t, _)) if now.duration_since(t).as_secs_f64() < 0.5 => r.1,
            Some((t, prev)) if now.duration_since(t).as_secs() < 120 => {
                r.1 = tailwind_hw::rapl::watts(prev, reading, now.duration_since(t).as_secs_f64());
                r.0 = Some((now, reading));
                r.1
            }
            _ => {
                r.0 = Some((now, reading));
                None
            }
        }
    }

    /// Processes holding the dGPU, rescanned at most every 2 s (a scan reads every open
    /// file of every process).
    fn gpu_users(&self, pci: Option<&str>) -> Vec<GpuUser> {
        let mut c = self.gpu_users.lock().unwrap();
        if let Some((t, p, users)) = c.as_ref() {
            if t.elapsed() < std::time::Duration::from_secs(2) && p.as_deref() == pci {
                return users.clone();
            }
        }
        let users = gpulock::users(&self.fs, pci);
        *c = Some((std::time::Instant::now(), pci.map(String::from), users.clone()));
        users
    }

    pub async fn status(&self) -> Status {
        let settings = self.settings.lock().await.clone();
        let hw = Snapshot::read(&self.fs);
        let pci = hw.dgpu.as_ref().and_then(|g| g.pci.clone());
        Status {
            daemon_version: env!("CARGO_PKG_VERSION").into(),
            settings,
            gpu_locked: pci.is_some() && gpulock::is_locked(&self.fs),
            gpu_lock_effective: gpulock::lock_effective(&self.fs),
            gpu_pending_reboot: gpulock::pending(&self.fs),
            gpu_users: self.gpu_users(pci.as_deref()),
            low_power_limits: crate::smu::available(&self.fs),
            hibernate_configured: self.fs.read_opt("/sys/power/resume").ok().flatten().is_some_and(|r| r != "0:0"),
            hibernate_blockers: hibernate::blockers(&self.fs).into_iter().map(|(_, n)| n).collect(),
            hibernate_locked: hibernate::locked_down(&self.fs),
            secure_boot: crate::secureboot::state(&self.fs),
            package_w: self.package_w(),
            notices: self
                .fs
                .read_opt("/var/lib/tailwind-g14/notices")
                .ok()
                .flatten()
                .map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
                .unwrap_or_default(),
            hw,
        }
    }
}

/// The last run of a systemd sleep unit succeeded (`Result=success`). Unknown counts as
/// success, so a missing systemctl never triggers a fallback.
async fn sleep_succeeded(unit: &str) -> bool {
    match tokio::process::Command::new("systemctl").args(["show", "-p", "Result", "--value", unit]).output().await {
        Ok(o) => {
            let r = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if r != "success" && !r.is_empty() {
                eprintln!("tailwind-g14d: {unit}: {r}");
            }
            r == "success" || r.is_empty()
        }
        Err(_) => true,
    }
}

pub struct Control(pub Arc<Daemon>);

/// User name of the D-Bus caller (their face models).
async fn caller_name(c: &Connection, h: &Header<'_>) -> fdo::Result<String> {
    let sender = h.sender().ok_or_else(|| fdo::Error::Failed("no sender".into()))?;
    let uid = fdo::DBusProxy::new(c).await?.get_connection_unix_user(sender.clone().into()).await?;
    let passwd = fs::read_to_string("/etc/passwd").map_err(|e| fdo::Error::Failed(e.to_string()))?;
    passwd
        .lines()
        .find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.get(2) == Some(&uid.to_string().as_str())).then(|| f[0].to_string())
        })
        .ok_or_else(|| fdo::Error::Failed(format!("no user for uid {uid}")))
}

/// Run the howdy CLI (as root), feeding `input` to its prompts.
async fn howdy(args: &[&str], input: &str) -> fdo::Result<String> {
    use tokio::io::AsyncWriteExt;
    let mut child = tokio::process::Command::new("howdy")
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| fdo::Error::Failed(format!("howdy: {e}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes()).await.ok();
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), child.wait_with_output())
        .await
        .map_err(|_| fdo::Error::Failed("howdy took too long".into()))?
        .map_err(|e| fdo::Error::Failed(e.to_string()))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        Ok(text.trim().lines().last().unwrap_or("done").to_string())
    } else {
        Err(fdo::Error::Failed(text.trim().lines().last().unwrap_or("howdy failed").to_string()))
    }
}

#[interface(name = "io.github.dash1101.TailwindG14.Daemon1")]
impl Control {
    /// Full state as JSON (see `tailwind_ipc::Status`).
    async fn get_status(&self) -> fdo::Result<String> {
        serde_json::to_string(&self.0.status().await).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// "auto", "eco" or "integrated".
    async fn set_gpu_mode(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        mode: &str,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        let m: GpuMode = mode.parse().map_err(fdo::Error::InvalidArgs)?;
        if m == GpuMode::Integrated {
            let g = gpu::read(&self.0.fs).map_err(|e| fdo::Error::Failed(e.to_string()))?;
            if g.mux == Some(gpu::Mux::Dgpu) {
                return Err(fdo::Error::Failed("the MUX routes the panel through the dGPU; switch the MUX to hybrid first".into()));
            }
        }
        self.0.update(&format!("GPU mode {m}"), |s| s.gpu_mode = m).await?;
        Self::changed(&e).await.ok();
        Ok(())
    }

    async fn set_eco_on_battery(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        enabled: bool,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        self.0.update(&format!("eco on battery {enabled}"), |s| s.eco_on_battery = enabled).await?;
        Self::changed(&e).await.ok();
        Ok(())
    }

    async fn set_panel_overdrive(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        on_ac: bool,
        on_battery: bool,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        self.0
            .update(&format!("overdrive ac={on_ac} battery={on_battery}"), |s| {
                s.overdrive_on_ac = on_ac;
                s.overdrive_on_battery = on_battery;
            })
            .await?;
        Self::changed(&e).await.ok();
        Ok(())
    }

    /// 20-100 %.
    async fn set_charge_limit(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        percent: u8,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        power::set_charge_limit(&self.0.fs, percent).map_err(|e| fdo::Error::Failed(e.to_string()))?;
        eprintln!("tailwind-g14d: charge limit {percent}%");
        Self::changed(&e).await.ok();
        Ok(())
    }

    /// "quiet", "balanced", "performance" or "custom".
    async fn set_profile(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        name: &str,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        let r = self.0.set_profile(c, name).await;
        Self::changed(&e).await.ok();
        r
    }

    /// JSON of `tailwind_ipc::CustomProfile`. Applied at once if Custom is active.
    async fn set_custom_profile(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        json: &str,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        let p: CustomProfile = serde_json::from_str(json).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        let r = self.0.set_custom(c, p).await;
        Self::changed(&e).await.ok();
        r
    }

    /// Hibernate after `after_min` minutes asleep (0 = never); `on_ac`: also when plugged in.
    async fn set_hibernate(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        after_min: u32,
        on_ac: bool,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        self.0.set_hibernate(after_min, on_ac).await?;
        Self::changed(&e).await.ok();
        Ok(())
    }

    /// Face unlock state for the calling user (JSON of face::FaceStatus).
    async fn get_face(&self, #[zbus(header)] h: Header<'_>, #[zbus(connection)] c: &Connection) -> fdo::Result<String> {
        let user = caller_name(c, &h).await?;
        serde_json::to_string(&crate::face::status(&self.0.fs, &user)).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// Howdy master switch, strictness (certainty: lower = stricter), failed-attempt snapshots.
    async fn set_face_options(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        enabled: bool,
        certainty: f64,
        save_failed: bool,
    ) -> fdo::Result<()> {
        crate::polkit::authorize_action(c, &h, tailwind_ipc::POLKIT_ACTION_FACE).await?;
        crate::face::set_options(&self.0.fs, enabled, certainty, save_failed).map_err(fdo::Error::Failed)?;
        eprintln!("tailwind-g14d: face unlock enabled={enabled} certainty={certainty:.1} save_failed={save_failed}");
        Self::changed(&e).await.ok();
        Ok(())
    }

    /// place: "lock", "sudo" or "polkit".
    async fn set_face_place(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        place: &str,
        enabled: bool,
    ) -> fdo::Result<()> {
        crate::polkit::authorize_action(c, &h, tailwind_ipc::POLKIT_ACTION_FACE).await?;
        let p = crate::face::Place::parse(place).ok_or_else(|| fdo::Error::InvalidArgs(format!("unknown place {place:?}")))?;
        crate::face::set_place(&self.0.fs, p, enabled).map_err(fdo::Error::Failed)?;
        eprintln!("tailwind-g14d: face unlock for {place}: {enabled}");
        Self::changed(&e).await.ok();
        Ok(())
    }

    /// Enrol another face model for the caller (looks at the IR camera for a few seconds).
    async fn add_face(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        label: &str,
    ) -> fdo::Result<String> {
        crate::polkit::authorize_action(c, &h, tailwind_ipc::POLKIT_ACTION_FACE).await?;
        let user = caller_name(c, &h).await?;
        let label: String = label.chars().filter(|ch| ch.is_alphanumeric() || " -_".contains(*ch)).take(24).collect();
        let out = howdy(&["-U", &user, "-y", "add"], &format!("{}\n", if label.is_empty() { "face" } else { &label })).await?;
        Self::changed(&e).await.ok();
        Ok(out)
    }

    async fn remove_face(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        id: u32,
    ) -> fdo::Result<()> {
        crate::polkit::authorize_action(c, &h, tailwind_ipc::POLKIT_ACTION_FACE).await?;
        let user = caller_name(c, &h).await?;
        howdy(&["-U", &user, "-y", "remove", &id.to_string()], "").await?;
        Self::changed(&e).await.ok();
        Ok(())
    }

    /// Stop a pending low-battery hibernate (from the warning notification).
    async fn cancel_hibernate(&self, #[zbus(header)] h: Header<'_>, #[zbus(connection)] c: &Connection) -> fdo::Result<()> {
        authorize(c, &h).await?;
        self.0.cancel_hibernate();
        Ok(())
    }

    /// While hibernation is locked: minutes asleep on battery before a clean shutdown (0 = never).
    async fn set_shutdown_after(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        after_min: u32,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        self.0.set_shutdown_after(after_min).await?;
        Self::changed(&e).await.ok();
        Ok(())
    }

    /// "game" or "hibernation", at the next restart (confirmed in shim's MokManager); the
    /// mode already in effect cancels a pending switch. Always asks for the admin password.
    /// Returns what will happen, for the user.
    async fn set_secure_boot_mode(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        mode: &str,
    ) -> fdo::Result<String> {
        let validation = match mode {
            "game" => true,
            "hibernation" => false,
            m => return Err(fdo::Error::InvalidArgs(format!("unknown mode {m:?} (game or hibernation)"))),
        };
        crate::polkit::authorize_action(c, &h, tailwind_ipc::POLKIT_ACTION_SECURE_BOOT).await?;
        let r = crate::secureboot::request(&self.0.fs, validation).await.map_err(fdo::Error::Failed);
        match &r {
            Ok(m) => eprintln!("tailwind-g14d: Secure Boot mode: {m}"),
            Err(err) => eprintln!("tailwind-g14d: Secure Boot mode: {err}"),
        }
        Self::changed(&e).await.ok();
        r
    }

    /// The machine will shut down in `seconds` (battery nearly empty, hibernation locked)
    /// unless cancelled with `CancelHibernate`.
    #[zbus(signal)]
    pub async fn shutdown_warning(e: &SignalEmitter<'_>, seconds: u32, reason: &str) -> zbus::Result<()>;

    /// The machine will hibernate in `seconds` unless cancelled; `closing`: programs
    /// that will be closed first.
    #[zbus(signal)]
    pub async fn hibernate_warning(e: &SignalEmitter<'_>, seconds: u32, reason: &str, closing: Vec<String>) -> zbus::Result<()>;

    /// JSON of `tailwind_hw::aura::Effect`.
    async fn set_aura(
        &self,
        #[zbus(header)] h: Header<'_>,
        #[zbus(connection)] c: &Connection,
        #[zbus(signal_emitter)] e: SignalEmitter<'_>,
        json: &str,
    ) -> fdo::Result<()> {
        authorize(c, &h).await?;
        let effect: tailwind_hw::aura::Effect = serde_json::from_str(json).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        self.0.set_aura(effect).await?;
        Self::changed(&e).await.ok();
        Ok(())
    }

    /// Emitted after any change; clients call GetStatus again.
    #[zbus(signal)]
    pub async fn changed(e: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Apps holding a logind "block" inhibitor for sleep or shutdown (a download, a call, an
/// install): they asked not to be interrupted. Desktop key handling ("handle-*") and our
/// own are left out.
async fn app_inhibitors(login: &LoginProxy<'_>) -> Vec<String> {
    let Ok(list) = login.list_inhibitors().await else { return Vec::new() };
    let mut out: Vec<String> = list
        .into_iter()
        .filter(|(what, who, _, mode, _, _)| {
            mode == "block"
                && who != "tailwind-g14d"
                && what.split(':').any(|w| w == "sleep" || w == "shutdown")
        })
        .map(|(_, who, why, ..)| if why.is_empty() { who } else { format!("{who} ({why})") })
        .collect();
    out.dedup();
    out
}

/// Ask each logged-in user's Plasma to save its session as the one to restore at the next
/// login (what a normal logout does), so apps reopen after our shutdown.
async fn save_desktop_sessions() {
    let Ok(dirs) = std::fs::read_dir("/run/user") else { return };
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    for d in dirs.flatten() {
        let uid = d.file_name().to_string_lossy().to_string();
        if uid.parse::<u32>().map_or(true, |u| u < 1000) || !d.path().join("bus").exists() {
            continue;
        }
        let Some(user) = passwd.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 2 && f[2] == uid).then(|| f[0].to_string())
        }) else {
            continue;
        };
        let run = tokio::process::Command::new("runuser")
            .args(["-u", &user, "--", "env"])
            .arg(format!("DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{uid}/bus"))
            .arg(format!("XDG_RUNTIME_DIR=/run/user/{uid}"))
            .args(["busctl", "--user", "--timeout=20", "call", "org.kde.ksmserver", "/KSMServer"])
            .args(["org.kde.KSMServerInterface", "saveCurrentSessionAs", "s", "saved at previous logout"])
            .output();
        match tokio::time::timeout(std::time::Duration::from_secs(25), run).await {
            Ok(Ok(o)) if o.status.success() => eprintln!("tailwind-g14d: saved {user}'s desktop session"),
            Ok(Ok(o)) => eprintln!("tailwind-g14d: saving {user}'s session: {}", String::from_utf8_lossy(&o.stderr).trim()),
            Ok(Err(e)) => eprintln!("tailwind-g14d: saving {user}'s session: {e}"),
            Err(_) => eprintln!("tailwind-g14d: saving {user}'s session: no answer in 25 s"),
        }
    }
}
