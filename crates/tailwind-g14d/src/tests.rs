//! Policy and GPU-lock tests on a writable copy of the tailwind-hw fixture, with fake
//! device nodes and /proc entries added.

use crate::{gpulock, policy};
use tailwind_hw::Sysfs;
use tailwind_ipc::{GpuMode, Settings};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tailwind-hw/tests/fixtures/hybrid-d3-battery");
const PCI: &str = "0000:01:00.0";
const ARMOURY: &str = "sys/class/firmware-attributes/asus-armoury/attributes";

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

fn node(root: &Path, p: &str, mode: u32) {
    let p = root.join(p.trim_start_matches('/'));
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, "").unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(mode)).unwrap();
    // Real device nodes belong to group video/render, never root. When the tests run as
    // root (CI containers) the fake ones would otherwise be group root, which the lock
    // check rightly treats as "only root can open it".
    let _ = std::os::unix::fs::chown(&p, None, Some(44));
}

fn mode(fs: &Sysfs, p: &str) -> u32 {
    fs::metadata(fs.path(p)).unwrap().permissions().mode() & 0o777
}

fn machine() -> (tempfile::TempDir, Sysfs) {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    copy_tree(Path::new(FIXTURE), r);
    for n in ["nvidia0", "nvidiactl", "nvidia-modeset", "nvidia-uvm"] {
        node(r, &format!("/dev/{n}"), 0o660);
    }
    fs::create_dir_all(r.join("etc")).unwrap();
    fs::write(r.join("etc/group"), "root:x:0:\nvideo:x:44:alice,bob\nrender:x:992:bob\n").unwrap();
    fs::create_dir_all(r.join("proc/driver/nvidia")).unwrap();
    fs::write(r.join("proc/driver/nvidia/params"), "ModifyDeviceFiles: 1\nDeviceFileUID: 0\nDeviceFileGID: 0\nDeviceFileMode: 432\n").unwrap();
    fs::create_dir_all(r.join("dev/nvidia-caps")).unwrap();
    node(r, "/dev/dri/card1", 0o660);
    node(r, "/dev/dri/renderD129", 0o660);
    node(r, "/dev/dri/card0", 0o660); // the iGPU: must never be touched
    for n in ["card1", "renderD129"] {
        fs::create_dir_all(r.join(format!("sys/bus/pci/devices/{PCI}/drm/{n}"))).unwrap();
    }
    let fs = Sysfs::with_root(r);
    (d, fs)
}

fn set(root: &Path, rel: &str, v: &str) {
    fs::write(root.join(rel), format!("{v}\n")).unwrap();
}

fn settings(m: GpuMode) -> Settings {
    Settings { gpu_mode: m, ..Settings::default() }
}

#[test]
fn eco_locks_dgpu_nodes_and_auto_restores_them() {
    let (_d, fs) = machine();
    let changed = policy::reconcile(&fs, &settings(GpuMode::Eco)).unwrap();
    assert!(changed.iter().any(|c| c == "dGPU locked"), "{changed:?}");
    assert!(gpulock::is_locked(&fs));
    for n in ["/dev/nvidia0", "/dev/nvidiactl", "/dev/nvidia-uvm", "/dev/dri/card1", "/dev/dri/renderD129"] {
        assert_eq!(mode(&fs, n), 0o600, "{n}");
    }
    assert_eq!(mode(&fs, "/dev/dri/card0"), 0o660, "iGPU untouched");
    assert!(fs::read_to_string(fs.path(gpulock::RULE)).unwrap().contains(&format!("KERNELS==\"{PCI}\"")));

    // idempotent
    assert!(policy::reconcile(&fs, &settings(GpuMode::Eco)).unwrap().iter().all(|c| c != "dGPU locked"));

    assert!(!gpulock::has_group_acl(&fs, "/dev/nvidiactl", 44), "Eco removes the group ACL");

    let changed = policy::reconcile(&fs, &settings(GpuMode::Auto)).unwrap();
    assert!(changed.iter().any(|c| c == "dGPU unlocked"), "{changed:?}");
    assert!(!gpulock::is_locked(&fs) && !fs.exists(gpulock::RULE));
    assert_eq!(mode(&fs, "/dev/nvidiactl"), 0o660, "back to the module's mode");
    assert!(gpulock::has_group_acl(&fs, "/dev/nvidiactl", 44), "video may use it again");
    assert_eq!(mode(&fs, "/dev/dri/renderD129"), 0o660);
}

