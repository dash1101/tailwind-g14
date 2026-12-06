//! Face unlock (Howdy 3 + the IR camera): which places use it (PAM), its settings
//! (/etc/howdy/config.ini) and the enrolled face models.
//!
//! PAM layout (the same one `tailwind-g14 setup face` writes):
//!   sudo, sudo-i, polkit-1: `auth sufficient pam_howdy.so` before `@include common-auth`,
//!     so a face is tried first and the password stack follows unchanged.
//!   lock screen: a copy of kscreenlocker's `kde-fingerprint` stack (it runs next to the
//!     password field) with pam_fprintd replaced by pam_howdy.
//! Each Howdy line is preceded by `pam_exec linux-enable-ir-emitter run` (optional) when
//! that tool is installed: the IR light needs switching on after reboot/sleep.
//!
//! SAFETY: the lock-screen stack only works because pam_howdy is its one real auth
//! module. Removing just that line would leave a stack that always succeeds, so turning
//! the lock screen off deletes the whole override file (back to KDE's own file, whose
//! pam_fprintd fails without a fingerprint reader). Tested below.

use tailwind_hw::Sysfs;
use serde::{Deserialize, Serialize};

pub const CONFIG: &str = "/etc/howdy/config.ini";
pub const MODELS: &str = "/etc/howdy/models";
pub const HOWDY_SO: &str = "/lib/security/howdy/pam_howdy.so";
const EMITTER: &str = "/usr/local/bin/linux-enable-ir-emitter";
const LOCK: &str = "/etc/pam.d/kde-fingerprint";
const LOCK_VENDOR: &str = "/usr/lib/pam.d/kde-fingerprint";
const POLKIT: &str = "/etc/pam.d/polkit-1";
const POLKIT_VENDOR: &str = "/usr/lib/pam.d/polkit-1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Lock,
    Sudo,
    Polkit,
}

impl Place {
    pub fn parse(s: &str) -> Option<Place> {
        match s {
            "lock" => Some(Place::Lock),
            "sudo" => Some(Place::Sudo),
            "polkit" => Some(Place::Polkit),
            _ => None,
        }
    }

    fn files(self) -> &'static [&'static str] {
        match self {
            Place::Lock => &[LOCK],
            Place::Sudo => &["/etc/pam.d/sudo", "/etc/pam.d/sudo-i"],
            Place::Polkit => &[POLKIT],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FaceModel {
    pub id: u32,
    pub label: String,
    /// Unix time it was added.
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FaceStatus {
    pub installed: bool,
    /// KDE Plasma's lock screen is present (the lock-screen hook is KDE-specific).
    pub lock_available: bool,
    /// Howdy's master switch (`disabled = false`).
    pub enabled: bool,
    pub lock: bool,
    pub sudo: bool,
    pub polkit: bool,
    /// Lower is stricter (Howdy's default 3.5).
    pub certainty: f64,
    /// Keep a snapshot of failed attempts (root-only, /var/log/howdy/snapshots).
    pub save_failed: bool,
    pub models: Vec<FaceModel>,
    pub ir_emitter: bool,
}

fn get_key(ini: &str, key: &str) -> Option<String> {
    ini.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().to_string())
    })
}

fn set_key(ini: &str, key: &str, value: &str) -> Option<String> {
    let mut found = false;
    let out: Vec<String> = ini
        .lines()
        .map(|l| match l.split_once('=') {
            Some((k, _)) if k.trim() == key && !l.trim_start().starts_with('#') => {
                found = true;
                format!("{key} = {value}")
            }
            _ => l.to_string(),
        })
        .collect();
    found.then(|| out.join("\n") + "\n")
}

pub fn place_enabled(fs: &Sysfs, p: Place) -> bool {
    p.files().iter().all(|f| fs.read_opt(*f).ok().flatten().is_some_and(|t| t.contains("pam_howdy.so")))
}

pub fn status(fs: &Sysfs, user: &str) -> FaceStatus {
    let Some(ini) = fs.read_opt(CONFIG).ok().flatten() else { return FaceStatus::default() };
    let models = fs
        .read_opt(format!("{MODELS}/{user}.dat"))
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str::<Vec<serde_json::Value>>(&t).ok())
        .unwrap_or_default()
        .iter()
        .map(|m| FaceModel {
            id: m.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            label: m.get("label").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            time: m.get("time").and_then(|v| v.as_i64()).unwrap_or(0),
        })
        .collect();
    FaceStatus {
        installed: true,
        lock_available: fs.exists(LOCK_VENDOR),
        enabled: get_key(&ini, "disabled").as_deref() != Some("true"),
        lock: place_enabled(fs, Place::Lock),
        sudo: place_enabled(fs, Place::Sudo),
        polkit: place_enabled(fs, Place::Polkit),
        certainty: get_key(&ini, "certainty").and_then(|v| v.parse().ok()).unwrap_or(3.5),
        save_failed: get_key(&ini, "save_failed").as_deref() == Some("true"),
        models,
        ir_emitter: fs.path(EMITTER).is_file(),
    }
}

