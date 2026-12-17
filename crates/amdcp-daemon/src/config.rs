use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use amdcp_core::model::Config;

pub const DEFAULT_PATH: &str = "/etc/amdcp/config.toml";

/// `$AMDCP_CONFIG`, else `/etc/amdcp/config.toml`; in `--session` (development)
/// mode `~/.config/amdcp-dev/config.toml`, since /etc is not writable.
pub fn path(session: bool) -> PathBuf {
    if let Some(p) = std::env::var_os("AMDCP_CONFIG") {
        return p.into();
    }
    if session {
        return user_dir("XDG_CONFIG_HOME", ".config").join("amdcp-dev/config.toml");
    }
    DEFAULT_PATH.into()
}

/// Where firmware defaults are kept: systemd's `$STATE_DIRECTORY`, else
/// `/var/lib/amdcp`, or `~/.local/state/amdcp-dev` in development mode.
pub fn state_dir(session: bool) -> PathBuf {
    if let Some(p) = std::env::var_os("STATE_DIRECTORY") {
        return p.into();
    }
    if session {
        return user_dir("XDG_STATE_HOME", ".local/state").join("amdcp-dev");
    }
    "/var/lib/amdcp".into()
}

fn user_dir(xdg_var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(xdg_var)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(fallback)))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// Loads the config. A missing file is an empty config; a broken one is
/// moved aside so a bad edit cannot keep the daemon from starting.
pub fn load(path: &Path) -> Config {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Config::default(),
        Err(e) => {
            tracing::error!("reading {}: {e}", path.display());
            return Config::default();
        }
    };
    match toml::from_str(&raw) {
        Ok(cfg) => cfg,
        Err(e) => {
            let backup = path.with_extension("toml.broken");
            tracing::error!("{} is invalid ({e}); moved to {}", path.display(), backup.display());
            let _ = fs::rename(path, backup);
            Config::default()
        }
    }
}

/// Writes atomically: temp file in the same directory, then rename.
pub fn save(path: &Path, cfg: &Config) -> std::io::Result<()> {
    let body = toml::to_string_pretty(cfg).map_err(std::io::Error::other)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(b"# Managed by amdcp-daemon. Edit through the control panel.\n")?;
    f.write_all(body.as_bytes())?;
    f.sync_all()?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use amdcp_core::gpu::PerformanceLevel;
    use amdcp_core::model::GpuConfig;

    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!("amdcp-test-{}", std::process::id()));
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.cpu.boost = Some(false);
        cfg.ryzenadj.limits.stapm_watts = Some(25.0);
        cfg.ryzenadj.reapply_secs = Some(10);
        cfg.gpus.insert(
            "0000:65:00.0".into(),
            GpuConfig { performance_level: Some(PerformanceLevel::Manual), sclk_max_mhz: Some(2400), ..Default::default() },
        );
        save(&path, &cfg).unwrap();
        assert_eq!(load(&path), cfg);
        fs::write(&path, "not = [valid").unwrap();
        assert_eq!(load(&path), Config::default());
        assert!(path.with_extension("toml.broken").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