#[test]
fn auto_grants_gpu_group_access_once() {
    let (_d, fs) = machine();
    let first = policy::reconcile(&fs, &Settings::default()).unwrap();
    assert!(first.iter().any(|c| c == "granted video access to the dGPU"), "{first:?}");
    assert!(gpulock::has_group_acl(&fs, "/dev/nvidia0", 44));
    assert_eq!(mode(&fs, "/dev/nvidia0"), 0o660, "ACL does not widen other bits");
    let second = policy::reconcile(&fs, &Settings::default()).unwrap();
    assert!(second.is_empty(), "idempotent: {second:?}");
}

#[test]
fn eco_after_auto_removes_the_granted_acl() {
    let (d, fs) = machine();
    policy::reconcile(&fs, &settings(GpuMode::Auto)).unwrap();
    assert!(gpulock::has_group_acl(&fs, "/dev/nvidiactl", 44));
    policy::reconcile(&fs, &settings(GpuMode::Eco)).unwrap();
    assert!(!gpulock::has_group_acl(&fs, "/dev/nvidiactl", 44));
    // What nvidia-modprobe does when an app asks: restore the module's mode.
    let p = d.path().join("dev/nvidiactl");
    fs::set_permissions(&p, fs::Permissions::from_mode(0o660)).unwrap();
    assert!(!gpulock::has_group_acl(&fs, "/dev/nvidiactl", 44), "still no way in for video");
}

#[test]
fn lock_needs_reboot_while_module_is_world_accessible() {
    let (d, fs) = machine();
    assert!(gpulock::lock_effective(&fs));
    fs::write(d.path().join("proc/driver/nvidia/params"), "DeviceFileMode: 438\n").unwrap();
    assert!(!gpulock::lock_effective(&fs));
}

#[test]
fn unknown_gpu_group_is_an_error_not_a_lockout() {
    let (_d, fs) = machine();
    let s = Settings { gpu_group: "nosuchgroup".into(), ..Settings::default() };
    assert!(policy::reconcile(&fs, &s).is_err());
    assert!(!gpulock::is_locked(&fs));
}

#[test]
fn eco_on_battery_follows_power_source() {
    let (d, fs) = machine();
    let s = Settings { eco_on_battery: true, ..Settings::default() };
    policy::reconcile(&fs, &s).unwrap();
    assert!(gpulock::is_locked(&fs), "fixture is on battery");
    set(d.path(), "sys/class/power_supply/ADP0/online", "1");
    policy::reconcile(&fs, &s).unwrap();
    assert!(!gpulock::is_locked(&fs), "unlocked on AC");
}

#[test]
fn integrated_queues_firmware_change_and_locks_meanwhile() {
    let (_d, fs) = machine();
    policy::reconcile(&fs, &settings(GpuMode::Integrated)).unwrap();
    assert_eq!(gpulock::pending(&fs), Some(GpuMode::Integrated));
    assert_eq!(fs.read(gpulock::PENDING).unwrap(), "integrated", "format the shutdown script reads");
    assert!(gpulock::is_locked(&fs));
    policy::reconcile(&fs, &settings(GpuMode::Auto)).unwrap();
    assert_eq!(gpulock::pending(&fs), None);
}

#[test]
fn leaving_integrated_queues_hybrid() {
    let (d, fs) = machine();
    fs::remove_dir_all(fs.path(format!("/sys/bus/pci/devices/{PCI}"))).unwrap();
    set(d.path(), &format!("{ARMOURY}/dgpu_disable/current_value"), "1");
    policy::reconcile(&fs, &settings(GpuMode::Integrated)).unwrap();
    assert_eq!(gpulock::pending(&fs), None, "already off");
    policy::reconcile(&fs, &settings(GpuMode::Eco)).unwrap();
    assert_eq!(fs.read(gpulock::PENDING).unwrap(), "hybrid");
}

#[test]
fn integrated_refused_when_mux_uses_dgpu() {
    let (d, fs) = machine();
    set(d.path(), &format!("{ARMOURY}/gpu_mux_mode/current_value"), "0");
    assert!(policy::reconcile(&fs, &settings(GpuMode::Integrated)).is_err());
    assert_eq!(gpulock::pending(&fs), None);
}

