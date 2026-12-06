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

use tailwind_hw::Sysfs;
use std::{thread::sleep, time::Duration};

const WAKEALARM: &str = "/sys/class/rtc/rtc0/wakealarm";
const POWER_DISK: &str = "/sys/power/disk";
/// Hibernate (while awake, on battery) at or below this charge.
pub const CRITICAL_PCT: u8 = 6; // before Plasma's 5 % critical action
/// Warning shown before a low-battery hibernate.
pub const WARNING_SECS: u32 = 60;

/// Kernel hibernation possible right now? (`[disabled]` while secretmem is in use.)
pub fn available(fs: &Sysfs) -> bool {
    fs.read_opt(POWER_DISK).ok().flatten().is_some_and(|s| !s.contains("[disabled]"))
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

#[cfg(test)]
mod tests {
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