/// Set Howdy options. Certainty is limited to 2.0-5.0 (Howdy: above 5 is unsafe).
pub fn set_options(fs: &Sysfs, enabled: bool, certainty: f64, save_failed: bool) -> Result<(), String> {
    if !(2.0..=5.0).contains(&certainty) {
        return Err("strictness (certainty) must be 2.0-5.0".into());
    }
    let mut ini = fs.read(CONFIG).map_err(|e| e.to_string())? + "\n";
    for (k, v) in [
        ("disabled", (!enabled).to_string()),
        ("certainty", format!("{certainty:.1}")),
        ("save_failed", save_failed.to_string()),
    ] {
        ini = set_key(&ini, k, &v).ok_or_else(|| format!("no '{k}' setting in {CONFIG}"))?;
    }
    fs.write(CONFIG, &(ini.trim_end().to_string() + "\n")).map_err(|e| e.to_string())
}

fn auth_lines(fs: &Sysfs, control: &str) -> String {
    let mut s = String::new();
    if fs.path(EMITTER).is_file() {
        s += &format!("auth       optional   pam_exec.so quiet {EMITTER} run\n");
    }
    s += &format!("auth       {control} {HOWDY_SO}\n");
    s
}

/// Insert face lines before the first `@include common-auth`.
fn add_before_common_auth(text: &str, lines: &str) -> Result<String, String> {
    let i = text.find("@include common-auth").ok_or("no '@include common-auth' line")?;
    let start = text[..i].rfind('\n').map_or(0, |n| n + 1);
    Ok(format!("{}{}{}", &text[..start], lines, &text[start..]))
}

fn strip_face_lines(text: &str) -> String {
    let mut out = String::new();
    for l in text.lines().filter(|l| !l.contains("pam_howdy.so") && !l.contains("linux-enable-ir-emitter run")) {
        out.push_str(l);
        out.push('\n');
    }
    out
}

