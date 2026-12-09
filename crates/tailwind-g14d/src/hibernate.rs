//! Sleep, then hibernate (like Windows' "hibernate after"), done by tailwind-g14d rather than
//! systemd's suspend-then-hibernate: systemd refuses that whole mode while hibernation
//! is unavailable, and an app holding memfd_secret memory (Bitwarden's vault key) makes
//! the kernel report exactly that. tailwind-g14d instead:
//!   - going to sleep on battery: sets an RTC wake alarm (delay inhibitor held, so it is
//!     set before the system suspends);
//!   - woken by that alarm: closes the programs that block hibernation (they hold
//!     secretmem, so their secrets never reach the disk image), then hibernates; on AC it
//!     goes back to sleep instead;
//!   - battery nearly empty while awake: the same close-then-hibernate.
//!
//! Hibernation fails with ENOMEM when the kernel can't free half of RAM for the image.
//! zram swap makes that likely: what it holds stays in RAM, and as the higher-priority
//! swap it soaks up what the kernel pushes out while preparing the image. So zram is
//! switched off (its pages move to the disk swapfile) for the hibernation and back on
//! afterwards. A failed hibernation can also leave the NVIDIA driver refusing every
//! later sleep; the daemon checks the result and falls back (see `service.rs`).

use tailwind_hw::Sysfs;
use std::{thread::sleep, time::Duration};

const WAKEALARM: &str = "/sys/class/rtc/rtc0/wakealarm";
const POWER_DISK: &str = "/sys/power/disk";
const LOCKDOWN: &str = "/sys/kernel/security/lockdown";
/// Hibernate (while awake, on battery) at or below this charge.
pub const CRITICAL_PCT: u8 = 6; // before Plasma's 5 % critical action
/// Warning shown before a low-battery hibernate.
pub const WARNING_SECS: u32 = 60;

/// The kernel is locked down (Secure Boot with shim checking signatures: Game mode), so
/// it refuses to hibernate. Checked before touching /sys/power/disk, whose every read
/// then logs "Lockdown: hibernation is restricted".
pub fn locked_down(fs: &Sysfs) -> bool {
    fs.read_opt(LOCKDOWN).ok().flatten().is_some_and(|s| s.contains('[') && !s.contains("[none]"))
}

/// Kernel hibernation possible right now? (`[disabled]` while secretmem is in use.)
pub fn available(fs: &Sysfs) -> bool {
    !locked_down(fs) && fs.read_opt(POWER_DISK).ok().flatten().is_some_and(|s| !s.contains("[disabled]"))
}

/// The kernel knows where to resume from (resume= on the command line or set later).
pub fn configured(fs: &Sysfs) -> bool {
    fs.read_opt("/sys/power/resume").ok().flatten().is_some_and(|r| r != "0:0")
}

/// Seconds since the epoch, as the RTC alarm uses.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Arm the RTC to wake the machine at `at` (epoch seconds).
pub fn set_alarm(fs: &Sysfs, at: i64) -> Result<(), String> {
    clear_alarm(fs)?;
    fs.write(WAKEALARM, &at.to_string()).map_err(|e| e.to_string())
}

pub fn clear_alarm(fs: &Sysfs) -> Result<(), String> {
    fs.write(WAKEALARM, "0").map_err(|e| e.to_string())
}

/// Processes holding memfd_secret memory: (pid, name).
pub fn blockers(fs: &Sysfs) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    if locked_down(fs) {
        return out; // nothing to close: hibernation is off for another reason
    }
    // memfd_secret holders always show as "[disabled]" here; while hibernation is
    // available there's nothing to find, and the scan (every open file of every process)
    // costs ~50 ms.
    if let Ok(Some(disk)) = fs.read_opt("/sys/power/disk") {
        if !disk.contains("[disabled]") {
            return out;
        }
    }
    let Ok(pids) = fs.list("/proc") else { return out };
    for pid in pids.iter().filter_map(|p| p.parse::<u32>().ok()) {
        let Ok(fds) = std::fs::read_dir(fs.path(format!("/proc/{pid}/fd"))) else { continue };
        let holds = fds.flatten().any(|fd| {
            std::fs::read_link(fd.path()).is_ok_and(|t| t.to_string_lossy().contains("secretmem"))
        });
        if holds {
            let name = fs.read_opt(format!("/proc/{pid}/comm")).ok().flatten().unwrap_or_default();
            out.push((pid, name));
        }
    }
    out
}

/// Programs that mean "don't shut down now" (comm names, 15 characters at most):
/// package installs, virtual machines, disk copies.
const BUSY: &[&str] = &[
    "dpkg", "apt", "apt-get", "aptitude", "unattended-upgr", "fwupdmgr", "fwupdtool",
    "qemu-system-x86", "VirtualBoxVM", "vmware-vmx", "rsync", "dd", "mkfs", "fsck", "cryptsetup",
];

