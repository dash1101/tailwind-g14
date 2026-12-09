//! D-Bus proxies the tray talks to.

#[zbus::proxy(interface = "io.github.dash1101.TailwindG14.Daemon1", default_service = "io.github.dash1101.TailwindG14.Daemon", default_path = "/io/github/dash1101/TailwindG14/Daemon")]
pub trait Control {
    fn get_status(&self) -> zbus::Result<String>;
    fn set_gpu_mode(&self, mode: &str) -> zbus::Result<()>;
    fn set_eco_on_battery(&self, enabled: bool) -> zbus::Result<()>;
    fn set_panel_overdrive(&self, on_ac: bool, on_battery: bool) -> zbus::Result<()>;
    /// quiet / balanced / performance / custom
    fn set_profile(&self, name: &str) -> zbus::Result<()>;
    fn cancel_hibernate(&self) -> zbus::Result<()>;
    #[zbus(signal)]
    fn hibernate_warning(&self, seconds: u32, reason: String, closing: Vec<String>) -> zbus::Result<()>;
    #[zbus(signal)]
    fn shutdown_warning(&self, seconds: u32, reason: String) -> zbus::Result<()>;
    #[zbus(signal)]
    fn changed(&self) -> zbus::Result<()>;
}

/// power-profiles-daemon (KDE's battery applet uses the same, so both stay in sync).
#[zbus::proxy(
    interface = "org.freedesktop.UPower.PowerProfiles",
    default_service = "org.freedesktop.UPower.PowerProfiles",
    default_path = "/org/freedesktop/UPower/PowerProfiles"
)]
pub trait PowerProfiles {
    #[zbus(property)]
    fn active_profile(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_active_profile(&self, profile: &str) -> zbus::Result<()>;
}

#[zbus::proxy(interface = "org.freedesktop.UPower", default_service = "org.freedesktop.UPower", default_path = "/org/freedesktop/UPower")]
pub trait UPower {
    #[zbus(property)]
    fn on_battery(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
    interface = "org.freedesktop.UPower.KbdBacklight",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower/KbdBacklight"
)]
pub trait KbdBacklight {
    fn get_brightness(&self) -> zbus::Result<i32>;
    fn get_max_brightness(&self) -> zbus::Result<i32>;
    fn set_brightness(&self, value: i32) -> zbus::Result<()>;
    #[zbus(signal)]
    fn brightness_changed(&self, value: i32) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
pub trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;
    #[zbus(signal)]
    fn action_invoked(&self, id: u32, action_key: String) -> zbus::Result<()>;
}
