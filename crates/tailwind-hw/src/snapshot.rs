//! Everything at once, for `tailwind-g14 status`, the GUI's home page and logs.
//! A section that fails to read becomes `None` plus a warning, so one broken
//! interface never hides the rest.

use crate::{armoury, cpu, display, fans, gpu, kbd, platform, power, thermal, Sysfs};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub pl1: Option<armoury::Attr>,
    pub pl2: Option<armoury::Attr>,
    pub pl3: Option<armoury::Attr>,
    pub nv_temp_target: Option<armoury::Attr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub on_ac: Option<bool>,
    pub battery: Option<power::Battery>,
    #[serde(default)]
    pub charger: Option<power::Charger>,
    pub profile: Option<String>,
    pub profile_choices: Vec<String>,
    pub cpu: Option<cpu::Cpu>,
    pub limits: Option<Limits>,
    pub dgpu: Option<gpu::Dgpu>,
    pub backlights: Vec<display::Backlight>,
    pub panel_overdrive: Option<bool>,
    pub kbd: Option<kbd::KbdBacklight>,
    pub thermal: Option<thermal::Thermal>,
    /// Empty if the firmware has no custom fan curves.
    #[serde(default)]
    pub fans: Vec<fans::FanCurve>,
    pub warnings: Vec<String>,
}

impl Snapshot {
    pub fn read(fs: &Sysfs) -> Snapshot {
        let mut w = Warnings(Vec::new());
        let attr = |n| armoury::attr(fs, n);
        Snapshot {
            on_ac: w.ok("power", power::on_ac(fs)).flatten(),
            battery: w.ok("battery", power::battery(fs)).flatten(),
            charger: w.ok("charger", power::charger(fs)).flatten(),
            profile: w.ok("profile", platform::profile(fs)).flatten(),
            profile_choices: w.ok("profile", platform::choices(fs)).unwrap_or_default(),
            cpu: w.ok("cpu", cpu::read(fs)),
            limits: w.ok(
                "limits",
                (|| {
                    Ok(Limits {
                        pl1: attr(armoury::PPT_PL1)?,
                        pl2: attr(armoury::PPT_PL2)?,
                        pl3: attr(armoury::PPT_PL3)?,
                        nv_temp_target: attr(armoury::NV_TEMP_TARGET)?,
                    })
                })(),
            ),
            dgpu: w.ok("dgpu", gpu::read(fs)),
            backlights: w.ok("backlight", display::backlights(fs)).unwrap_or_default(),
            panel_overdrive: w.ok("overdrive", attr(armoury::PANEL_OVERDRIVE)).flatten().map(|a| a.current == "1"),
            kbd: w.ok("keyboard", kbd::read(fs)).flatten(),
            thermal: w.ok("thermal", thermal::read(fs)),
            fans: w.ok("fans", fans::read(fs)).unwrap_or_default(),
            warnings: w.0,
        }
    }
}

struct Warnings(Vec<String>);

impl Warnings {
    fn ok<T>(&mut self, what: &str, r: crate::Result<T>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.0.push(format!("{what}: {e}"));
                None
            }
        }
    }
}
