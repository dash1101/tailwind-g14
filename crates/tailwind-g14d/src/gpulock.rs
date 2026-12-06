//! Eco mode: keep the dGPU asleep by not letting apps open it.
//!
//! With runtime D3 working, the dGPU only wakes when something opens its device
//! nodes. Locking them means user apps fall back to the iGPU, so nothing wakes it.
//! The display server (root) may keep its existing handles; they do not prevent
//! runtime suspend. Fully reversible, no reboot.
//!
//! Permissions alone are not enough: NVIDIA's setuid `nvidia-modprobe` resets
//! `/dev/nvidia*` to the module's `NVreg_DeviceFileMode` whenever an app asks. So the
//! module is configured with mode 0660 root:root (packaging/modprobe), and access is
//! granted through a POSIX ACL for the GPU group (`video`), which `nvidia-modprobe`
//! leaves alone. Eco removes the ACL. The DRM nodes are handled through udev/logind.
//!
//! Also here: the pending firmware change applied at shutdown by
//! `tailwind-g14-gpu-mode.service` (`/var/lib/tailwind-g14/gpu-mode-pending`), and listing who holds the GPU.

use tailwind_hw::Sysfs;
use tailwind_ipc::{GpuMode, GpuUser};
use std::{
    ffi::CString,
    fs, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt, fs::PermissionsExt},
    process::Command,
};

pub const RULE: &str = "/run/udev/rules.d/71-g14-dgpu-lock.rules";
pub const PENDING: &str = "/var/lib/tailwind-g14/gpu-mode-pending";

fn nvidia_nodes(fs: &Sysfs) -> Vec<String> {
    fs.list("/dev")
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.starts_with("nvidia") && n != "nvidia-caps")
        .map(|n| format!("/dev/{n}"))
        .filter(|p| fs.path(p).metadata().is_ok_and(|m| !m.is_dir()))
        .collect()
}

fn dri_nodes(fs: &Sysfs, pci: &str) -> Vec<String> {
    fs.list(format!("/sys/bus/pci/devices/{pci}/drm"))
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.starts_with("card") || n.starts_with("renderD"))
        .map(|n| format!("/dev/dri/{n}"))
        .filter(|p| fs.exists(p))
        .collect()
}

/// `NVreg_DeviceFileMode` the module was loaded with (what `nvidia-modprobe` restores).
pub fn module_file_mode(fs: &Sysfs) -> Option<u32> {
    let params = fs.read_opt("/proc/driver/nvidia/params").ok().flatten()?;
    params.lines().find_map(|l| l.strip_prefix("DeviceFileMode:")).and_then(|v| v.trim().parse().ok())
}

/// The lock only holds if the module does not give everyone access by default.
/// False until the machine reboots with the g14 modprobe options.
pub fn lock_effective(fs: &Sysfs) -> bool {
    module_file_mode(fs).is_none_or(|m| m & 0o007 == 0)
}

/// gid of a group from /etc/group.
pub fn group_id(fs: &Sysfs, group: &str) -> Option<u32> {
    fs.read_opt("/etc/group").ok().flatten()?.lines().find_map(|l| {
        let mut f = l.split(':');
        (f.next()? == group).then(|| f.nth(1)?.parse().ok())?
    })
}

