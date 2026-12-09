//! Game mode / Hibernation mode: whether shim (the Secure Boot boot loader) checks
//! signatures.
//!
//! With Secure Boot on and shim checking, the kernel locks itself down, which some games'
//! anti-cheat requires, and lockdown makes the kernel refuse to hibernate. Turning shim's
//! checks off (`mokutil --disable-validation`) keeps Secure Boot on in the firmware, but
//! the kernel then treats Secure Boot as off: no lockdown, hibernation works.
//!
//! The switch only happens at the next restart, in shim's MokManager screen, where
//! someone at the keyboard confirms it with a password. That password only proves
//! physical presence (a request already needs root), so it is a fixed one that is easy to
//! type when MokManager asks for single characters: [`PASSWORD`].

use std::{process::Stdio, time::Duration};
use tailwind_hw::Sysfs;
use tailwind_ipc::SecureBoot;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const EFI_GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
const SHIM: &str = "605dab50-e046-4300-abb6-3dd810dd8b23";
/// What MokManager asks for, a character at a time.
pub const PASSWORD: &str = "11111111";

fn var(fs: &Sysfs, name: &str, guid: &str) -> Option<Vec<u8>> {
    // efivarfs: 4 bytes of attributes, then the value
    std::fs::read(fs.path(format!("/sys/firmware/efi/efivars/{name}-{guid}"))).ok().filter(|d| d.len() > 4).map(|d| d[4..].to_vec())
}

pub fn state(fs: &Sysfs) -> Option<SecureBoot> {
    if !fs.path("/sys/firmware/efi").exists() {
        return None;
    }
    let firmware = var(fs, "SecureBoot", EFI_GLOBAL).is_some_and(|v| v.first() == Some(&1));
    // shim mirrors "validation disabled" here at every boot
    let validation = firmware && var(fs, "MokSBStateRT", SHIM).is_none_or(|v| v.first() != Some(&1));
    // a request waiting for MokManager: MokSBState (u32, 0 = disable validation), password
    let pending = var(fs, "MokSB", SHIM).and_then(|v| v.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) != 0));
    Some(SecureBoot { firmware, validation, pending })
}

/// Ask for Game mode (`validation` true) or Hibernation mode at the next restart. Asking
/// for the mode already in effect cancels a pending switch.
pub async fn request(fs: &Sysfs, validation: bool) -> Result<String, String> {
    let s = state(fs).ok_or("this laptop isn't booted with UEFI")?;
    if !s.firmware {
        return Err("Secure Boot is off in the BIOS, so both modes are the same (hibernation works, Secure Boot games refuse to start). Turn it on in the BIOS first".into());
    }
    let name = SecureBoot::mode_name(validation);
    if s.pending.is_some() {
        cancel(fs).await?;
    }
    if s.validation == validation {
        return Ok(if s.pending.is_some() { format!("cancelled the pending switch; staying in {name}") } else { format!("already in {name}") });
    }
    let arg = if validation { "--enable-validation" } else { "--disable-validation" };
    if fs.is_dry_run() {
        eprintln!("tailwind-g14d: [dry-run] would run mokutil {arg}");
        return Ok(format!("{name} after restart (dry run)"));
    }
    run_with_password(&format!("mokutil {arg}")).await?;
    match state(fs).and_then(|s| s.pending) {
        Some(v) if v == validation => Ok(format!("{name} after the next restart")),
        _ => Err("mokutil finished, but no switch is pending".into()),
    }
}

/// Drop a pending request (efivarfs files are immutable until `chattr -i`).
async fn cancel(fs: &Sysfs) -> Result<(), String> {
    let path = fs.path(format!("/sys/firmware/efi/efivars/MokSB-{SHIM}"));
    if fs.is_dry_run() || !path.exists() {
        return Ok(());
    }
    let _ = tokio::process::Command::new("chattr").arg("-i").arg(&path).status().await;
    std::fs::remove_file(&path).map_err(|e| format!("cancelling the pending switch: {e}"))
}

/// Run `cmd` in a pseudo-terminal (mokutil reads the password from one, with echo off)
/// and type [`PASSWORD`] at each "password" prompt.
pub async fn run_with_password(cmd: &str) -> Result<(), String> {
    let mut child = tokio::process::Command::new("script")
        .args(["-qec", cmd, "/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("script: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let talk = async {
        let (mut seen, mut answered, mut buf) = (String::new(), 0, [0u8; 512]);
        loop {
            let n = stdout.read(&mut buf).await.map_err(|e| e.to_string())?;
            if n == 0 {
                return Ok::<String, String>(seen);
            }
            seen.push_str(&String::from_utf8_lossy(&buf[..n]));
            if seen.matches("password").count() > answered {
                answered += 1;
                stdin.write_all(format!("{PASSWORD}\n").as_bytes()).await.map_err(|e| e.to_string())?;
            }
        }
    };
    let out = tokio::time::timeout(Duration::from_secs(30), talk).await.map_err(|_| format!("{cmd}: no answer in 30 s"))??;
    let status = child.wait().await.map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        let last = out.lines().map(str::trim).rfind(|l| !l.is_empty() && !l.contains("password")).unwrap_or("failed");
        Err(format!("{cmd}: {last}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn types_the_password_at_both_prompts() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake-mokutil");
        std::fs::write(
            &fake,
            "#!/bin/bash\nread -rs -p 'input password: ' a; echo\nread -rs -p 'input password again: ' b; echo\n[ \"$a\" = 11111111 ] && [ \"$a\" = \"$b\" ] || { echo 'password doesn'\\''t match'; exit 1; }\n",
        )
        .unwrap();
        run_with_password(&format!("bash {}", fake.display())).await.unwrap();
        let bad = dir.path().join("fails");
        std::fs::write(&bad, "#!/bin/bash\necho 'SecureBoot validation is disabled in shim'\nexit 1\n").unwrap();
        let e = run_with_password(&format!("bash {}", bad.display())).await.unwrap_err();
        assert!(e.contains("already") || e.contains("disabled in shim"), "{e}");
    }

    #[test]
    fn reads_firmware_and_shim_state() {
        let dir = tempfile::tempdir().unwrap();
        let ev = dir.path().join("sys/firmware/efi/efivars");
        std::fs::create_dir_all(&ev).unwrap();
        let fs = Sysfs::with_root(dir.path());
        std::fs::write(ev.join(format!("SecureBoot-{EFI_GLOBAL}")), [6, 0, 0, 0, 1]).unwrap();
        assert_eq!(state(&fs), Some(SecureBoot { firmware: true, validation: true, pending: None }));
        std::fs::write(ev.join(format!("MokSB-{SHIM}")), [7, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0]).unwrap();
        assert_eq!(state(&fs).unwrap().pending, Some(false));
        std::fs::write(ev.join(format!("MokSBStateRT-{SHIM}")), [6, 0, 0, 0, 1]).unwrap();
        assert!(!state(&fs).unwrap().validation);
    }
}
