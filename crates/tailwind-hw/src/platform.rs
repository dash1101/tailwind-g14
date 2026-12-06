//! ACPI platform profile (quiet / balanced / performance). On the GA402X the
//! firmware ties fan behaviour and default power limits to it.

use crate::{
    error::{HwError, Result},
    Sysfs,
};

const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
const CHOICES: &str = "/sys/firmware/acpi/platform_profile_choices";

pub fn profile(fs: &Sysfs) -> Result<Option<String>> {
    fs.read_opt(PROFILE)
}

pub fn choices(fs: &Sysfs) -> Result<Vec<String>> {
    Ok(fs.read_opt(CHOICES)?.map(|s| s.split_whitespace().map(String::from).collect()).unwrap_or_default())
}

pub fn set_profile(fs: &Sysfs, name: &str) -> Result<()> {
    let choices = choices(fs)?;
    if choices.is_empty() {
        return Err(HwError::Unsupported("platform profile"));
    }
    if !choices.iter().any(|c| c == name) {
        return Err(HwError::Invalid { what: "platform profile", value: name.into(), allowed: choices.join(" ") });
    }
    fs.write(PROFILE, name)
}
