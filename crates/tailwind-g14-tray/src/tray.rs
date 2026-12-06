//! The StatusNotifierItem: icon, tooltip and quick-action menu. It only renders
//! `State` and sends `Cmd`s; all work happens in the main loop.

use crate::{config::TrayConfig, screen::Panel};
use tailwind_hw::Snapshot;
use tailwind_ipc::{GpuMode, Status};
use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{MenuItem, ToolTip};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, Clone)]
pub enum Cmd {
    Refresh,
    Profile(&'static str),
    GpuMode(GpuMode),
    EcoOnBattery(bool),
    RefreshRate(u32),
    /// Touchpad gesture: volume steps (negative = down).
    VolumeStep(i32),
    ToggleMute,
    Gestures { step: u32, swipe: bool, tap: bool },
    Sound { profile: String, custom: [f64; 10], headphones: bool },
    /// Re-apply the sound profile (startup, filter restarted, headphones plugged/unplugged).
    SoundReapply,
    Vrr(crate::screen::Vrr),
    AutoRefresh(bool),
    Kbd(i32),
    Overdrive { on_ac: bool, on_battery: bool },
    Restart,
    OpenApp,
    Quit,
}

#[derive(Clone, Default)]
pub struct State {
    /// From tailwind-g14d; None if the daemon is not running.
    pub daemon: Option<Status>,
    /// Read locally from sysfs (cheap, for the live parts).
    pub local: Option<Snapshot>,
    /// power-profiles-daemon name
    pub profile: Option<String>,
    pub panel: Option<Panel>,
    /// (level, max)
    pub kbd: Option<(i32, i32)>,
    pub config: TrayConfig,
}

/// power-profiles-daemon names, plus tailwind-g14d's "custom".
pub const PROFILES: [(&str, &str); 4] =
    [("power-saver", "Quiet"), ("balanced", "Balanced"), ("performance", "Performance"), ("custom", "Custom")];

fn hm(h: f64) -> String {
    let m = (h * 60.0).round() as u64;
    if m >= 60 {
        format!("{}h {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

impl State {
    pub fn battery_line(&self) -> String {
        let Some(b) = self.local.as_ref().and_then(|s| s.battery.as_ref()) else {
            return "No battery information".into();
        };
        let watts = b.power_w.filter(|w| *w > 0.05).map(|w| format!(" · {w:.1} W")).unwrap_or_default();
        match (b.status.as_str(), b.hours_left()) {
            ("Discharging", Some(h)) => format!("Battery {}%{watts} · {} left", b.capacity_pct, hm(h)),
            ("Charging", Some(h)) => format!("Charging {}%{watts} · full in {}", b.capacity_pct, hm(h)),
            ("Charging", None) => format!("Charging {}%", b.capacity_pct),
            ("Discharging", None) => format!("Battery {}%{watts}", b.capacity_pct),
            _ => format!("Plugged in · {}%", b.capacity_pct),
        }
    }

    pub fn gpu_line(&self) -> String {
        let g = self.local.as_ref().and_then(|s| s.dgpu.as_ref());
        let Some(g) = g.filter(|g| g.on_bus()) else {
            return "NVIDIA GPU: off".into();
        };
        let locked = self.daemon.as_ref().is_some_and(|d| d.gpu_locked);
        let effective = self.daemon.as_ref().is_none_or(|d| d.gpu_lock_effective);
        let state = if g.asleep() { "asleep" } else { "active" };
        let lock = match (locked, effective) {
            (false, _) => "",
            (true, true) => ", locked (Eco)",
            (true, false) => ", locked (Eco: restart once for full effect)",
        };
        let mut s = format!("NVIDIA GPU: {state}{lock}");
        if let Some(d) = &self.daemon {
            let apps: Vec<&str> = d.app_gpu_users().map(|u| u.name.as_str()).collect();
            if !apps.is_empty() {
                s += &format!(" · used by {}", apps.join(", "));
            }
        }
        s
    }

    /// The PPD profile, or "custom" while tailwind-g14d's custom profile is active.
    pub fn active_profile(&self) -> Option<&str> {
        if self.daemon.as_ref().is_some_and(|d| d.settings.custom_active) {
            Some("custom")
        } else {
            self.profile.as_deref()
        }
    }

    fn profile_label(&self) -> &'static str {
        PROFILES.iter().find(|(p, _)| Some(*p) == self.active_profile()).map(|(_, l)| *l).unwrap_or("Unknown")
    }
}

pub struct G14Tray {
    pub st: State,
    pub tx: UnboundedSender<Cmd>,
}

fn info<T>(label: impl Into<String>) -> MenuItem<T> {
    StandardItem { label: label.into(), enabled: false, ..Default::default() }.into()
}

fn send(t: &mut G14Tray, c: Cmd) {
    let _ = t.tx.send(c);
}

impl ksni::Tray for G14Tray {
    /// Left click opens the control center; right click shows the menu.
    fn activate(&mut self, _x: i32, _y: i32) {
        send(self, Cmd::OpenApp);
    }

    fn id(&self) -> String {
        "tailwind-g14".into()
    }

    fn title(&self) -> String {
        "Tailwind G14".into()
    }

    fn icon_name(&self) -> String {
        match self.st.active_profile() {
            Some("custom") => "configure-symbolic",
            Some("power-saver") => "battery-profile-powersave-symbolic",
            Some("performance") => "battery-profile-performance-symbolic",
            _ => "battery-profile-balanced-symbolic",
        }
        .into()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "Tailwind G14".into(),
            description: format!("{}\n{} profile\n{}", self.st.battery_line(), self.st.profile_label(), self.st.gpu_line()),
            ..Default::default()
        }
    }

    fn menu_about_to_show(&mut self) {
        send(self, Cmd::Refresh);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let st = &self.st;
        let mut m: Vec<MenuItem<Self>> = vec![
            StandardItem {
                label: "Open Tailwind G14".into(),
                icon_name: "preferences-system".into(),
                activate: Box::new(|t: &mut Self| send(t, Cmd::OpenApp)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            info(st.battery_line()),
            info(st.gpu_line()),
            MenuItem::Separator,
        ];

        // Power profile
        m.push(info("Power profile"));
        m.push(
            RadioGroup {
                selected: PROFILES.iter().position(|(p, _)| Some(*p) == st.active_profile()).unwrap_or(1),
                select: Box::new(|t: &mut Self, i| send(t, Cmd::Profile(PROFILES[i].0))),
                options: PROFILES.iter().map(|(_, l)| RadioItem { label: (*l).into(), ..Default::default() }).collect(),
            }
            .into(),
        );
        m.push(MenuItem::Separator);

        // GPU
        m.push(info("NVIDIA GPU mode"));
        match &st.daemon {
            None => m.push(info("Unavailable: tailwind-g14d is not running")),
            Some(d) => {
                let mode = d.settings.gpu_mode;
                m.push(
                    RadioGroup {
                        selected: GpuMode::ALL.iter().position(|x| *x == mode).unwrap_or(0),
                        select: Box::new(|t: &mut Self, i| send(t, Cmd::GpuMode(GpuMode::ALL[i]))),
                        options: GpuMode::ALL
                            .iter()
                            .map(|x| RadioItem { label: x.label().into(), ..Default::default() })
                            .collect(),
                    }
                    .into(),
                );
                let eco_bat = d.settings.eco_on_battery;
                m.push(
                    CheckmarkItem {
                        label: "Eco automatically on battery".into(),
                        checked: eco_bat,
                        enabled: mode == GpuMode::Auto,
                        activate: Box::new(move |t: &mut Self| send(t, Cmd::EcoOnBattery(!eco_bat))),
                        ..Default::default()
                    }
                    .into(),
                );
                if let Some(p) = d.gpu_pending_reboot {
                    m.push(info(match p {
                        GpuMode::Integrated => "Restart to power the GPU fully off",
                        _ => "Restart to turn the GPU back on",
                    }));
                    m.push(
                        StandardItem {
                            label: "Restart now…".into(),
                            icon_name: "system-reboot".into(),
                            activate: Box::new(|t: &mut Self| send(t, Cmd::Restart)),
                            ..Default::default()
                        }
                        .into(),
                    );
                }
            }
        }
        m.push(MenuItem::Separator);

        // Display
        if let Some(p) = &st.panel {
            let auto = st.config.auto_refresh;
            let mut sub: Vec<MenuItem<Self>> = vec![RadioGroup {
                selected: p.rates.iter().position(|r| *r == p.current_hz).unwrap_or(0),
                select: Box::new({
                    let rates = p.rates.clone();
                    move |t: &mut Self, i| send(t, Cmd::RefreshRate(rates[i]))
                }),
                options: p.rates.iter().map(|r| RadioItem { label: format!("{r} Hz"), ..Default::default() }).collect(),
            }
            .into()];
            if let Some(v) = p.vrr {
                use crate::screen::Vrr;
                sub.push(MenuItem::Separator);
                sub.push(info("Adaptive sync"));
                sub.push(
                    RadioGroup {
                        selected: Vrr::ALL.iter().position(|x| *x == v).unwrap_or(0),
                        select: Box::new(|t: &mut Self, i| send(t, Cmd::Vrr(Vrr::ALL[i]))),
                        options: Vrr::ALL.iter().map(|x| RadioItem { label: x.label().into(), ..Default::default() }).collect(),
                    }
                    .into(),
                );
            }
            sub.push(MenuItem::Separator);
            sub.push(
                CheckmarkItem {
                    label: format!("Automatic ({} Hz on battery)", st.config.battery_hz),
                    checked: auto,
                    activate: Box::new(move |t: &mut Self| send(t, Cmd::AutoRefresh(!auto))),
                    ..Default::default()
                }
                .into(),
            );
            m.push(SubMenu { label: format!("Refresh rate: {} Hz", p.current_hz), icon_name: "video-display".into(), submenu: sub, ..Default::default() }.into());
        }
        if let Some(d) = &st.daemon {
            let (ac, bat) = (d.settings.overdrive_on_ac, d.settings.overdrive_on_battery);
            m.push(
                SubMenu {
                    label: "Panel overdrive".into(),
                    submenu: vec![
                        CheckmarkItem {
                            label: "When plugged in".into(),
                            checked: ac,
                            activate: Box::new(move |t: &mut Self| send(t, Cmd::Overdrive { on_ac: !ac, on_battery: bat })),
                            ..Default::default()
                        }
                        .into(),
                        CheckmarkItem {
                            label: "On battery".into(),
                            checked: bat,
                            activate: Box::new(move |t: &mut Self| send(t, Cmd::Overdrive { on_ac: ac, on_battery: !bat })),
                            ..Default::default()
                        }
                        .into(),
                    ],
                    ..Default::default()
                }
                .into(),
            );
        }
        if let Some((level, max)) = st.kbd {
            const NAMES: [&str; 4] = ["Off", "Low", "Medium", "High"];
            m.push(
                SubMenu {
                    label: "Keyboard light".into(),
                    icon_name: "input-keyboard".into(),
                    submenu: vec![RadioGroup {
                        selected: level.max(0) as usize,
                        select: Box::new(|t: &mut Self, i| send(t, Cmd::Kbd(i as i32))),
                        options: (0..=max)
                            .map(|i| RadioItem {
                                label: if max == 3 { NAMES[i as usize].to_string() } else { format!("Level {i}") },
                                ..Default::default()
                            })
                            .collect(),
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }
        m.push(MenuItem::Separator);
        m.push(
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|t: &mut Self| send(t, Cmd::Quit)),
                ..Default::default()
            }
            .into(),
        );
        m
    }
}