#[test]
fn overdrive_follows_power_source() {
    let (d, fs) = machine();
    let od = format!("{ARMOURY}/panel_overdrive/current_value");
    set(d.path(), &od, "1");
    policy::reconcile(&fs, &Settings::default()).unwrap();
    assert_eq!(fs::read_to_string(d.path().join(&od)).unwrap().trim(), "0", "off on battery by default");
    set(d.path(), "sys/class/power_supply/ADP0/online", "1");
    policy::reconcile(&fs, &Settings::default()).unwrap();
    assert_eq!(fs::read_to_string(d.path().join(&od)).unwrap().trim(), "1");
}

#[test]
fn lists_processes_holding_the_dgpu() {
    let (d, fs) = machine();
    let p = d.path().join("proc/4242");
    fs::create_dir_all(p.join("fd")).unwrap();
    fs::write(p.join("comm"), "steam\n").unwrap();
    symlink("/dev/nvidiactl", p.join("fd/7")).unwrap();
    let q = d.path().join("proc/4343");
    fs::create_dir_all(q.join("fd")).unwrap();
    symlink("/dev/dri/card0", q.join("fd/3")).unwrap(); // iGPU only
    let users = gpulock::users(&fs, Some(PCI));
    assert_eq!(users.len(), 1);
    assert_eq!((users[0].pid, users[0].name.as_str()), (4242, "steam"));
}

#[test]
fn dry_run_changes_nothing() {
    let (_d, fs) = machine();
    let fs = fs.dry_run(true);
    policy::reconcile(&fs, &settings(GpuMode::Integrated)).unwrap();
    assert_eq!(mode(&fs, "/dev/nvidiactl"), 0o660);
    assert!(!gpulock::has_group_acl(&fs, "/dev/nvidiactl", 44));
    assert!(!fs.exists(gpulock::PENDING) && !fs.exists(gpulock::RULE));
}

// ---- custom profile -------------------------------------------------------------

const FANS: &str = "sys/class/hwmon/hwmon9";
const FACTORY: [(u8, u8); 8] = [(50, 2), (55, 33), (60, 76), (64, 81), (74, 112), (78, 130), (82, 150), (97, 255)];

/// The fixture's fan-curve hwmon with the built-in curves loaded (enable = 2).
fn with_fans(root: &Path) {
    for n in [1, 2] {
        set(root, &format!("{FANS}/pwm{n}_enable"), "2");
        for (i, (t, p)) in FACTORY.iter().enumerate() {
            set(root, &format!("{FANS}/pwm{n}_auto_point{}_temp", i + 1), &t.to_string());
            set(root, &format!("{FANS}/pwm{n}_auto_point{}_pwm", i + 1), &p.to_string());
        }
    }
}

fn read(root: &Path, p: &str) -> String {
    fs::read_to_string(root.join(p)).unwrap().trim().to_string()
}

fn custom(base: &str) -> tailwind_ipc::CustomProfile {
    tailwind_ipc::CustomProfile { base: base.into(), ..Default::default() }
}

