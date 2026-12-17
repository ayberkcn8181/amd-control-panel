//! AMD GPU support through the `amdgpu` kernel driver's sysfs interface.
//!
//! Reference: <https://docs.kernel.org/gpu/amdgpu/thermal.html>

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sysfs::{self, read_opt, read_string};
use crate::{Error, Result};

const AMD_VENDOR_ID: &str = "0x1002";

/// One amdgpu device, identified by its DRM card node (`card0`, `card1`, ...).
#[derive(Debug, Clone)]
pub struct Gpu {
    id: String,
    device: PathBuf,
    hwmon: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuInfo {
    /// DRM card name, e.g. `card1`. Stable for the lifetime of the boot.
    pub id: String,
    /// Marketing name resolved from `pci.ids`, if available.
    pub name: String,
    pub pci_slot: String,
    pub vendor_id: String,
    pub device_id: String,
    pub revision: Option<String>,
    pub vbios: Option<String>,
    pub vram_total_bytes: Option<u64>,
    /// Integrated GPU (APU). Detected from the small dedicated VRAM carve-out.
    pub integrated: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GpuMetrics {
    pub busy_percent: Option<u8>,
    pub mem_busy_percent: Option<u8>,
    pub sclk_mhz: Option<u32>,
    pub mclk_mhz: Option<u32>,
    pub temperatures: Vec<Temperature>,
    pub power_watts: Option<f32>,
    pub vddgfx_mv: Option<u32>,
    pub fan_rpm: Option<u32>,
    pub fan_percent: Option<u8>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    pub gtt_used_bytes: Option<u64>,
    pub gtt_total_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Temperature {
    pub label: String,
    pub celsius: f32,
    pub critical: Option<f32>,
}

/// Values accepted by `power_dpm_force_performance_level`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceLevel {
    Auto,
    Low,
    High,
    Manual,
    ProfileStandard,
    ProfileMinSclk,
    ProfileMinMclk,
    ProfilePeak,
}

impl PerformanceLevel {
    pub const ALL: [Self; 8] = [
        Self::Auto,
        Self::Low,
        Self::High,
        Self::Manual,
        Self::ProfileStandard,
        Self::ProfileMinSclk,
        Self::ProfileMinMclk,
        Self::ProfilePeak,
    ];

    pub fn as_sysfs(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Low => "low",
            Self::High => "high",
            Self::Manual => "manual",
            Self::ProfileStandard => "profile_standard",
            Self::ProfileMinSclk => "profile_min_sclk",
            Self::ProfileMinMclk => "profile_min_mclk",
            Self::ProfilePeak => "profile_peak",
        }
    }

    pub fn from_sysfs(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.as_sysfs() == s)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerProfile {
    pub index: u32,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpmLevel {
    pub index: u32,
    pub mhz: u32,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockDomain {
    Sclk,
    Mclk,
    Fclk,
    Socclk,
}

impl ClockDomain {
    fn file(self) -> &'static str {
        match self {
            Self::Sclk => "pp_dpm_sclk",
            Self::Mclk => "pp_dpm_mclk",
            Self::Fclk => "pp_dpm_fclk",
            Self::Socclk => "pp_dpm_socclk",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerCap {
    pub current_watts: f32,
    pub min_watts: Option<f32>,
    pub max_watts: Option<f32>,
    pub default_watts: Option<f32>,
}

/// What this GPU/driver combination exposes. The UI hides everything else.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuCapabilities {
    pub performance_level: bool,
    pub power_profiles: bool,
    /// `pp_od_clk_voltage` exists, i.e. overdrive is enabled via `amdgpu.ppfeaturemask`.
    pub overdrive: bool,
    pub power_cap: bool,
    pub fan_control: bool,
}

/// Parsed `pp_od_clk_voltage`. The format differs between generations, so it
/// is kept generic: named sections of indexed values plus the allowed ranges.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OdTable {
    pub sections: Vec<OdSection>,
    pub ranges: Vec<OdRange>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OdSection {
    /// Section name without the `OD_` prefix, e.g. `SCLK`, `MCLK`, `VDDGFX_OFFSET`.
    pub name: String,
    pub entries: Vec<OdEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OdEntry {
    pub index: Option<u32>,
    pub values: Vec<OdValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OdValue {
    pub value: i64,
    /// Lower-cased unit, e.g. `mhz` or `mv`.
    pub unit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OdRange {
    pub name: String,
    pub min: OdValue,
    pub max: OdValue,
}

impl OdTable {
    pub fn section(&self, name: &str) -> Option<&OdSection> {
        self.sections.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    pub fn range(&self, name: &str) -> Option<&OdRange> {
        self.ranges.iter().find(|r| r.name.eq_ignore_ascii_case(name))
    }
}

impl Gpu {
    /// Finds every GPU driven by `amdgpu`.
    pub fn discover() -> Vec<Gpu> {
        let Ok(entries) = fs::read_dir("/sys/class/drm") else { return Vec::new() };
        let mut gpus: Vec<Gpu> = entries
            .flatten()
            .filter_map(|e| {
                let id = e.file_name().to_string_lossy().into_owned();
                // Skip connectors such as `card1-eDP-1` and render nodes.
                let is_card = id.strip_prefix("card").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
                if !is_card {
                    return None;
                }
                let device = e.path().join("device");
                let driver = fs::read_link(device.join("driver")).ok()?;
                if driver.file_name()? != "amdgpu" {
                    return None;
                }
                let device = fs::canonicalize(&device).ok()?;
                let hwmon = sysfs::device_hwmon(&device);
                Some(Gpu { id, device, hwmon })
            })
            .collect();
        gpus.sort_by(|a, b| a.id.cmp(&b.id));
        gpus
    }

    /// The GPU game profiles apply to: the first discrete AMD GPU, else the integrated one.
    pub fn primary() -> Option<Gpu> {
        let gpus = Self::discover();
        gpus.iter().find(|g| !g.info().integrated).cloned().or_else(|| gpus.into_iter().next())
    }

    pub fn by_id(id: &str) -> Result<Gpu> {
        Self::discover()
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| Error::Unsupported(format!("no amdgpu device named {id}")))
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    fn dev(&self, attr: &str) -> PathBuf {
        self.device.join(attr)
    }

    fn hw(&self, attr: &str) -> Option<PathBuf> {
        self.hwmon.as_ref().map(|h| h.join(attr))
    }

    fn hw_opt<T: std::str::FromStr>(&self, attr: &str) -> Option<T> {
        self.hw(attr).and_then(read_opt)
    }

    pub fn info(&self) -> GpuInfo {
        let vendor_id = read_string(self.dev("vendor")).unwrap_or_default();
        let device_id = read_string(self.dev("device")).unwrap_or_default();
        let vram_total_bytes = read_opt(self.dev("mem_info_vram_total"));
        let name = read_string(self.dev("product_name"))
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| pci_device_name(&vendor_id, &device_id))
            .unwrap_or_else(|| format!("AMD GPU {device_id}"));
        GpuInfo {
            id: self.id.clone(),
            name,
            pci_slot: self.device.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            vendor_id: vendor_id.clone(),
            device_id,
            revision: read_string(self.dev("revision")).ok(),
            vbios: read_string(self.dev("vbios_version")).ok(),
            vram_total_bytes,
            // APUs carve out at most a few GiB; discrete AMD cards with
            // under 2 GiB are long out of support by this driver.
            integrated: vram_total_bytes.is_some_and(|v: u64| v < 2 << 30) && vendor_id == AMD_VENDOR_ID,
        }
    }

    pub fn capabilities(&self) -> GpuCapabilities {
        GpuCapabilities {
            performance_level: self.dev("power_dpm_force_performance_level").exists(),
            power_profiles: self.dev("pp_power_profile_mode").exists(),
            overdrive: self.dev("pp_od_clk_voltage").exists(),
            power_cap: self.hw("power1_cap").is_some_and(|p| p.exists()),
            fan_control: self.hw("pwm1_enable").is_some_and(|p| p.exists()),
        }
    }

    pub fn metrics(&self) -> GpuMetrics {
        let power_uw: Option<u64> = self.hw_opt("power1_average").or_else(|| self.hw_opt("power1_input"));
        let fan_percent = self
            .hw_opt::<u32>("pwm1")
            .zip(self.hw_opt::<u32>("pwm1_max").or(Some(255)))
            .map(|(v, max)| ((v * 100) / max.max(1)).min(100) as u8);

        GpuMetrics {
            busy_percent: read_opt(self.dev("gpu_busy_percent")),
            mem_busy_percent: read_opt(self.dev("mem_busy_percent")),
            sclk_mhz: self
                .hw_opt::<u64>("freq1_input")
                .map(|hz| (hz / 1_000_000) as u32)
                .or_else(|| self.active_dpm_mhz(ClockDomain::Sclk)),
            mclk_mhz: self
                .hw_opt::<u64>("freq2_input")
                .map(|hz| (hz / 1_000_000) as u32)
                .or_else(|| self.active_dpm_mhz(ClockDomain::Mclk)),
            temperatures: self.temperatures(),
            power_watts: power_uw.map(|uw| uw as f32 / 1_000_000.0),
            vddgfx_mv: self.hw_opt("in0_input"),
            fan_rpm: self.hw_opt("fan1_input"),
            fan_percent,
            vram_used_bytes: read_opt(self.dev("mem_info_vram_used")),
            vram_total_bytes: read_opt(self.dev("mem_info_vram_total")),
            gtt_used_bytes: read_opt(self.dev("mem_info_gtt_used")),
            gtt_total_bytes: read_opt(self.dev("mem_info_gtt_total")),
        }
    }

    fn temperatures(&self) -> Vec<Temperature> {
        (1..=4)
            .filter_map(|i| {
                let millideg: i64 = self.hw_opt(&format!("temp{i}_input"))?;
                let label = self
                    .hw(&format!("temp{i}_label"))
                    .and_then(|p| read_string(p).ok())
                    .unwrap_or_else(|| format!("temp{i}"));
                let critical = self.hw_opt::<i64>(&format!("temp{i}_crit")).map(|c| c as f32 / 1000.0);
                Some(Temperature { label, celsius: millideg as f32 / 1000.0, critical })
            })
            .collect()
    }

    fn active_dpm_mhz(&self, domain: ClockDomain) -> Option<u32> {
        self.dpm_levels(domain).ok()?.into_iter().find(|l| l.active).map(|l| l.mhz)
    }

    pub fn dpm_levels(&self, domain: ClockDomain) -> Result<Vec<DpmLevel>> {
        Ok(parse_dpm_levels(&read_string(self.dev(domain.file()))?))
    }

    // ---- performance level -------------------------------------------------

    pub fn performance_level(&self) -> Result<PerformanceLevel> {
        let path = self.dev("power_dpm_force_performance_level");
        let raw = read_string(&path)?;
        PerformanceLevel::from_sysfs(&raw).ok_or(Error::Parse { path, value: raw })
    }

    pub fn set_performance_level(&self, level: PerformanceLevel) -> Result<()> {
        sysfs::write(self.dev("power_dpm_force_performance_level"), level.as_sysfs())
    }

    // ---- power profiles ----------------------------------------------------

    pub fn power_profiles(&self) -> Result<Vec<PowerProfile>> {
        Ok(parse_power_profiles(&read_string(self.dev("pp_power_profile_mode"))?))
    }

    /// Selects a built-in profile. `CUSTOM` needs extra parameters and is rejected.
    pub fn set_power_profile(&self, index: u32) -> Result<()> {
        let profiles = self.power_profiles()?;
        let profile = profiles
            .iter()
            .find(|p| p.index == index)
            .ok_or_else(|| Error::InvalidValue(format!("no power profile {index}")))?;
        if profile.name == "CUSTOM" {
            return Err(Error::InvalidValue("CUSTOM profile needs parameters".into()));
        }
        // The driver only honours profile changes in manual mode on most ASICs.
        if self.performance_level()? != PerformanceLevel::Manual {
            self.set_performance_level(PerformanceLevel::Manual)?;
        }
        sysfs::write(self.dev("pp_power_profile_mode"), index.to_string())
    }

    // ---- overdrive ---------------------------------------------------------

    pub fn od_table(&self) -> Result<OdTable> {
        Ok(parse_od_table(&read_string(self.dev("pp_od_clk_voltage"))?))
    }

    /// Writes raw overdrive commands (e.g. `s 1 2500`) and commits them.
    /// Values are checked against `OD_RANGE` before anything is written.
    pub fn apply_od(&self, commands: &[OdCommand]) -> Result<()> {
        let table = self.od_table()?;
        for cmd in commands {
            cmd.validate(&table)?;
        }
        if self.performance_level()? != PerformanceLevel::Manual {
            self.set_performance_level(PerformanceLevel::Manual)?;
        }
        let path = self.dev("pp_od_clk_voltage");
        for cmd in commands {
            sysfs::write(&path, cmd.to_sysfs())?;
        }
        sysfs::write(&path, "c")
    }

    /// Restores the driver's default overdrive table.
    pub fn reset_od(&self) -> Result<()> {
        let path = self.dev("pp_od_clk_voltage");
        sysfs::write(&path, "r")?;
        sysfs::write(&path, "c")
    }

    // ---- power cap ---------------------------------------------------------

    pub fn power_cap(&self) -> Option<PowerCap> {
        let to_w = |uw: u64| uw as f32 / 1_000_000.0;
        Some(PowerCap {
            current_watts: to_w(self.hw_opt("power1_cap")?),
            min_watts: self.hw_opt("power1_cap_min").map(to_w),
            max_watts: self.hw_opt("power1_cap_max").map(to_w),
            default_watts: self.hw_opt("power1_cap_default").map(to_w),
        })
    }

    pub fn set_power_cap(&self, watts: f32) -> Result<()> {
        let cap = self.power_cap().ok_or_else(|| Error::Unsupported("power cap".into()))?;
        let (min, max) = (cap.min_watts.unwrap_or(0.0), cap.max_watts.unwrap_or(f32::MAX));
        if !(min..=max).contains(&watts) {
            return Err(Error::InvalidValue(format!("{watts} W is outside {min}-{max} W")));
        }
        let path = self.hw("power1_cap").expect("checked by power_cap()");
        sysfs::write(path, ((watts * 1_000_000.0) as u64).to_string())
    }

    pub fn device_path(&self) -> &Path {
        &self.device
    }
}

/// A single overdrive edit. Only the commands that are common across
/// generations are modelled; anything else goes through the raw table.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OdCommand {
    /// `s <index> <mhz>`: core clock. Index 0 is the minimum, 1 the maximum on RDNA/APUs.
    Sclk { index: u32, mhz: u32 },
    /// `m <index> <mhz>`: memory clock.
    Mclk { index: u32, mhz: u32 },
    /// `vo <mv>`: core voltage offset (RDNA2+).
    VoltageOffset { mv: i32 },
}

impl OdCommand {
    fn to_sysfs(&self) -> String {
        match self {
            Self::Sclk { index, mhz } => format!("s {index} {mhz}"),
            Self::Mclk { index, mhz } => format!("m {index} {mhz}"),
            Self::VoltageOffset { mv } => format!("vo {mv}"),
        }
    }

    pub fn validate(&self, table: &OdTable) -> Result<()> {
        let (range_name, value) = match self {
            Self::Sclk { mhz, .. } => ("SCLK", i64::from(*mhz)),
            Self::Mclk { mhz, .. } => ("MCLK", i64::from(*mhz)),
            Self::VoltageOffset { mv } => ("VDDGFX_OFFSET", i64::from(*mv)),
        };
        let range = table
            .range(range_name)
            .ok_or_else(|| Error::Unsupported(format!("{range_name} overdrive is not exposed by this GPU")))?;
        if !(range.min.value..=range.max.value).contains(&value) {
            return Err(Error::InvalidValue(format!(
                "{range_name} {value} is outside {}..{}",
                range.min.value, range.max.value
            )));
        }
        Ok(())
    }
}

// ---- parsers ---------------------------------------------------------------

/// Parses `pp_dpm_*` files: `0: 800Mhz\n1: 1600Mhz *`.
pub fn parse_dpm_levels(raw: &str) -> Vec<DpmLevel> {
    raw.lines()
        .filter_map(|line| {
            let (idx, rest) = line.split_once(':')?;
            let index = idx.trim().parse().ok()?;
            let mhz = parse_value(rest.split_whitespace().next()?)?.value as u32;
            Some(DpmLevel { index, mhz, active: rest.contains('*') })
        })
        .collect()
}

/// Parses `pp_power_profile_mode`, whose layout varies per SMU generation.
/// Every generation lists `<index> <NAME>` pairs with `*` marking the active one.
pub fn parse_power_profiles(raw: &str) -> Vec<PowerProfile> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    let mut profiles: Vec<PowerProfile> = Vec::new();
    for (i, pair) in tokens.windows(2).enumerate() {
        let Ok(index) = pair[0].parse::<u32>() else { continue };
        let name_tok = pair[1].trim_end_matches(':');
        let starred = name_tok.ends_with('*')
            || tokens.get(i + 2).is_some_and(|t| t.trim_end_matches(':') == "*");
        let name = name_tok.trim_end_matches('*');
        let is_name = name.len() > 2
            && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && name.chars().any(|c| c.is_ascii_uppercase());
        if is_name && !profiles.iter().any(|p| p.index == index) {
            profiles.push(PowerProfile { index, name: name.to_owned(), active: starred });
        }
    }
    profiles
}

/// Parses `pp_od_clk_voltage`.
pub fn parse_od_table(raw: &str) -> OdTable {
    let mut table = OdTable::default();
    let mut in_range = false;
    for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(header) = line.strip_suffix(':').filter(|h| h.starts_with("OD_")) {
            in_range = header == "OD_RANGE";
            if !in_range {
                table.sections.push(OdSection {
                    name: header.trim_start_matches("OD_").to_owned(),
                    entries: Vec::new(),
                });
            }
            continue;
        }
        if in_range {
            // `SCLK:     800Mhz       2799Mhz`
            let Some((name, rest)) = line.split_once(':') else { continue };
            let vals: Vec<OdValue> = rest.split_whitespace().filter_map(parse_value).collect();
            if let [min, max, ..] = vals.as_slice() {
                table.ranges.push(OdRange { name: name.trim().to_owned(), min: min.clone(), max: max.clone() });
            }
        } else if let Some(section) = table.sections.last_mut() {
            // `1: 2799Mhz`, `0: 800Mhz 700mV`, or a bare `0mV`.
            let (index, rest) = match line.split_once(':') {
                Some((i, r)) => (i.trim().parse().ok(), r),
                None => (None, line),
            };
            let values: Vec<OdValue> = rest.split_whitespace().filter_map(parse_value).collect();
            if !values.is_empty() {
                section.entries.push(OdEntry { index, values });
            }
        }
    }
    table
}

/// Parses `800Mhz`, `-450mv`, `0mV`, `1250MHz` into a number and unit.
fn parse_value(token: &str) -> Option<OdValue> {
    let split = token.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap_or(token.len());
    let (num, unit) = token.split_at(split);
    Some(OdValue { value: num.parse().ok()?, unit: unit.trim_end_matches('*').to_ascii_lowercase() })
}

/// Looks up a device name in the system `pci.ids` database.
fn pci_device_name(vendor_id: &str, device_id: &str) -> Option<String> {
    let vendor = vendor_id.trim_start_matches("0x");
    let device = device_id.trim_start_matches("0x");
    let db = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids", "/usr/share/pci.ids"]
        .iter()
        .find_map(|p| fs::read_to_string(p).ok())?;
    let mut in_vendor = false;
    for line in db.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            in_vendor = line.starts_with(vendor);
        } else if in_vendor && !line.starts_with("\t\t")
            && let Some(name) = line[1..].strip_prefix(device) {
                return Some(name.trim().to_owned());
            }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpm_levels() {
        let lv = parse_dpm_levels("0: 800Mhz\n1: 1600Mhz *\n2: 2799Mhz\n");
        assert_eq!(lv.len(), 3);
        assert!(lv[1].active);
        assert_eq!(lv[2].mhz, 2799);
    }

    #[test]
    fn power_profiles_apu() {
        let raw = " 0       BOOTUP_DEFAULT\n 1       3D_FULL_SCREEN*\n 2         POWER_SAVING\n 6               CUSTOM\n";
        let p = parse_power_profiles(raw);
        assert_eq!(p.len(), 4);
        assert_eq!(p[1].name, "3D_FULL_SCREEN");
        assert!(p[1].active);
        assert!(!p[0].active);
    }

    #[test]
    fn power_profiles_navi() {
        let raw = "PROFILE_INDEX(NAME) CLOCK_TYPE(NAME) FPS MinFreqType\n \
                   0 BOOTUP_DEFAULT :\n                  0(       GFXCLK)       0       5       1       0\n \
                   1 3D_FULL_SCREEN*:\n                  0(       GFXCLK)       0       5       1       0\n";
        let p = parse_power_profiles(raw);
        assert_eq!(p.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["BOOTUP_DEFAULT", "3D_FULL_SCREEN"]);
        assert!(p[1].active);
    }

    #[test]
    fn power_profiles_polaris() {
        let raw = "NUM        MODE_NAME     SCLK_UP_HYST\n  0   BOOTUP_DEFAULT:        -\n  1 3D_FULL_SCREEN *:       0\n";
        let p = parse_power_profiles(raw);
        assert!(p[1].active && !p[0].active);
    }

    #[test]
    fn od_table_apu() {
        let t = parse_od_table("OD_SCLK:\n0:        800Mhz\n1:       2799Mhz\nOD_RANGE:\nSCLK:     800Mhz       2799Mhz\n");
        assert_eq!(t.section("SCLK").unwrap().entries.len(), 2);
        let r = t.range("SCLK").unwrap();
        assert_eq!((r.min.value, r.max.value), (800, 2799));
    }

    #[test]
    fn od_table_rdna3() {
        let raw = "OD_SCLK:\n0: 500Mhz\n1: 2900Mhz\nOD_MCLK:\n0: 97Mhz\n1: 1250MHz\nOD_VDDGFX_OFFSET:\n0mV\n\
                   OD_RANGE:\nSCLK:     500Mhz       3150Mhz\nMCLK:      97Mhz       1500Mhz\nVDDGFX_OFFSET:    -450mv  0mv\n";
        let t = parse_od_table(raw);
        assert_eq!(t.sections.len(), 3);
        assert_eq!(t.section("VDDGFX_OFFSET").unwrap().entries[0].values[0].unit, "mv");
        assert_eq!(t.range("VDDGFX_OFFSET").unwrap().min.value, -450);
        assert!(OdCommand::VoltageOffset { mv: -500 }.validate(&t).is_err());
        assert!(OdCommand::Sclk { index: 1, mhz: 3000 }.validate(&t).is_ok());
    }
}