/// Give `gid` read/write through an ACL, keeping the owner/group/other bits as they are.
fn grant_group(fs: &Sysfs, p: &str, gid: u32) -> io::Result<()> {
    const USER_OBJ: u16 = 0x01;
    const GROUP_OBJ: u16 = 0x04;
    const GROUP: u16 = 0x08;
    const MASK: u16 = 0x10;
    const OTHER: u16 = 0x20;
    const UNDEFINED: u32 = u32::MAX;
    let mode = fs.path(p).metadata()?.mode();
    let (u, g, o) = (((mode >> 6) & 7) as u16, ((mode >> 3) & 7) as u16, (mode & 7) as u16);
    // posix_acl_xattr format: version 2, then (tag, perm, id) entries sorted by tag.
    let mut buf = 2u32.to_le_bytes().to_vec();
    for (tag, perm, id) in [(USER_OBJ, u, UNDEFINED), (GROUP_OBJ, g, UNDEFINED), (GROUP, 6, gid), (MASK, g | 6, UNDEFINED), (OTHER, o, UNDEFINED)] {
        buf.extend_from_slice(&tag.to_le_bytes());
        buf.extend_from_slice(&perm.to_le_bytes());
        buf.extend_from_slice(&id.to_le_bytes());
    }
    let c = CString::new(fs.path(p).as_os_str().as_bytes()).map_err(io::Error::other)?;
    // SAFETY: valid NUL-terminated path and name; buf outlives the call.
    let r = unsafe { libc::setxattr(c.as_ptr(), c"system.posix_acl_access".as_ptr(), buf.as_ptr().cast(), buf.len(), 0) };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The group's ACL entry is present (apps in the GPU group can open the node).
/// Named (ACL_USER 0x02 / ACL_GROUP 0x08) entries of the file's access ACL, as (tag, id, perm).
fn acl_entries(fs: &Sysfs, p: &str) -> Vec<(u16, u32, u16)> {
    let Ok(c) = CString::new(fs.path(p).as_os_str().as_bytes()) else { return Vec::new() };
    let mut buf = [0u8; 256];
    // SAFETY: valid path/name; buf is writable for its full length.
    let n = unsafe { libc::getxattr(c.as_ptr(), c"system.posix_acl_access".as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    if n < 4 {
        return Vec::new();
    }
    buf[4..n as usize]
        .chunks_exact(8)
        .map(|e| (u16::from_le_bytes([e[0], e[1]]), u32::from_le_bytes([e[4], e[5], e[6], e[7]]), u16::from_le_bytes([e[2], e[3]])))
        .filter(|(tag, _, _)| matches!(tag, 0x02 | 0x08))
        .collect()
}

pub(crate) fn has_group_acl(fs: &Sysfs, p: &str, gid: u32) -> bool {
    acl_entries(fs, p).iter().any(|&(tag, id, perm)| tag == 0x08 && id == gid && perm & 6 == 6)
}

fn rule_text(pci: &str) -> String {
    format!(
        "# Written by tailwind-g14d (Eco GPU mode): keep the NVIDIA dGPU closed to apps so it stays asleep.\n\
         # Deleted when Eco mode ends. /run is cleared at boot.\n\
         SUBSYSTEM==\"drm\", KERNELS==\"{pci}\", TAG-=\"uaccess\", MODE=\"0600\"\n"
    )
}

fn chmod(fs: &Sysfs, p: &str, mode: u32) -> io::Result<()> {
    fs::set_permissions(fs.path(p), fs::Permissions::from_mode(mode))
}

/// Remove the access ACL logind adds for the active user.
fn drop_acl(fs: &Sysfs, p: &str) -> io::Result<()> {
    let c = CString::new(fs.path(p).as_os_str().as_bytes()).map_err(io::Error::other)?;
    // SAFETY: both arguments are valid NUL-terminated strings.
    let r = unsafe { libc::removexattr(c.as_ptr(), c"system.posix_acl_access".as_ptr()) };
    if r == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::ENODATA) | Some(libc::ENOTSUP) => Ok(()),
        _ => Err(e),
    }
}

fn udevadm(fs: &Sysfs, args: &[&str]) {
    if !fs.is_system() {
        return;
    }
    match Command::new("udevadm").args(args).status() {
        Ok(s) if s.success() => {}
        Ok(s) => eprintln!("tailwind-g14d: udevadm {args:?} exited with {s}"),
        Err(e) => eprintln!("tailwind-g14d: udevadm {args:?}: {e}"),
    }
}

/// Apps currently cannot open the dGPU (as far as permissions go; see [`lock_effective`]).
/// Locked = nobody but root can open the NVIDIA control node: no "other" bits, group
/// bits only for group root (what nvidia-modprobe restores with DeviceFileMode=0660),
/// and no user/group ACL entries.
pub fn is_locked(fs: &Sysfs) -> bool {
    let n = "/dev/nvidiactl";
    match fs.path(n).metadata() {
        Ok(m) => {
            let group_open = m.mode() & 0o070 != 0 && m.gid() != 0;
            m.mode() & 0o007 == 0 && !group_open && acl_entries(fs, n).iter().all(|&(_, _, perm)| perm & 6 == 0)
        }
        Err(_) => fs.exists(RULE),
    }
}

/// Make sure apps in `gid` can open the NVIDIA nodes (Auto mode). Idempotent; returns
/// whether anything had to be fixed.
pub fn ensure_open(fs: &Sysfs, gid: u32) -> io::Result<bool> {
    let mut fixed = false;
    for n in nvidia_nodes(fs) {
        if !has_group_acl(fs, &n, gid) {
            if fs.is_dry_run() {
                eprintln!("tailwind-g14d: [dry-run] would grant gid {gid} access to {n}");
            } else {
                grant_group(fs, &n, gid)?;
            }
            fixed = true;
        }
    }
    Ok(fixed)
}

/// Lock the dGPU's nodes. Idempotent: called again after logins and resume because
/// logind may re-add its ACLs.
pub fn lock(fs: &Sysfs, pci: &str) -> io::Result<()> {
    if fs.is_dry_run() {
        eprintln!("tailwind-g14d: [dry-run] would lock dGPU {pci}");
        return Ok(());
    }
    let rule = fs.path(RULE);
    if fs::read_to_string(&rule).ok().as_deref() != Some(rule_text(pci).as_str()) {
        fs::create_dir_all(rule.parent().expect("rule has a parent"))?;
        fs::write(&rule, rule_text(pci))?;
        // Takes effect for future events (e.g. a driver reload). No trigger now: a
        // "change" event on the card makes display servers re-probe its outputs.
        udevadm(fs, &["control", "--reload"]);
    }
    // The ACL must go too: nvidia-modprobe restores the group bits (which are the ACL
    // mask), and that would re-enable a leftover group entry.
    for n in nvidia_nodes(fs).into_iter().chain(dri_nodes(fs, pci)) {
        drop_acl(fs, &n)?;
        chmod(fs, &n, 0o600)?;
    }
    Ok(())
}

pub fn unlock(fs: &Sysfs, pci: &str, gid: u32) -> io::Result<()> {
    if fs.is_dry_run() {
        eprintln!("tailwind-g14d: [dry-run] would unlock dGPU {pci}");
        return Ok(());
    }
    match fs::remove_file(fs.path(RULE)) {
        Ok(()) => udevadm(fs, &["control", "--reload"]),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mode = module_file_mode(fs).unwrap_or(0o660);
    for n in nvidia_nodes(fs) {
        chmod(fs, &n, mode)?;
        grant_group(fs, &n, gid)?;
    }
    for n in dri_nodes(fs, pci) {
        chmod(fs, &n, 0o660)?;
    }
    // Let udev re-apply the normal permissions and logind's ACL to the render node.
    // (Only the render node: a change event on the card would trigger output probing.)
    for n in dri_nodes(fs, pci).iter().filter(|n| n.contains("renderD")) {
        udevadm(fs, &["trigger", "--action=change", "--settle", n]);
    }
    Ok(())
}

/// Processes with any of the dGPU's nodes open.
pub fn users(fs: &Sysfs, pci: Option<&str>) -> Vec<GpuUser> {
    let mut targets = nvidia_nodes(fs);
    if let Some(pci) = pci {
        targets.extend(dri_nodes(fs, pci));
    }
    if targets.is_empty() {
        return Vec::new();
    }
    let me = std::process::id();
    let mut out = Vec::new();
    for pid in fs.list("/proc").unwrap_or_default() {
        let Ok(pid_n) = pid.parse::<u32>() else { continue };
        if pid_n == me {
            continue;
        }
        let fd_dir = fs.path(format!("/proc/{pid}/fd"));
        let Ok(fds) = fs::read_dir(&fd_dir) else { continue };
        let holds = fds.filter_map(|e| e.ok()).any(|e| {
            fs::read_link(e.path()).is_ok_and(|t| targets.iter().any(|n| t.as_os_str().as_bytes() == n.as_bytes()))
        });
        if holds {
            let name = fs.read_opt(format!("/proc/{pid}/comm")).ok().flatten().unwrap_or_default();
            let uid = fs.path(format!("/proc/{pid}")).metadata().map(|m| m.uid()).unwrap_or(u32::MAX);
            out.push(GpuUser { pid: pid_n, name, uid });
        }
    }
    out
}

/// The firmware change queued for the next shutdown, if any.
pub fn pending(fs: &Sysfs) -> Option<GpuMode> {
    match fs.read_opt(PENDING).ok().flatten()?.trim() {
        "integrated" => Some(GpuMode::Integrated),
        "hybrid" => Some(GpuMode::Auto),
        "ultimate" => Some(GpuMode::Ultimate),
        _ => None,
    }
}

/// Queue (or clear) a firmware change. `tailwind-g14-gpu-mode.service` applies it at shutdown,
/// after the display manager has stopped.
pub fn set_pending(fs: &Sysfs, mode: Option<GpuMode>) -> io::Result<()> {
    let value = match mode {
        None => None,
        Some(GpuMode::Integrated) => Some("integrated"),
        Some(GpuMode::Ultimate) => Some("ultimate"),
        Some(GpuMode::Auto | GpuMode::Eco) => Some("hybrid"),
    };
    if pending(fs) == mode {
        return Ok(());
    }
    if fs.is_dry_run() {
        eprintln!("tailwind-g14d: [dry-run] would set pending GPU change to {value:?}");
        return Ok(());
    }
    let p = fs.path(PENDING);
    match value {
        Some(v) => {
            fs::create_dir_all(p.parent().expect("pending has a parent"))?;
            fs::write(p, format!("{v}\n"))
        }
        None => match fs::remove_file(p) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}
