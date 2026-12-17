//! Small helpers for reading and writing sysfs attributes.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// Reads a sysfs attribute as a trimmed string.
pub fn read_string(path: impl AsRef<Path>) -> Result<String> {
    let path = path.as_ref();
    fs::read_to_string(path)
        .map(|s| s.trim().to_owned())
        .map_err(|source| Error::Io { path: path.to_owned(), source })
}

/// Reads a sysfs attribute and parses it.
pub fn read_parse<T: std::str::FromStr>(path: impl AsRef<Path>) -> Result<T> {
    let path = path.as_ref();
    let raw = read_string(path)?;
    raw.parse().map_err(|_| Error::Parse { path: path.to_owned(), value: raw })
}

/// Like [`read_parse`], but returns `None` when the attribute is missing or unreadable.
pub fn read_opt<T: std::str::FromStr>(path: impl AsRef<Path>) -> Option<T> {
    read_parse(path).ok()
}

/// Writes a value to a sysfs attribute.
pub fn write(path: impl AsRef<Path>, value: impl AsRef<str>) -> Result<()> {
    let path = path.as_ref();
    fs::write(path, value.as_ref()).map_err(|source| Error::Io { path: path.to_owned(), source })
}

/// Returns `true` if the current process may write to `path`.
pub fn is_writable(path: impl AsRef<Path>) -> bool {
    fs::OpenOptions::new().write(true).open(path).is_ok()
}

/// Finds the first `hwmon*` directory below a device directory (`<device>/hwmon/hwmonN`).
pub fn device_hwmon(device: &Path) -> Option<PathBuf> {
    fs::read_dir(device.join("hwmon"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("hwmon")))
}

/// Finds a hwmon directory in `/sys/class/hwmon` by its `name` attribute.
pub fn hwmon_by_name(name: &str) -> Option<PathBuf> {
    fs::read_dir("/sys/class/hwmon")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| read_string(p.join("name")).is_ok_and(|n| n == name))
}

/// Parses a cpulist such as `0-3,8,10-11` into individual indices.
pub fn parse_cpu_list(list: &str) -> Vec<u32> {
    list.split(',')
        .filter(|s| !s.is_empty())
        .flat_map(|part| match part.split_once('-') {
            Some((a, b)) => match (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                (Ok(a), Ok(b)) if a <= b => (a..=b).collect(),
                _ => Vec::new(),
            },
            None => part.trim().parse().into_iter().collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_list() {
        assert_eq!(parse_cpu_list("0-3,8,10-11"), vec![0, 1, 2, 3, 8, 10, 11]);
        assert_eq!(parse_cpu_list("0"), vec![0]);
        assert!(parse_cpu_list("").is_empty());
    }
}
