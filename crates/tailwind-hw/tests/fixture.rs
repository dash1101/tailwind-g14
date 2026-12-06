//! Tests against `fixtures/hybrid-d3-battery`, captured from a GA402XI on battery with the
//! dGPU in runtime D3 (`tools/capture-fixture.sh`). Write tests run on a temporary copy.

use tailwind_hw::{armoury, cpu, gpu, kbd, platform, power, HwError, Snapshot, Sysfs};
use std::{fs, os::unix::fs::symlink, path::Path};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/hybrid-d3-battery");
const GPU: &str = "/sys/bus/pci/devices/0000:01:00.0";

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let ty = e.file_type().unwrap();
        if ty.is_symlink() {
            symlink(fs::read_link(&src).unwrap(), &dst).unwrap();
        } else if ty.is_dir() {
            copy_tree(&src, &dst);
        } else {
            fs::copy(&src, &dst).unwrap();
        }
    }
}

/// A writable copy of the fixture. Keep the TempDir alive while using the Sysfs.
fn writable() -> (tempfile::TempDir, Sysfs) {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(Path::new(FIXTURE), dir.path());
    let fs = Sysfs::with_root(dir.path());
    (dir, fs)
}

fn ro() -> Sysfs {
    Sysfs::with_root(FIXTURE)
}

#[test]
fn snapshot_reads_everything_without_warnings() {
    let s = Snapshot::read(&ro());
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    assert_eq!(s.on_ac, Some(false));
    let b = s.battery.expect("battery");
    assert_eq!(b.status, "Discharging");
    assert!(b.power_w.unwrap() > 1.0 && b.hours_left().unwrap() > 0.5);
    assert_eq!(s.profile.as_deref(), Some("quiet"));
    assert_eq!(s.profile_choices, ["quiet", "balanced", "performance"]);
    let c = s.cpu.expect("cpu");
    assert_eq!(c.pstate_mode.as_deref(), Some("active"));
    assert_eq!(c.boost, Some(false), "per-policy boost wins over the global flag");
    assert!(c.epp_choices.iter().any(|e| e == "balance_power"));
    let l = s.limits.expect("limits");
    assert!(l.pl1.unwrap().min.is_some());
    assert_eq!(s.backlights.len(), 1);
    assert_eq!(s.backlights[0].name, "nvidia_wmi_ec_backlight");
    assert_eq!(s.kbd.expect("kbd").max, 3);
    assert!(s.thermal.expect("thermal").cpu_c.is_some());
}

#[test]
fn dgpu_in_runtime_d3() {
    let g = gpu::read(&ro()).unwrap();
    assert_eq!(g.pci.as_deref(), Some("0000:01:00.0"));
    assert_eq!(g.id.as_deref(), Some("10de:2860"));
    assert_eq!(g.driver.as_deref(), Some("nvidia"));
    assert!(g.asleep() && g.rtd3_enabled());
    assert_eq!(g.video_memory.as_deref(), Some("Off"));
    assert_eq!(g.mux, Some(gpu::Mux::Hybrid));
    assert_eq!(g.disabled_in_firmware, Some(false));
}

#[test]
fn snapshot_serializes() {
    let j = serde_json::to_value(Snapshot::read(&ro())).unwrap();
    assert_eq!(j["dgpu"]["mux"], "hybrid");
}

#[test]
fn missing_hardware_is_none_not_error() {
    let empty = tempfile::tempdir().unwrap();
    let fs = Sysfs::with_root(empty.path());
    let s = Snapshot::read(&fs);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    assert!(s.battery.is_none() && s.on_ac.is_none() && s.kbd.is_none());
    assert!(!s.dgpu.unwrap().on_bus());
}

#[test]
fn profile_validated_against_choices() {
    let (_d, fs) = writable();
    platform::set_profile(&fs, "balanced").unwrap();
    assert_eq!(platform::profile(&fs).unwrap().as_deref(), Some("balanced"));
    assert!(matches!(platform::set_profile(&fs, "turbo"), Err(HwError::Invalid { .. })));
}

