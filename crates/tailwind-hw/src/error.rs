use std::{io, path::PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum HwError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path}: cannot parse {value:?}")]
    Parse { path: PathBuf, value: String },
    #[error("{0} is not available on this machine")]
    Unsupported(&'static str),
    #[error("invalid value {value:?} for {what} (allowed: {allowed})")]
    Invalid { what: &'static str, value: String, allowed: String },
    #[error("refused: {0}")]
    Unsafe(String),
}

pub type Result<T> = std::result::Result<T, HwError>;
