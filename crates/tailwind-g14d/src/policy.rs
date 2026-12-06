//! Desired state from settings + power source, applied as differences only.

use crate::{gpulock, smu};
use tailwind_hw::{
    armoury,
    fans::{self, Fan},
    gpu, platform, power, HwError, Sysfs,
};
use tailwind_ipc::{CustomProfile, GpuMode, Settings};

/// Bring the machine in line with `s`. Returns what changed (for the log).
pub fn reconcile(fs: &Sysfs, s: &Settings) -> Result<Vec<String>, String> {
    let mut changed = Vec::new();
    let mut errors = Vec::new();
    let on_ac = power::on_ac(fs).map_err(|e| e.to_string())?.unwrap_or(true);

    // Panel overdrive
    match armoury::attr(fs, armoury::PANEL_OVERDRIVE) {
        Ok(Some(a)) => {
            let want = if on_ac { s.overdrive_on_ac } else { s.overdrive_on_battery };
            if (a.current == "1") != want {
                match armoury::set(fs, armoury::PANEL_OVERDRIVE, if want { "1" } else { "0" }) {
                    Ok(()) => changed.push(format!("panel overdrive {}", if want { "on" } else { "off" })),
                    Err(e) => errors.push(e.to_string()),
                }
            }
        }
        Ok(None) => {}
        Err(e) => errors.push(e.to_string()),
    }

    // dGPU
    let g = gpu::read(fs).map_err(|e| e.to_string())?;
    let fw_off = g.disabled_in_firmware == Some(true);
    let mux_dgpu = g.mux == Some(gpu::Mux::Dgpu);
    let pending = match s.gpu_mode {
        GpuMode::Integrated if g.mux == Some(gpu::Mux::Dgpu) => {
            errors.push(HwError::Unsafe("MUX routes the panel through the dGPU; Integrated is not possible".into()).to_string());
            None
        }
        GpuMode::Integrated if !fw_off => Some(GpuMode::Integrated),
        GpuMode::Auto | GpuMode::Eco if fw_off || mux_dgpu => Some(GpuMode::Auto),
        GpuMode::Ultimate if g.mux.is_none() => {
            errors.push("this firmware has no GPU MUX switch".into());
            None
        }
        GpuMode::Ultimate if !mux_dgpu => Some(GpuMode::Ultimate),
        _ => None,
    };
    if gpulock::pending(fs) != pending {
        match gpulock::set_pending(fs, pending) {
            Ok(()) => changed.push(match pending {
                Some(m) => format!("queued GPU change for next reboot: {m}"),
                None => "cleared pending GPU change".into(),
            }),
            Err(e) => errors.push(format!("pending GPU change: {e}")),
        }
    }
    if let Some(pci) = &g.pci {
        // Never lock while the NVIDIA GPU drives the screen (or is about to).
        let want_lock = !mux_dgpu
            && match s.gpu_mode {
                GpuMode::Eco | GpuMode::Integrated => true,
                GpuMode::Auto => s.eco_on_battery && !on_ac,
                GpuMode::Ultimate => false,
            };
        let gid = gpulock::group_id(fs, &s.gpu_group);
        let was = gpulock::is_locked(fs) || fs.exists(gpulock::RULE);
        let r = match (want_lock, was, gid) {
            (true, _, _) => gpulock::lock(fs, pci).map(|()| !was),
            (false, _, None) => Err(std::io::Error::other(format!("group {:?} not found", s.gpu_group))),
            (false, true, Some(gid)) => gpulock::unlock(fs, pci, gid).map(|()| true),
            (false, false, Some(gid)) => gpulock::ensure_open(fs, gid).map(|fixed| {
                if fixed {
                    changed.push(format!("granted {} access to the dGPU", s.gpu_group));
                }
                false
            }),
        };
        match r {
            Ok(true) => changed.push(format!("dGPU {}", if want_lock { "locked" } else { "unlocked" })),
            Ok(false) => {}
            Err(e) => errors.push(format!("dGPU lock: {e}")),
        }
    }

    if s.custom_active {
        if let Err(e) = apply_custom(fs, &s.custom, on_ac, &mut changed) {
            errors.push(format!("custom profile: {e}"));
        }
    }

    if errors.is_empty() {
        Ok(changed)
    } else {
        Err(errors.join("; "))
    }
}