#[test]
fn epp_is_written_to_every_cpu() {
    let (_d, fs) = writable();
    cpu::set_epp(&fs, "balance_power").unwrap();
    let w = fs.writes();
    assert_eq!(w.len(), 16);
    assert!(w.iter().all(|op| op.value == "balance_power"));
    assert!(matches!(cpu::set_epp(&fs, "default"), Err(HwError::Invalid { .. })));
    assert!(matches!(cpu::set_epp(&fs, "ludicrous"), Err(HwError::Invalid { .. })));
}

#[test]
fn epp_refused_under_performance_governor() {
    let (d, fs) = writable();
    fs::write(d.path().join("sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"), "performance\n").unwrap();
    assert!(matches!(cpu::set_epp(&fs, "power"), Err(HwError::Unsafe(_))));
    assert!(fs.writes().is_empty());
}

#[test]
fn boost_is_per_policy() {
    let (_d, fs) = writable();
    cpu::set_boost(&fs, true).unwrap();
    assert_eq!(cpu::read(&fs).unwrap().boost, Some(true));
    assert_eq!(fs.writes().len(), 16, "global already on, so only per-policy writes");
}

#[test]
fn ppt_range_checked() {
    let (_d, fs) = writable();
    let pl1 = armoury::attr(&fs, armoury::PPT_PL1).unwrap().unwrap();
    let (min, max) = (pl1.min.unwrap(), pl1.max.unwrap());
    armoury::set(&fs, armoury::PPT_PL1, &min.to_string()).unwrap();
    assert!(matches!(armoury::set(&fs, armoury::PPT_PL1, &(max + 1).to_string()), Err(HwError::Invalid { .. })));
    assert!(matches!(armoury::set(&fs, armoury::PANEL_OVERDRIVE, "2"), Err(HwError::Invalid { .. })));
}

#[test]
fn gpu_switches_only_through_gpu_module() {
    let (_d, fs) = writable();
    assert!(matches!(armoury::set(&fs, armoury::DGPU_DISABLE, "1"), Err(HwError::Unsafe(_))));
    assert!(matches!(armoury::set(&fs, armoury::GPU_MUX_MODE, "0"), Err(HwError::Unsafe(_))));
    assert!(fs.writes().is_empty());
}

#[test]
fn dgpu_disable_refused_while_on_bus() {
    let (_d, fs) = writable();
    assert!(matches!(gpu::set_dgpu_disabled(&fs, true), Err(HwError::Unsafe(_))));
    assert!(fs.writes().is_empty());
}

#[test]
fn dgpu_disable_refused_when_mux_routes_panel_through_dgpu() {
    let (d, fs) = writable();
    fs::remove_dir_all(fs.path(GPU)).unwrap();
    fs::write(d.path().join("sys/class/firmware-attributes/asus-armoury/attributes/gpu_mux_mode/current_value"), "0\n")
        .unwrap();
    assert!(matches!(gpu::set_dgpu_disabled(&fs, true), Err(HwError::Unsafe(_))));
    assert!(fs.writes().is_empty());
}

#[test]
fn dgpu_disable_allowed_once_removed_from_bus() {
    let (_d, fs) = writable();
    fs::remove_dir_all(fs.path(GPU)).unwrap();
    gpu::set_dgpu_disabled(&fs, true).unwrap();
    assert_eq!(gpu::read(&fs).unwrap().disabled_in_firmware, Some(true));
}

#[test]
fn kbd_and_charge_limit_bounds() {
    let (_d, fs) = writable();
    kbd::set_level(&fs, 2).unwrap();
    assert_eq!(kbd::read(&fs).unwrap().unwrap().level, 2);
    assert!(matches!(kbd::set_level(&fs, 4), Err(HwError::Invalid { .. })));
    assert!(matches!(power::set_charge_limit(&fs, 10), Err(HwError::Invalid { .. })));
    power::set_charge_limit(&fs, 100).unwrap();
}

#[test]
fn dry_run_records_but_does_not_write() {
    let (_d, fs) = writable();
    let fs = fs.dry_run(true);
    platform::set_profile(&fs, "performance").unwrap();
    assert_eq!(fs.writes().len(), 1);
    assert_eq!(platform::profile(&fs).unwrap().as_deref(), Some("quiet"));
}
