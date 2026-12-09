//! The contract between `tailwind-g14d` and its clients.
//!
//! The daemon owns the system bus name [`BUS_NAME`] and serves interface [`INTERFACE`] at
//! [`PATH`]. `GetStatus` returns a [`Status`] as JSON; setters change one thing each and
//! are authorized through polkit action [`POLKIT_ACTION`]. After every change the daemon
//! emits `Changed`, and clients fetch the status again.

use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

pub const BUS_NAME: &str = "io.github.dash1101.TailwindG14.Daemon";
pub const PATH: &str = "/io/github/dash1101/TailwindG14/Daemon";
pub const INTERFACE: &str = "io.github.dash1101.TailwindG14.Daemon1";
pub const POLKIT_ACTION: &str = "io.github.dash1101.tailwind-g14.manage";
/// Face unlock changes: always needs the password (or face) of an admin, so a program
/// running in the session can't silently enrol another face for sudo.
pub const POLKIT_ACTION_FACE: &str = "io.github.dash1101.tailwind-g14.face";
/// Switching between Game mode and Hibernation mode (always asks for the admin password).
pub const POLKIT_ACTION_SECURE_BOOT: &str = "io.github.dash1101.tailwind-g14.secure-boot";

/// What the user wants the dGPU to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuMode {
    /// The dGPU sleeps in runtime D3 and wakes when an app uses it.
    #[default]
    Auto,
    /// Kept asleep: apps are not allowed to open it, so nothing can wake it. Live, no reboot.
    Eco,
    /// Powered off in firmware, off the PCI bus. Takes effect at the next reboot.
    Integrated,
    /// MUX switched: the NVIDIA GPU drives the screen and every app uses it. Takes
    /// effect at the next reboot. Uses far more power.
    Ultimate,
}

impl GpuMode {
    pub const ALL: [GpuMode; 4] = [GpuMode::Auto, GpuMode::Eco, GpuMode::Integrated, GpuMode::Ultimate];

    pub fn as_str(self) -> &'static str {
        match self {
            GpuMode::Auto => "auto",
            GpuMode::Eco => "eco",
            GpuMode::Integrated => "integrated",
            GpuMode::Ultimate => "ultimate",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GpuMode::Auto => "Auto (sleeps when unused)",
            GpuMode::Eco => "Eco (kept off, no reboot)",
            GpuMode::Integrated => "Integrated (fully off, after reboot)",
            GpuMode::Ultimate => "Ultimate (NVIDIA drives the screen, after reboot)",
        }
    }
}

impl fmt::Display for GpuMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for GpuMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "auto" | "hybrid" => Ok(GpuMode::Auto),
            "eco" | "off" => Ok(GpuMode::Eco),
            "integrated" => Ok(GpuMode::Integrated),
            "ultimate" | "dgpu" => Ok(GpuMode::Ultimate),
            _ => Err(format!("unknown GPU mode {s:?} (auto, eco, integrated, ultimate)")),
        }
    }
}

/// A process that has the dGPU open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuUser {
    pub pid: u32,
    pub name: String,
    pub uid: u32,
}

/// User preferences the daemon applies. Stored in `/var/lib/tailwind-g14/settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub gpu_mode: GpuMode,
    /// Behave like Eco whenever running on battery (in Auto mode).
    pub eco_on_battery: bool,
    pub overdrive_on_ac: bool,
    pub overdrive_on_battery: bool,
    /// Group whose members may use the dGPU when it is not locked.
    pub gpu_group: String,
    /// The user's own profile; applied while `custom_active`.
    pub custom: CustomProfile,
    pub custom_active: bool,
    /// Keyboard lighting effect; None = leave whatever the keyboard has.
    pub aura: Option<tailwind_hw::aura::Effect>,
    /// Minutes asleep before hibernating (0 = never).
    pub hibernate_after_min: u32,
    /// Hibernate after that delay even when plugged in.
    pub hibernate_on_ac: bool,
    /// While hibernation is locked (Game mode): minutes asleep on battery before shutting
    /// down cleanly instead (0 = never).
    pub shutdown_after_min: u32,
}

/// Platform profile names (sysfs) and the power-profiles-daemon names they map to.
pub const PROFILES: [(&str, &str); 3] = [("quiet", "power-saver"), ("balanced", "balanced"), ("performance", "performance")];

pub fn ppd_name(platform: &str) -> Option<&'static str> {
    PROFILES.iter().find(|(p, _)| *p == platform).map(|(_, d)| *d)
}

pub fn platform_name(ppd: &str) -> Option<&'static str> {
    PROFILES.iter().find(|(_, d)| *d == ppd).map(|(p, _)| *p)
}

/// "Custom": a firmware profile to start from, plus the user's power limits and fan
/// curves on top. Limits the firmware's current range can't take (on battery the
/// maximum is lower) are clamped, not refused, and come back on AC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomProfile {
    /// quiet / balanced / performance
    pub base: String,
    /// Sustained CPU power limit (W).
    pub pl1: Option<u32>,
    /// Short boost limit (W).
    pub pl2: Option<u32>,
    /// Fast boost limit (W).
    pub pl3: Option<u32>,
    /// NVIDIA GPU temperature target (°C).
    pub nv_temp_target: Option<u32>,
    /// None: the base profile's built-in curve (still made "custom" so the limits apply).
    pub fan_cpu: Option<tailwind_hw::fans::Curve>,
    pub fan_gpu: Option<tailwind_hw::fans::Curve>,
}

