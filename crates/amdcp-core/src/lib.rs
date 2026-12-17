//! Hardware abstraction layer for the AMD Control Panel.
//!
//! Reading metrics works as a normal user; every setter needs root and is
//! meant to be called from the privileged daemon.

pub mod cpu;
pub mod gpu;
pub mod model;
pub mod ryzenadj;
pub mod sysfs;

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path}: unexpected value {value:?}")]
    Parse { path: PathBuf, value: String },
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// An external tool (ryzenadj) failed; the message is its own output.
    #[error("{0}")]
    Tool(String),
    #[error("invalid value: {0}")]
    InvalidValue(String),
}

pub type Result<T> = std::result::Result<T, Error>;
