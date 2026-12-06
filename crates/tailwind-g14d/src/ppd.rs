//! power-profiles-daemon owns the platform profile (it also sets the CPU's EPP and
//! boost per profile), so tailwind-g14d switches profiles through it rather than sysfs.

use std::time::Duration;
use zbus::Connection;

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

/// Switch to `platform` (quiet/balanced/performance) and wait until the firmware
/// reports it, so what follows applies on top of the new profile.
pub async fn switch(conn: &Connection, fs: &tailwind_hw::Sysfs, platform: &str) -> Result<(), String> {
    let name = tailwind_ipc::ppd_name(platform).ok_or_else(|| format!("unknown profile {platform:?}"))?;
    let p = PowerProfilesProxy::new(conn).await.map_err(|e| format!("power-profiles-daemon: {e}"))?;
    p.set_active_profile(name).await.map_err(|e| format!("power-profiles-daemon: {e}"))?;
    for _ in 0..30 {
        if tailwind_hw::platform::profile(fs).ok().flatten().as_deref() == Some(platform) {
            // the firmware resets fans/limits as part of the switch; give it a moment
            tokio::time::sleep(Duration::from_millis(300)).await;
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(format!("the firmware did not switch to {platform}"))
}