impl Default for CustomProfile {
    fn default() -> Self {
        CustomProfile {
            base: "balanced".into(),
            pl1: None,
            pl2: None,
            pl3: None,
            nv_temp_target: None,
            fan_cpu: None,
            fan_gpu: None,
        }
    }
}

impl CustomProfile {
    pub fn validate(&self) -> Result<(), String> {
        if ppd_name(&self.base).is_none() {
            return Err(format!("unknown base profile {:?}", self.base));
        }
        for c in [&self.fan_cpu, &self.fan_gpu].into_iter().flatten() {
            tailwind_hw::fans::validate(c).map_err(|e| e.to_string())?;
        }
        for w in [self.pl1, self.pl2, self.pl3].into_iter().flatten() {
            if w < 5 {
                return Err(format!("{w} W is below the 5 W safety floor"));
            }
        }
        if let (Some(a), Some(b)) = (self.pl1, self.pl2) {
            if a > b {
                return Err("the sustained limit (PL1) can't be above the boost limit (PL2)".into());
            }
        }
        if let (Some(b), Some(c)) = (self.pl2, self.pl3) {
            if b > c {
                return Err("the boost limit (PL2) can't be above the fast limit (PL3)".into());
            }
        }
        Ok(())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            gpu_mode: GpuMode::Auto,
            eco_on_battery: false,
            overdrive_on_ac: true,
            overdrive_on_battery: false,
            gpu_group: "video".into(),
            custom: CustomProfile::default(),
            custom_active: false,
            aura: None,
            hibernate_after_min: 60,
            hibernate_on_ac: false,
            shutdown_after_min: 120,
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub daemon_version: String,
    pub settings: Settings,
    /// Apps cannot open the dGPU right now (Eco, Integrated-pending, or eco-on-battery).
    pub gpu_locked: bool,
    /// False while the NVIDIA module still gives everyone access by default, so apps
    /// can undo the lock; fixed by rebooting with the g14 modprobe options.
    #[serde(default = "yes")]
    pub gpu_lock_effective: bool,
    /// A firmware GPU change waiting for the next reboot.
    pub gpu_pending_reboot: Option<GpuMode>,
    /// Processes holding the dGPU open (root's display server included).
    pub gpu_users: Vec<GpuUser>,
    pub hw: tailwind_hw::Snapshot,
    /// Custom power limits may go below the firmware minimum (RyzenAdj installed).
    #[serde(default)]
    pub low_power_limits: bool,
    /// The kernel knows where to resume from (resume= set), so hibernation can work.
    #[serde(default)]
    pub hibernate_configured: bool,
    /// Programs that would be closed before hibernating (they block it).
    #[serde(default)]
    pub hibernate_blockers: Vec<String>,
    /// The kernel is locked down (full Secure Boot, Game mode): it refuses to hibernate.
    #[serde(default)]
    pub hibernate_locked: bool,
    /// Secure Boot and the Game/Hibernation mode switch; None without UEFI.
    #[serde(default)]
    pub secure_boot: Option<SecureBoot>,
    /// Things the user should know after updates (from tailwind-g14-update-check).
    #[serde(default)]
    pub notices: Vec<String>,
    /// Processor + Radeon + SoC power (RAPL), averaged since the previous status call.
    #[serde(default)]
    pub package_w: Option<f64>,
}

/// Secure Boot state. With it on in the firmware there are two modes:
/// - Game mode: the boot loader (shim) checks signatures, so the kernel locks itself down.
///   Anti-cheat that requires Secure Boot accepts this; the kernel refuses to hibernate.
/// - Hibernation mode: shim's checks are off (Secure Boot stays on in the firmware), the
///   kernel isn't locked down and hibernates; such anti-cheat refuses to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecureBoot {
    /// On in the firmware (BIOS).
    pub firmware: bool,
    /// Shim checks signatures (Game mode) or not (Hibernation mode).
    pub validation: bool,
    /// A switch waiting to be confirmed at the next restart: the `validation` it requests.
    pub pending: Option<bool>,
}

impl SecureBoot {
    pub fn mode_name(validation: bool) -> &'static str {
        if validation { "Game mode" } else { "Hibernation mode" }
    }
}

impl Status {
    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }

    /// The GPU mode actually in effect right now (as opposed to the requested one).
    pub fn effective_gpu_mode(&self) -> GpuMode {
        let off = self.hw.dgpu.as_ref().is_some_and(|g| !g.on_bus());
        if self.hw.dgpu.as_ref().is_some_and(|g| g.mux == Some(tailwind_hw::gpu::Mux::Dgpu)) {
            GpuMode::Ultimate
        } else if off {
            GpuMode::Integrated
        } else if self.gpu_locked {
            GpuMode::Eco
        } else {
            GpuMode::Auto
        }
    }

    /// Users that keep the dGPU awake: everyone except root's display server, which
    /// holds it open without preventing runtime suspend.
    pub fn app_gpu_users(&self) -> impl Iterator<Item = &GpuUser> {
        self.gpu_users.iter().filter(|u| u.uid != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_round_trip() {
        for m in GpuMode::ALL {
            assert_eq!(m.as_str().parse::<GpuMode>().unwrap(), m);
            assert_eq!(serde_json::to_string(&m).unwrap(), format!("\"{m}\""));
        }
        assert!("turbo".parse::<GpuMode>().is_err());
    }

    #[test]
    fn settings_fill_missing_fields() {
        let s: Settings = serde_json::from_str(r#"{"gpu_mode":"eco"}"#).unwrap();
        assert_eq!(s.gpu_mode, GpuMode::Eco);
        assert!(s.overdrive_on_ac && !s.eco_on_battery);
    }
}