/// Fan curves first (the firmware only accepts power limits while a custom curve is
/// active), then the limits, clamped to what the firmware allows right now.
///
/// Does nothing while the platform profile isn't `c.base`: switching profiles is done
/// only on request (SetProfile), so a Fn+F5 press is never fought by a reconcile; the
/// daemon ends Custom when it sees the profile change.
pub fn apply_custom(fs: &Sysfs, c: &CustomProfile, on_ac: bool, changed: &mut Vec<String>) -> Result<(), String> {
    let e = |e: HwError| e.to_string();
    if platform::profile(fs).map_err(e)?.as_deref() != Some(c.base.as_str()) {
        return Ok(());
    }
    let curves = fans::read(fs).map_err(e)?;
    // A curve that isn't custom any more means the firmware reset (profile switch,
    // resume). It resets the power limits then too, but asus-armoury keeps reporting
    // the last written values, so they are rewritten rather than compared.
    let reset = curves.iter().any(|c| !c.custom);
    if curves.is_empty() {
        return Err("this firmware has no custom fan curves, which the power limits need".into());
    }
    for cur in &curves {
        let want = match cur.fan {
            Fan::Cpu => c.fan_cpu,
            Fan::Gpu => c.fan_gpu,
        };
        let label = match cur.fan {
            Fan::Cpu => "CPU",
            Fan::Gpu => "GPU",
        };
        match want {
            Some(w) if !(cur.custom && cur.points == w) => {
                fans::apply(fs, cur.fan, &w).map_err(e)?;
                changed.push(format!("{label} fan curve applied"));
            }
            // Keep the built-in curve, but as a custom one so the limits can be set.
            None if !cur.custom => {
                fans::activate(fs, cur.fan).map_err(e)?;
                changed.push(format!("{label} fan: built-in curve held"));
            }
            _ => {}
        }
    }
    let mut low = smu::Limits::default();
    let limits = [
        (armoury::PPT_PL1, c.pl1, "PL1", "W"),
        (armoury::PPT_PL2, c.pl2, "PL2", "W"),
        (armoury::PPT_PL3, c.pl3, "PL3", "W"),
        (armoury::NV_TEMP_TARGET, c.nv_temp_target, "GPU temp target", "°C"),
    ];
    for (name, want, label, unit) in limits {
        let Some(a) = armoury::attr(fs, name).map_err(e)? else { continue };
        // Unset: the firmware default for this profile and power source.
        let Some(w) = want.map(i64::from).or_else(|| a.default.as_deref().and_then(|d| d.parse().ok())) else {
            continue;
        };
        let v = w.clamp(a.min.unwrap_or(w), a.max.unwrap_or(w));
        // Below what the firmware takes: the SMU gets it, and the firmware limit is left
        // alone (a firmware write makes it push its own values to the CPU again ~10-25 s
        // later, measured, which would undo the SMU limit).
        if want.is_some() && w < a.min.unwrap_or(w) {
            let slot = match name {
                armoury::PPT_PL1 => Some(&mut low.stapm_w),
                armoury::PPT_PL2 => Some(&mut low.slow_w),
                armoury::PPT_PL3 => Some(&mut low.fast_w),
                _ => None,
            };
            if let Some(slot) = slot {
                *slot = Some(w as u32);
                changed.push(format!("{label} {w}{unit} via the SMU"));
                continue;
            }
        }
        let differs = a.current_i64() != Some(v);
        if differs || reset {
            armoury::set(fs, name, &v.to_string()).map_err(e)?;
        }
        if differs {
            let note = if v != w {
                format!(" (asked {w}{unit}; max {} on {})", v, if on_ac { "AC" } else { "battery" })
            } else {
                String::new()
            };
            changed.push(format!("{label} {v}{unit}{note}"));
        }
    }
    if reset {
        changed.push("power limits re-applied".into());
    }
    // Last, so the firmware writes above can't override it.
    smu::apply(fs, &low)?;
    Ok(())
}

/// The SMU limits Custom needs right now (empty: the firmware handles everything).
pub fn low_limits(fs: &Sysfs, c: &CustomProfile) -> smu::Limits {
    let below = |name: &str, want: Option<u32>| -> Option<u32> {
        let w = want?;
        let min = armoury::attr(fs, name).ok().flatten()?.min?;
        (i64::from(w) < min).then_some(w)
    };
    smu::Limits {
        stapm_w: below(armoury::PPT_PL1, c.pl1),
        slow_w: below(armoury::PPT_PL2, c.pl2),
        fast_w: below(armoury::PPT_PL3, c.pl3),
    }
}

/// Leave Custom: firmware-default limits (written while the custom curves are still
/// active, as the firmware requires) and the built-in fan curves.
pub fn release_custom(fs: &Sysfs) -> Result<Vec<String>, String> {
    let e = |e: HwError| e.to_string();
    let mut changed = Vec::new();
    for name in [armoury::PPT_PL1, armoury::PPT_PL2, armoury::PPT_PL3, armoury::NV_TEMP_TARGET] {
        let Some(a) = armoury::attr(fs, name).map_err(e)? else { continue };
        // Unconditionally: the write also replaces any SMU limit set below it.
        if let Some(d) = a.default.clone() {
            if armoury::set(fs, name, &d).is_ok() && a.current != d {
                changed.push(format!("{name} back to {d}"));
            }
        }
    }
    for cur in fans::read(fs).map_err(e)? {
        if cur.custom {
            fans::use_builtin(fs, cur.fan).map_err(e)?;
            changed.push(format!("{:?} fan back to built-in curve", cur.fan));
        }
    }
    Ok(changed)
}
