//! Hardware access for the ASUS ROG Zephyrus G14 2023 (GA402X).
//!
//! Reads are plain functions over a [`Sysfs`] handle; writes validate against what
//! the kernel/firmware reports *right now* and refuse combinations that could leave
//! the machine without a display. Policy (what to set when) lives in the daemon.

pub mod armoury;
pub mod aura;
pub mod cpu;
pub mod display;
pub mod fans;
mod error;
pub mod gpu;
pub mod kbd;
pub mod platform;
pub mod power;
pub mod rapl;
pub mod snapshot;
mod sysfs;
pub mod thermal;

pub use error::{HwError, Result};
pub use snapshot::Snapshot;
pub use sysfs::{Sysfs, WriteOp};