/// Running programs from [`BUSY`], by name.
pub fn busy_programs(fs: &Sysfs) -> Vec<String> {
    let Ok(pids) = fs.list("/proc") else { return Vec::new() };
    let mut out: Vec<String> = pids
        .iter()
        .filter(|p| p.parse::<u32>().is_ok())
        .filter_map(|p| fs.read_opt(format!("/proc/{p}/comm")).ok().flatten())
        .map(|c| c.trim().to_string())
        .filter(|c| BUSY.contains(&c.as_str()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Ask the blockers to quit (SIGTERM, then SIGKILL after `grace`), until hibernation is
/// available again. Returns the names closed.
pub fn close_blockers(fs: &Sysfs, grace: Duration) -> Vec<String> {
    let found = blockers(fs);
    let names: Vec<String> = found.iter().map(|(_, n)| n.clone()).collect();
    if found.is_empty() || fs.is_dry_run() {
        return names;
    }
    for (pid, _) in &found {
        // SAFETY: plain kill(2) on a pid we just read from /proc.
        unsafe { libc::kill(*pid as i32, libc::SIGTERM) };
    }
    let step = Duration::from_millis(250);
    let mut waited = Duration::ZERO;
    while waited < grace && !blockers(fs).is_empty() {
        sleep(step);
        waited += step;
    }
    for (pid, _) in blockers(fs) {
        // SAFETY: as above.
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }
    // The kernel re-enables hibernation once the memory is released.
    for _ in 0..20 {
        if available(fs) {
            break;
        }
        sleep(step);
    }
    names
}

/// zram swap devices in use, with their priorities, from /proc/swaps.
pub fn zram_swaps(fs: &Sysfs) -> Vec<(String, i32)> {
    fs.read_opt("/proc/swaps").ok().flatten().map(|t| parse_zram_swaps(&t)).unwrap_or_default()
}

fn parse_zram_swaps(text: &str) -> Vec<(String, i32)> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let (dev, prio) = (f.first()?, f.get(4)?.parse().ok()?);
            dev.starts_with("/dev/zram").then(|| (dev.to_string(), prio))
        })
        .collect()
}

/// Disk swap (not zram) that is active, in KiB: (size, used).
pub fn disk_swap_kib(fs: &Sysfs) -> (u64, u64) {
    let text = fs.read_opt("/proc/swaps").ok().flatten().unwrap_or_default();
    text.lines().skip(1).fold((0, 0), |(s, u), l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        match (f.first(), f.get(2).and_then(|v| v.parse::<u64>().ok()), f.get(3).and_then(|v| v.parse::<u64>().ok())) {
            (Some(d), Some(size), Some(used)) if !d.starts_with("/dev/zram") => (s + size, u + used),
            _ => (s, u),
        }
    })
}

/// KiB of data a zram device holds (uncompressed), from its mm_stat.
pub fn zram_data_kib(fs: &Sysfs, dev: &str) -> u64 {
    let name = dev.trim_start_matches("/dev/");
    fs.read_opt(format!("/sys/block/{name}/mm_stat"))
        .ok()
        .flatten()
        .and_then(|t| t.split_whitespace().next().and_then(|v| v.parse::<u64>().ok()))
        .map_or(0, |b| b / 1024)
}

/// The lid is closed (nobody is using the laptop).
pub fn lid_closed(fs: &Sysfs) -> bool {
    fs.list("/proc/acpi/button/lid").unwrap_or_default().iter().any(|l| {
        fs.read_opt(format!("/proc/acpi/button/lid/{l}/state")).ok().flatten().is_some_and(|s| s.contains("closed"))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn zram_swaps_are_found_with_priority() {
        let t = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n\
                 /swapfile                               file\t\t16777212\t512\t\t-1\n\
                 /dev/zram0                              partition\t11920380\t2616\t\t100\n";
        assert_eq!(super::parse_zram_swaps(t), vec![("/dev/zram0".to_string(), 100)]);
        assert!(super::parse_zram_swaps("Filename Type Size Used Priority\n").is_empty());
    }

    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn finds_secretmem_holders_and_reads_availability() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        for (pid, comm, target) in [(100, "bitwarden-app", "/secretmem (deleted)"), (200, "bash", "/dev/pts/1")] {
            fs::create_dir_all(r.join(format!("proc/{pid}/fd"))).unwrap();
            fs::write(r.join(format!("proc/{pid}/comm")), format!("{comm}\n")).unwrap();
            symlink(target, r.join(format!("proc/{pid}/fd/3"))).unwrap();
        }
        fs::create_dir_all(r.join("sys/power")).unwrap();
        fs::write(r.join("sys/power/disk"), "[disabled]\n").unwrap();
        let s = Sysfs::with_root(r);
        assert_eq!(blockers(&s), vec![(100, "bitwarden-app".to_string())]);
        assert!(!available(&s));
        fs::write(r.join("sys/power/disk"), "[platform] shutdown reboot suspend test_resume\n").unwrap();
        assert!(available(&s));
    }
}