#[test]
fn custom_holds_builtin_curve_and_clamps_limits() {
    let (d, fs) = machine();
    with_fans(d.path());
    set(d.path(), &format!("{ARMOURY}/ppt_pl2_sppt/current_value"), "30");
    let c = tailwind_ipc::CustomProfile { pl1: Some(30), pl2: Some(50), ..custom("quiet") }; // fixture is quiet, on battery
    let mut changed = Vec::new();
    policy::apply_custom(&fs, &c, false, &mut changed).unwrap();
    assert_eq!(read(d.path(), &format!("{FANS}/pwm1_enable")), "1", "curve made custom so limits can be written");
    assert_eq!(read(d.path(), &format!("{FANS}/pwm2_enable")), "1");
    assert_eq!(read(d.path(), &format!("{FANS}/pwm1_auto_point8_pwm")), "255", "points untouched");
    assert_eq!(read(d.path(), &format!("{ARMOURY}/ppt_pl1_spl/current_value")), "30");
    assert_eq!(read(d.path(), &format!("{ARMOURY}/ppt_pl2_sppt/current_value")), "35", "clamped to the battery max");
    assert!(changed.iter().any(|c| c.contains("asked 50W")), "{changed:?}");
    // idempotent
    let mut again = Vec::new();
    policy::apply_custom(&fs, &c, false, &mut again).unwrap();
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn custom_writes_user_fan_curve() {
    let (d, fs) = machine();
    with_fans(d.path());
    let mut curve = FACTORY.map(|(t, p)| tailwind_hw::fans::Point(t, p));
    curve[1].1 = 10; // quieter at 55 °C
    let c = tailwind_ipc::CustomProfile { fan_cpu: Some(curve), ..custom("quiet") };
    policy::apply_custom(&fs, &c, false, &mut Vec::new()).unwrap();
    assert_eq!(read(d.path(), &format!("{FANS}/pwm1_auto_point2_pwm")), "10");
    assert_eq!(read(d.path(), &format!("{FANS}/pwm1_enable")), "1");
}

#[test]
fn custom_waits_for_its_base_profile() {
    let (d, fs) = machine();
    with_fans(d.path());
    let c = tailwind_ipc::CustomProfile { pl1: Some(20), ..custom("performance") }; // machine is in quiet
    let mut changed = Vec::new();
    policy::apply_custom(&fs, &c, false, &mut changed).unwrap();
    assert!(changed.is_empty());
    assert_eq!(read(d.path(), &format!("{FANS}/pwm1_enable")), "2");
    assert_eq!(read(d.path(), &format!("{ARMOURY}/ppt_pl1_spl/current_value")), "35");
}

#[test]
fn release_restores_firmware_control() {
    let (d, fs) = machine();
    with_fans(d.path());
    let c = tailwind_ipc::CustomProfile { pl1: Some(20), ..custom("quiet") };
    policy::apply_custom(&fs, &c, false, &mut Vec::new()).unwrap();
    policy::release_custom(&fs).unwrap();
    assert_eq!(read(d.path(), &format!("{ARMOURY}/ppt_pl1_spl/current_value")), "35");
    assert_eq!(read(d.path(), &format!("{FANS}/pwm1_enable")), "2");
    assert_eq!(read(d.path(), &format!("{FANS}/pwm2_enable")), "2");
}

#[test]
fn custom_profile_validation() {
    assert!(custom("quiet").validate().is_ok());
    assert!(custom("turbo").validate().is_err());
    assert!(tailwind_ipc::CustomProfile { pl1: Some(40), pl2: Some(30), ..custom("quiet") }.validate().is_err());
    let mut bad = FACTORY.map(|(t, p)| tailwind_hw::fans::Point(t, p));
    bad[7].1 = 60;
    assert!(tailwind_ipc::CustomProfile { fan_gpu: Some(bad), ..custom("quiet") }.validate().is_err());
}

#[test]
fn custom_rewrites_limits_after_firmware_reset() {
    let (d, fs) = machine();
    with_fans(d.path());
    let c = tailwind_ipc::CustomProfile { pl1: Some(30), ..custom("quiet") };
    policy::apply_custom(&fs, &c, false, &mut Vec::new()).unwrap();
    // Profile switch: the firmware drops the custom curves; sysfs still says 30 W.
    set(d.path(), &format!("{FANS}/pwm1_enable"), "2");
    set(d.path(), &format!("{FANS}/pwm2_enable"), "2");
    let before = fs.writes().len();
    let mut changed = Vec::new();
    policy::apply_custom(&fs, &c, false, &mut changed).unwrap();
    let pl1 = fs.writes()[before..].iter().filter(|w| w.path.ends_with("ppt_pl1_spl/current_value")).count();
    assert_eq!(pl1, 1, "PL1 written again even though sysfs already showed 30");
    assert!(changed.contains(&"power limits re-applied".to_string()), "{changed:?}");
}

// ---- Ultimate (MUX) -------------------------------------------------------------

#[test]
fn ultimate_queues_mux_switch_and_unlocks() {
    let (d, fs) = machine();
    policy::reconcile(&fs, &settings(GpuMode::Eco)).unwrap();
    assert!(gpulock::is_locked(&fs));
    policy::reconcile(&fs, &settings(GpuMode::Ultimate)).unwrap();
    assert_eq!(read(d.path(), "var/lib/tailwind-g14/gpu-mode-pending"), "ultimate");
    assert_eq!(gpulock::pending(&fs), Some(GpuMode::Ultimate));
    assert!(!gpulock::is_locked(&fs), "apps need the NVIDIA GPU in Ultimate");
}

#[test]
fn while_mux_drives_panel_nothing_locks_and_leaving_queues_hybrid() {
    let (d, fs) = machine();
    set(d.path(), &format!("{ARMOURY}/gpu_mux_mode/current_value"), "0");
    // Already in Ultimate: nothing pending.
    policy::reconcile(&fs, &settings(GpuMode::Ultimate)).unwrap();
    assert_eq!(gpulock::pending(&fs), None);
    // Eco requested while the NVIDIA GPU drives the screen: back to hybrid at reboot,
    // but no lock now (it would cut the desktop off its GPU).
    policy::reconcile(&fs, &settings(GpuMode::Eco)).unwrap();
    assert_eq!(read(d.path(), "var/lib/tailwind-g14/gpu-mode-pending"), "hybrid");
    assert!(!gpulock::is_locked(&fs) && !fs.exists(gpulock::RULE));
}

#[test]
fn ultimate_parses() {
    assert_eq!("ultimate".parse::<GpuMode>(), Ok(GpuMode::Ultimate));
    assert_eq!("dGPU".parse::<GpuMode>(), Ok(GpuMode::Ultimate));
}

// ---- limits below the firmware minimum (RyzenAdj) --------------------------------

/// A stand-in ryzenadj that records its arguments and answers like the real one.
fn fake_ryzenadj(root: &Path) -> std::path::PathBuf {
    let bin = root.join(crate::smu::RYZENADJ.trim_start_matches('/'));
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    let log = root.join("ryzenadj.log");
    fs::write(
        &bin,
        format!(
            "#!/bin/sh\necho \"$@\" >> {}\nfor a in \"$@\"; do echo \"Successfully set ${{a%%=*}}\"; done\n",
            log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    log
}

#[test]
fn limits_below_firmware_minimum_go_to_the_smu() {
    let (d, fs) = machine();
    with_fans(d.path());
    fake_ryzenadj(d.path());
    let c = tailwind_ipc::CustomProfile { pl1: Some(7), pl2: Some(10), ..custom("quiet") };
    let mut changed = Vec::new();
    policy::apply_custom(&fs, &c, false, &mut changed).unwrap();
    // the SMU gets the real values; the firmware limits are left untouched
    assert_eq!(read(d.path(), &format!("{ARMOURY}/ppt_pl1_spl/current_value")), "35");
    assert_eq!(read(d.path(), &format!("{ARMOURY}/ppt_pl2_sppt/current_value")), "35");
    assert_eq!(read(d.path(), "ryzenadj.log"), "--stapm-limit=7000 --slow-limit=10000");
    assert!(changed.iter().any(|c| c.contains("7W via the SMU")), "{changed:?}");
    assert_eq!(policy::low_limits(&fs, &c), crate::smu::Limits { stapm_w: Some(7), slow_w: Some(10), fast_w: None });
}

#[test]
fn smu_not_used_when_firmware_can_do_it() {
    let (d, fs) = machine();
    with_fans(d.path());
    let log = fake_ryzenadj(d.path());
    let c = tailwind_ipc::CustomProfile { pl1: Some(20), ..custom("quiet") };
    policy::apply_custom(&fs, &c, false, &mut Vec::new()).unwrap();
    assert!(!log.exists(), "ryzenadj must not run");
    assert!(policy::low_limits(&fs, &c).is_empty());
}

#[test]
fn low_limits_without_ryzenadj_is_an_error() {
    let (d, fs) = machine();
    with_fans(d.path());
    let c = tailwind_ipc::CustomProfile { pl1: Some(7), ..custom("quiet") };
    let e = policy::apply_custom(&fs, &c, false, &mut Vec::new()).unwrap_err();
    assert!(e.contains("RyzenAdj"), "{e}");
}

#[test]
fn safety_floor() {
    assert!(tailwind_ipc::CustomProfile { pl1: Some(4), ..custom("quiet") }.validate().is_err());
    assert!(tailwind_ipc::CustomProfile { pl1: Some(5), ..custom("quiet") }.validate().is_ok());
}

