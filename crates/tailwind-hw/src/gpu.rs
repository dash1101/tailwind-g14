//! The NVIDIA dGPU: whether it is on the PCI bus, which driver has it, whether it
//! is asleep (runtime D3), and the firmware switches (`dgpu_disable`, MUX).
//!
//! Reading these never wakes the GPU: only cached sysfs/procfs fields are used,
//! never PCI config space or NVML.

use crate::{
    armoury,
    error::{HwError, Result},
    Sysfs,
};
use serde::{Deserialize, Serialize};

const PCI: &str = "/sys/bus/pci/devices";
const NV_VENDOR: &str = "0x10de";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mux {
    /// iGPU drives the panel; dGPU renders on demand (Optimus)
    Hybrid,
    /// dGPU drives the panel directly
    Dgpu,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dgpu {
    /// PCI address of the display function, if it is on the bus
    pub pci: Option<String>,
    /// "10de:2860"
    pub id: Option<String>,
    pub driver: Option<String>,
    /// Kernel runtime PM: "active", "suspended", "resuming", "suspending"
    pub runtime_status: Option<String>,
    /// NVIDIA's own view, e.g. "Enabled (fine-grained)" or "Not supported"
    pub rtd3: Option<String>,
    /// "Off" when video memory is powered down
    pub video_memory: Option<String>,
    /// `dgpu_disable` (true = off in firmware)
    pub disabled_in_firmware: Option<bool>,
    pub mux: Option<Mux>,
}

impl Dgpu {
    pub fn on_bus(&self) -> bool {
        self.pci.is_some()
    }

    pub fn asleep(&self) -> bool {
        self.runtime_status.as_deref() == Some("suspended")
    }

    /// RTD3 is usable: the driver says it is enabled.
    pub fn rtd3_enabled(&self) -> bool {
        self.rtd3.as_deref().is_some_and(|s| s.starts_with("Enabled"))
    }
}

fn find_display_fn(fs: &Sysfs) -> Result<Option<String>> {
    for dev in fs.list(PCI)? {
        let d = format!("{PCI}/{dev}");
        let vendor = fs.read_opt(format!("{d}/vendor"))?;
        let class = fs.read_opt(format!("{d}/class"))?;
        // class 0x03xxxx = display controller
        if vendor.as_deref() == Some(NV_VENDOR) && class.as_deref().is_some_and(|c| c.starts_with("0x03")) {
            return Ok(Some(dev));
        }
    }
    Ok(None)
}

fn nvidia_proc_field(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == key).then(|| v.trim().to_string())
    })
}

pub fn read(fs: &Sysfs) -> Result<Dgpu> {
    let flag = |name| -> Result<Option<String>> { Ok(armoury::attr(fs, name)?.map(|a| a.current)) };
    let disabled_in_firmware = flag(armoury::DGPU_DISABLE)?.map(|v| v == "1");
    let mux = flag(armoury::GPU_MUX_MODE)?.and_then(|v| match v.as_str() {
        "1" => Some(Mux::Hybrid),
        "0" => Some(Mux::Dgpu),
        _ => None,
    });
    let Some(pci) = find_display_fn(fs)? else {
        return Ok(Dgpu {
            pci: None,
            id: None,
            driver: None,
            runtime_status: None,
            rtd3: None,
            video_memory: None,
            disabled_in_firmware,
            mux,
        });
    };
    let d = format!("{PCI}/{pci}");
    let id = match (fs.read_opt(format!("{d}/vendor"))?, fs.read_opt(format!("{d}/device"))?) {
        (Some(v), Some(dv)) => Some(format!("{}:{}", v.trim_start_matches("0x"), dv.trim_start_matches("0x"))),
        _ => None,
    };
    let proc_power = fs.read_opt(format!("/proc/driver/nvidia/gpus/{pci}/power"))?;
    Ok(Dgpu {
        id,
        driver: fs.link_name(format!("{d}/driver")),
        runtime_status: fs.read_opt(format!("{d}/power/runtime_status"))?,
        rtd3: proc_power.as_deref().and_then(|t| nvidia_proc_field(t, "Runtime D3 status")),
        video_memory: proc_power.as_deref().and_then(|t| nvidia_proc_field(t, "Video Memory")),
        disabled_in_firmware,
        mux,
        pci: Some(pci),
    })
}

/// Turn the dGPU off/on in firmware. This only flips the firmware switch; the
/// daemon's state machine is responsible for unloading the driver and removing the
/// device from the bus first.
///
/// Refuses to disable the dGPU while the MUX routes the panel through it: that
/// combination leaves the laptop with no display.
pub fn set_dgpu_disabled(fs: &Sysfs, disabled: bool) -> Result<()> {
    let g = read(fs)?;
    if g.disabled_in_firmware.is_none() {
        return Err(HwError::Unsupported("dgpu_disable"));
    }
    if disabled && g.mux == Some(Mux::Dgpu) {
        return Err(HwError::Unsafe("MUX is in dGPU mode; disabling the dGPU would leave no display".into()));
    }
    if disabled && g.on_bus() {
        return Err(HwError::Unsafe(format!(
            "dGPU {} is still on the PCI bus; remove it first",
            g.pci.unwrap_or_default()
        )));
    }
    armoury::set_unguarded(fs, armoury::DGPU_DISABLE, if disabled { "1" } else { "0" })
}
