//! Mobile Ryzen APU power limits through the `ryzenadj` command-line tool.
//!
//! ryzenadj talks to the SMU via the `ryzen_smu` module or `/dev/mem`, so it
//! needs root. Firmware (BIOS, `amd_pmf`, platform profiles) can silently
//! restore its own limits, which is why the daemon re-applies them periodically.

use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Checked after `$PATH`, which is minimal under some service managers.
const SEARCH_PATHS: [&str; 4] =
    ["/usr/bin/ryzenadj", "/usr/local/bin/ryzenadj", "/usr/sbin/ryzenadj", "/run/current-system/sw/bin/ryzenadj"];

/// Desired limits. `None` leaves a limit untouched.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RyzenAdjLimits {
    /// Sustained power limit (STAPM), watts.
    pub stapm_watts: Option<f32>,
    /// Short boost power limit (PPT fast), watts.
    pub fast_watts: Option<f32>,
    /// Average power limit (PPT slow), watts.
    pub slow_watts: Option<f32>,
    /// Tctl temperature limit, °C.
    pub tctl_celsius: Option<u32>,
    /// APU skin temperature limit (STT), °C.
    pub apu_skin_celsius: Option<u32>,
}

impl RyzenAdjLimits {
    pub const WATTS_RANGE: (f32, f32) = (3.0, 150.0);
    pub const TCTL_RANGE: (u32, u32) = (50, 105);
    pub const SKIN_RANGE: (u32, u32) = (30, 80);

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<()> {
        let (wmin, wmax) = Self::WATTS_RANGE;
        for (name, w) in [("stapm", self.stapm_watts), ("fast", self.fast_watts), ("slow", self.slow_watts)] {
            if let Some(w) = w
                && !(wmin..=wmax).contains(&w) {
                    return Err(Error::InvalidValue(format!("{name} limit {w} W is outside {wmin}-{wmax} W")));
                }
        }
        if let Some(t) = self.tctl_celsius {
            let (min, max) = Self::TCTL_RANGE;
            if !(min..=max).contains(&t) {
                return Err(Error::InvalidValue(format!("Tctl limit {t} °C is outside {min}-{max} °C")));
            }
        }
        if let Some(t) = self.apu_skin_celsius {
            let (min, max) = Self::SKIN_RANGE;
            if !(min..=max).contains(&t) {
                return Err(Error::InvalidValue(format!("skin limit {t} °C is outside {min}-{max} °C")));
            }
        }
        Ok(())
    }

    fn args(&self) -> Vec<String> {
        let mw = |w: f32| (w * 1000.0).round() as u32;
        let mut args = Vec::new();
        if let Some(w) = self.stapm_watts {
            args.push(format!("--stapm-limit={}", mw(w)));
        }
        if let Some(w) = self.fast_watts {
            args.push(format!("--fast-limit={}", mw(w)));
        }
        if let Some(w) = self.slow_watts {
            args.push(format!("--slow-limit={}", mw(w)));
        }
        if let Some(t) = self.tctl_celsius {
            args.push(format!("--tctl-temp={t}"));
        }
        if let Some(t) = self.apu_skin_celsius {
            args.push(format!("--apu-skin-temp={t}"));
        }
        args
    }
}

/// A limit and the live value the SMU reports against it.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LimitReading {
    pub limit: Option<f32>,
    pub value: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RyzenAdjInfo {
    pub family: Option<String>,
    pub stapm: LimitReading,
    pub fast: LimitReading,
    pub slow: LimitReading,
    pub tctl: LimitReading,
    pub apu_skin: LimitReading,
}

impl RyzenAdjInfo {
    pub fn has_readings(&self) -> bool {
        [self.stapm, self.fast, self.slow, self.tctl, self.apu_skin].iter().any(|r| r.limit.is_some())
    }
}

#[derive(Debug, Clone)]
pub struct RyzenAdj {
    binary: PathBuf,
}

impl RyzenAdj {
    /// Finds the binary via `$AMDCP_RYZENADJ`, `$PATH`, then the usual
    /// locations (including NixOS's system profile).
    pub fn locate() -> Option<Self> {
        if let Some(p) = std::env::var_os("AMDCP_RYZENADJ").map(PathBuf::from).filter(|p| p.is_file()) {
            return Some(Self { binary: p });
        }
        let from_path = std::env::var_os("PATH")
            .map(|paths| std::env::split_paths(&paths).map(|d| d.join("ryzenadj")).collect::<Vec<_>>())
            .unwrap_or_default();
        from_path
            .into_iter()
            .chain(SEARCH_PATHS.iter().map(PathBuf::from))
            .find(|p| p.is_file())
            .map(|binary| Self { binary })
    }

