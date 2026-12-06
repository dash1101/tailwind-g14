//! A thin, testable view of the kernel's sysfs/procfs.
//!
//! Every hardware read and write in this crate goes through [`Sysfs`]. In production the root
//! is `/`; in tests it is a fixture tree captured from a real machine
//! (`tools/capture-fixture.sh`), so the logic can be exercised without the laptop.
//! Writes are recorded, and with `dry_run` they are only recorded.

use crate::error::{HwError, Result};
use std::{
    fs, io,
    path::{Path, PathBuf},
    str::FromStr,
    sync::Mutex,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteOp {
    pub path: PathBuf,
    pub value: String,
}

#[derive(Debug)]
pub struct Sysfs {
    root: PathBuf,
    dry_run: bool,
    log: Mutex<Vec<WriteOp>>,
}

impl Sysfs {
    /// The live system.
    pub fn system() -> Self {
        Self::with_root("/")
    }

    /// A tree rooted somewhere else, e.g. a test fixture.
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), dry_run: false, log: Mutex::new(Vec::new()) }
    }

    /// Record writes without performing them.
    pub fn dry_run(mut self, on: bool) -> Self {
        self.dry_run = on;
        self
    }

    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    /// True when this handle points at the live system rather than a test tree.
    pub fn is_system(&self) -> bool {
        self.root == Path::new("/")
    }

    /// Map an absolute system path (`/sys/...`) into this tree.
    pub fn path(&self, p: impl AsRef<Path>) -> PathBuf {
        let p = p.as_ref();
        self.root.join(p.strip_prefix("/").unwrap_or(p))
    }

    fn io_err(p: &Path, e: io::Error) -> HwError {
        HwError::Io { path: p.to_path_buf(), source: e }
    }

    /// Read a file, trimming the trailing newline sysfs adds.
    pub fn read(&self, p: impl AsRef<Path>) -> Result<String> {
        let p = p.as_ref();
        fs::read_to_string(self.path(p)).map(|s| s.trim_end().to_string()).map_err(|e| Self::io_err(p, e))
    }

    /// Like [`read`](Self::read), but a missing file is `None` rather than an error.
    pub fn read_opt(&self, p: impl AsRef<Path>) -> Result<Option<String>> {
        match self.read(p) {
            Ok(s) => Ok(Some(s)),
            Err(HwError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn read_parse<T: FromStr>(&self, p: impl AsRef<Path>) -> Result<T> {
        let p = p.as_ref();
        let s = self.read(p)?;
        s.trim().parse().map_err(|_| HwError::Parse { path: p.to_path_buf(), value: s })
    }

    pub fn read_parse_opt<T: FromStr>(&self, p: impl AsRef<Path>) -> Result<Option<T>> {
        let p = p.as_ref();
        match self.read_opt(p)? {
            None => Ok(None),
            Some(s) => s.trim().parse().map(Some).map_err(|_| HwError::Parse { path: p.to_path_buf(), value: s }),
        }
    }

    pub fn exists(&self, p: impl AsRef<Path>) -> bool {
        self.path(p).exists()
    }

    /// Entry names in a directory, sorted. A missing directory is an empty list.
    pub fn list(&self, dir: impl AsRef<Path>) -> Result<Vec<String>> {
        let dir = dir.as_ref();
        let rd = match fs::read_dir(self.path(dir)) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Self::io_err(dir, e)),
        };
        let mut names: Vec<String> =
            rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort_by(|a, b| natural_cmp(a, b));
        Ok(names)
    }

    /// The last component of a symlink's target (e.g. a device's bound `driver`).
    pub fn link_name(&self, p: impl AsRef<Path>) -> Option<String> {
        fs::read_link(self.path(p)).ok()?.file_name().map(|n| n.to_string_lossy().into_owned())
    }

    /// Write a value. Always recorded; skipped on disk in dry-run mode.
    pub fn write(&self, p: impl AsRef<Path>, value: &str) -> Result<()> {
        let p = p.as_ref();
        self.log.lock().unwrap().push(WriteOp { path: p.to_path_buf(), value: value.to_string() });
        if self.dry_run {
            return Ok(());
        }
        fs::write(self.path(p), value).map_err(|e| Self::io_err(p, e))
    }

    /// Writes made (or, in dry-run mode, intended) so far.
    pub fn writes(&self) -> Vec<WriteOp> {
        self.log.lock().unwrap().clone()
    }
}

/// Sort `cpu2` before `cpu10`, `hwmon9` before `hwmon10`.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(s: &str) -> (&str, Option<u64>) {
        let i = s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        (&s[..i], s[i..].parse().ok())
    }
    split(a).cmp(&split(b)).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::natural_cmp;

    #[test]
    fn natural_order() {
        let mut v = vec!["cpu10", "cpu2", "cpu1", "hwmon10", "hwmon9", "cpufreq"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["cpu1", "cpu2", "cpu10", "cpufreq", "hwmon9", "hwmon10"]);
    }
}