pub fn set_place(fs: &Sysfs, p: Place, on: bool) -> Result<(), String> {
    let e = |e: tailwind_hw::HwError| e.to_string();
    if on && !fs.path(HOWDY_SO).is_file() {
        return Err("Howdy is not installed".into());
    }
    match (p, on) {
        (Place::Lock, true) => {
            if place_enabled(fs, p) {
                return Ok(());
            }
            let vendor = fs.read(LOCK_VENDOR).map_err(e)?;
            let mut out = String::new();
            let mut replaced = false;
            for l in vendor.lines() {
                if !replaced && l.trim_start().starts_with("auth") && l.contains("pam_fprintd.so") {
                    out += &auth_lines(fs, "required  ");
                    replaced = true;
                } else {
                    out += l;
                    out.push('\n');
                }
            }
            if !replaced {
                return Err(format!("{LOCK_VENDOR} has no pam_fprintd auth line to replace"));
            }
            fs.write(LOCK, &(out.trim_end().to_string() + "\n")).map_err(e)
        }
        (Place::Lock, false) => {
            // whole file: never leave a lock-screen stack without its auth module
            if fs.exists(LOCK) && !fs.is_dry_run() {
                std::fs::remove_file(fs.path(LOCK)).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        (Place::Polkit, true) | (Place::Sudo, true) => {
            for f in p.files() {
                let text = match fs.read_opt(*f).map_err(e)? {
                    Some(t) => t + "\n",
                    None if p == Place::Polkit => fs.read(POLKIT_VENDOR).map_err(e)? + "\n",
                    None => return Err(format!("{f} is missing")),
                };
                if text.contains("pam_howdy.so") {
                    continue;
                }
                let new = add_before_common_auth(&text, &auth_lines(fs, "sufficient"))?;
                fs.write(*f, &(new.trim_end().to_string() + "\n")).map_err(e)?;
            }
            Ok(())
        }
        (Place::Polkit, false) | (Place::Sudo, false) => {
            for f in p.files() {
                if let Some(t) = fs.read_opt(*f).map_err(e)? {
                    if t.contains("pam_howdy.so") || t.contains("linux-enable-ir-emitter") {
                        let new = strip_face_lines(&t);
                        if !new.contains("@include common-auth") {
                            return Err(format!("{f} would be left without its password rules; not changed"));
                        }
                        fs.write(*f, &(new.trim_end().to_string() + "\n")).map_err(e)?;
                    }
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SUDO: &str = "#%PAM-1.0\nsession    required   pam_limits.so\n@include common-auth\n@include common-account\n@include common-session-noninteractive\n";
    const POLKIT_V: &str = "#%PAM-1.0\n@include common-auth\n@include common-account\n@include common-password\n";
    const KDEFP: &str = "auth    requisite       pam_nologin.so\nauth\trequired\tpam_succeed_if.so user != root quiet_success\nauth\trequired\tpam_fprintd.so\nauth    optional        pam_kwallet5.so\n@include common-account\npassword required       pam_fprintd.so\n";
    const INI: &str = "[core]\ndisabled = false\ncertainty = 3.8\n# certainty = 9\n[snapshots]\nsave_failed = false\n";

    fn root(with_emitter: bool) -> (tempfile::TempDir, Sysfs) {
        let d = tempfile::tempdir().unwrap();
        let w = |p: &str, t: &str| {
            let f = d.path().join(p.trim_start_matches('/'));
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, t).unwrap();
        };
        w("/etc/pam.d/sudo", SUDO);
        w("/etc/pam.d/sudo-i", SUDO);
        w(POLKIT_VENDOR, POLKIT_V);
        w(LOCK_VENDOR, KDEFP);
        w(HOWDY_SO, "");
        w(CONFIG, INI);
        w(&format!("{MODELS}/alice.dat"), r#"[{"time": 1796531270, "label": "1", "id": 0, "data": []}]"#);
        if with_emitter {
            w(EMITTER, "");
        }
        let s = Sysfs::with_root(d.path());
        (d, s)
    }

    fn read(fs: &Sysfs, p: &str) -> String {
        fs.read(p).unwrap()
    }

    #[test]
    fn sudo_and_polkit_get_face_before_password_and_back() {
        let (_d, fs) = root(true);
        set_place(&fs, Place::Sudo, true).unwrap();
        set_place(&fs, Place::Polkit, true).unwrap();
        let s = read(&fs, "/etc/pam.d/sudo");
        let lines: Vec<&str> = s.lines().collect();
        let howdy = lines.iter().position(|l| l.contains("pam_howdy.so")).unwrap();
        let emit = lines.iter().position(|l| l.contains("linux-enable-ir-emitter run")).unwrap();
        let common = lines.iter().position(|l| *l == "@include common-auth").unwrap();
        assert!(emit < howdy && howdy < common);
        assert!(lines[howdy].contains("sufficient"));
        assert!(read(&fs, POLKIT).contains("pam_howdy.so"), "polkit override created from vendor file");
        // idempotent
        set_place(&fs, Place::Sudo, true).unwrap();
        assert_eq!(read(&fs, "/etc/pam.d/sudo").matches("pam_howdy").count(), 1);
        let st = status(&fs, "alice");
        assert!(st.sudo && st.polkit && !st.lock && st.ir_emitter);
        set_place(&fs, Place::Sudo, false).unwrap();
        assert_eq!(read(&fs, "/etc/pam.d/sudo"), SUDO.trim_end());
        assert!(!status(&fs, "alice").sudo);
    }

    #[test]
    fn lock_screen_replaces_fingerprint_and_off_removes_the_whole_file() {
        let (_d, fs) = root(false);
        set_place(&fs, Place::Lock, true).unwrap();
        let t = read(&fs, LOCK);
        assert!(!t.lines().any(|l| l.starts_with("auth") && l.contains("pam_fprintd")));
        assert!(t.lines().any(|l| l.contains("required") && l.contains("pam_howdy.so")), "{t}");
        assert!(!t.contains("linux-enable-ir-emitter"), "no emitter line without the tool");
        set_place(&fs, Place::Lock, false).unwrap();
        assert!(!fs.exists(LOCK), "never a lock stack without its auth module");
        assert!(!status(&fs, "alice").lock);
    }

    #[test]
    fn options_and_models() {
        let (_d, fs) = root(false);
        let st = status(&fs, "alice");
        assert!(st.installed && st.enabled && !st.save_failed);
        assert_eq!(st.certainty, 3.8);
        assert_eq!(st.models, vec![FaceModel { id: 0, label: "1".into(), time: 1796531270 }]);
        set_options(&fs, false, 3.0, true).unwrap();
        let ini = read(&fs, CONFIG);
        assert!(ini.contains("disabled = true") && ini.contains("certainty = 3.0") && ini.contains("save_failed = true"));
        assert!(ini.contains("# certainty = 9"), "comments untouched");
        assert!(set_options(&fs, true, 6.0, false).is_err());
    }
}