    fn run(&self, args: &[String]) -> Result<String> {
        let out = Command::new(&self.binary)
            .args(args)
            .output()
            .map_err(|source| Error::Io { path: self.binary.clone(), source })?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr);
        // ryzenadj exits 0 even when it cannot initialise, so look at the text too.
        // "Unable to init power metric table" is not fatal: limits can still be set.
        let fatal = |s: &str| s.contains("Unable to init ryzenadj") || s.contains("Unable to get MP1 SMU Obj");
        if !out.status.success() || fatal(&stderr) || fatal(&stdout) {
            let msg = stderr.lines().chain(stdout.lines()).rfind(|l| !l.trim().is_empty());
            return Err(Error::Tool(format!("ryzenadj: {}", msg.unwrap_or("failed"))));
        }
        Ok(stdout)
    }

    /// Reads limits and live values. Succeeds with empty readings when the SMU
    /// works but its metrics table is unsupported; see [`RyzenAdjInfo::has_readings`].
    pub fn info(&self) -> Result<RyzenAdjInfo> {
        Ok(parse_info(&self.run(&["--info".into()])?))
    }

    pub fn apply(&self, limits: &RyzenAdjLimits) -> Result<()> {
        limits.validate()?;
        let args = limits.args();
        if args.is_empty() {
            return Ok(());
        }
        let out = self.run(&args)?;
        let failed: Vec<&str> = out.lines().filter(|l| l.contains("Failed") || l.contains("not supported")).collect();
        if failed.is_empty() {
            Ok(())
        } else {
            Err(Error::Tool(failed.join("; ")))
        }
    }
}

/// Parses the table printed by `ryzenadj --info`.
pub fn parse_info(raw: &str) -> RyzenAdjInfo {
    let mut info = RyzenAdjInfo {
        family: raw
            .lines()
            .find_map(|l| l.strip_prefix("CPU Family:"))
            .map(|s| s.trim().to_owned()),
        ..Default::default()
    };
    for line in raw.lines().filter(|l| l.starts_with('|')) {
        let cols: Vec<&str> = line.split('|').map(str::trim).collect();
        let (Some(name), Some(value)) = (cols.get(1), cols.get(2)) else { continue };
        let value = value.parse::<f32>().ok().filter(|v| v.is_finite());
        let (slot, is_limit) = match *name {
            "STAPM LIMIT" => (&mut info.stapm, true),
            "STAPM VALUE" => (&mut info.stapm, false),
            "PPT LIMIT FAST" => (&mut info.fast, true),
            "PPT VALUE FAST" => (&mut info.fast, false),
            "PPT LIMIT SLOW" => (&mut info.slow, true),
            "PPT VALUE SLOW" => (&mut info.slow, false),
            "THM LIMIT CORE" => (&mut info.tctl, true),
            "THM VALUE CORE" => (&mut info.tctl, false),
            "STT LIMIT APU" => (&mut info.apu_skin, true),
            "STT VALUE APU" => (&mut info.apu_skin, false),
            _ => continue,
        };
        if is_limit {
            slot.limit = value;
        } else {
            slot.value = value;
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "CPU Family: Hawk Point\nSMU BIOS Interface Version: 24\nVersion: v0.19.0 \nPM Table Version: 4c0009\n\
|        Name         |   Value   |     Parameter      |\n\
|---------------------|-----------|--------------------|\n\
| STAPM LIMIT         |    54.000 | stapm-limit        |\n\
| STAPM VALUE         |     4.893 |                    |\n\
| PPT LIMIT FAST      |    65.000 | fast-limit         |\n\
| PPT VALUE FAST      |     6.120 |                    |\n\
| PPT LIMIT SLOW      |    54.000 | slow-limit         |\n\
| PPT VALUE SLOW      |       nan |                    |\n\
| THM LIMIT CORE      |   100.000 | tctl-temp          |\n\
| THM VALUE CORE      |    49.500 |                    |\n";

    #[test]
    fn parse() {
        let i = parse_info(SAMPLE);
        assert_eq!(i.family.as_deref(), Some("Hawk Point"));
        assert_eq!(i.stapm.limit, Some(54.0));
        assert_eq!(i.fast.value, Some(6.12));
        assert_eq!(i.slow.value, None);
        assert_eq!(i.tctl.limit, Some(100.0));
        assert_eq!(i.apu_skin.limit, None);
    }

    #[test]
    fn missing_table_has_no_readings() {
        let i = parse_info("CPU Family: Hawk Point\nUnable to init power metric table: -5, this does not affect adjustments\n");
        assert_eq!(i.family.as_deref(), Some("Hawk Point"));
        assert!(!i.has_readings());
        assert!(parse_info(SAMPLE).has_readings());
    }

    #[test]
    fn args_and_validation() {
        let l = RyzenAdjLimits { stapm_watts: Some(25.0), tctl_celsius: Some(90), ..Default::default() };
        assert_eq!(l.args(), ["--stapm-limit=25000", "--tctl-temp=90"]);
        assert!(l.validate().is_ok());
        assert!(RyzenAdjLimits { fast_watts: Some(500.0), ..Default::default() }.validate().is_err());
    }
}
