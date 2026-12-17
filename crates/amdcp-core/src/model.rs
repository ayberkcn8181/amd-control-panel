//! Types shared by the daemon and the GUI: the persisted configuration and
//! the JSON snapshots exchanged over D-Bus.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cpu::{self, CpuCapabilities, CpuInfo, CpuMetrics, CpuSampler, CpuSettings};
use crate::gpu::{ClockDomain, DpmLevel, Gpu, GpuCapabilities, GpuInfo, GpuMetrics, OdTable, PerformanceLevel, PowerCap, PowerProfile};
use crate::ryzenadj::{RyzenAdjInfo, RyzenAdjLimits};

pub const DBUS_NAME: &str = "io.github.amdcp.Daemon";
pub const DBUS_PATH: &str = "/io/github/amdcp/Daemon";
pub const DBUS_INTERFACE: &str = "io.github.amdcp.Daemon1";
pub const POLKIT_ACTION: &str = "io.github.amdcp.apply";

// ---- configuration -------------------------------------------------------------

/// Persisted settings (`/etc/amdcp/config.toml`). Every `None` field means
/// "not managed": the daemon never touches it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_true")]
    pub apply_on_boot: bool,
    #[serde(default)]
    pub cpu: CpuConfig,
    /// Keyed by PCI slot (`0000:65:00.0`), which, unlike `cardN`, is stable across boots.
    #[serde(default)]
    pub gpus: BTreeMap<String, GpuConfig>,
    #[serde(default)]
    pub ryzenadj: RyzenAdjConfig,
    #[serde(default)]
    pub integrations: IntegrationsConfig,
    #[serde(default)]
    pub games: GamesConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            apply_on_boot: true,
            cpu: Default::default(),
            gpus: Default::default(),
            ryzenadj: Default::default(),
            integrations: Default::default(),
            games: Default::default(),
        }
    }
}

// ---- per-game profiles ---------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GamesConfig {
    /// Master switch for applying game profiles.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Keyed by game id, e.g. `steam:413150`, `lutris:grand-theft-auto-vi`, `custom:mygame`.
    #[serde(default)]
    pub profiles: BTreeMap<String, GameProfile>,
}

impl Default for GamesConfig {
    fn default() -> Self {
        Self { enabled: true, profiles: BTreeMap::new() }
    }
}

/// Settings applied while a game runs; every `None` leaves that setting alone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, rename = "match")]
    pub matcher: GameMatch,
    /// power-profiles-daemon profile (`power-saver`, `balanced`, `performance`).
    pub power_profile: Option<String>,
    #[serde(default)]
    pub cpu: GameCpu,
    /// Applied to the primary AMD GPU (the discrete one if present).
    pub gpu: Option<GpuConfig>,
    pub ryzenadj: Option<RyzenAdjLimits>,
}

/// How a running game is recognised among processes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameMatch {
    /// Matches processes whose environment has `SteamAppId=<id>` (native and Proton).
    pub steam_app_id: Option<u32>,
    /// Matches processes whose executable or arguments live below this directory.
    pub install_dir: Option<String>,
    /// Matches `comm`/executable names, case-insensitive (e.g. `game.exe`).
    #[serde(default)]
    pub process_names: Vec<String>,
}

impl GameMatch {
    pub fn is_empty(&self) -> bool {
        self.steam_app_id.is_none() && self.install_dir.as_deref().is_none_or(str::is_empty) && self.process_names.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameCpu {
    pub boost: Option<bool>,
    pub epp: Option<String>,
    pub max_mhz: Option<u32>,
}

impl GameCpu {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The game whose profile is currently applied.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveGame {
    pub id: String,
    pub name: String,
    pub pid: i32,
    pub since_ms: u64,
    /// Settings that could not be applied, as readable messages.
    pub errors: Vec<String>,
}

/// One entry of the scanned game library (built by the GUI, which can read $HOME).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameEntry {
    pub id: String,
    pub name: String,
    /// `steam`, `lutris`, `heroic`, `custom`.
    pub source: String,
    pub install_dir: Option<String>,
    pub steam_app_id: Option<u32>,
    /// Local cover image path, if any.
    pub cover: Option<String>,
}

/// Which component writes GPU settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackend {
    /// LACT when its daemon is reachable, otherwise native.
    #[default]
    Auto,
    /// amdcp writes sysfs itself.
    Native,
    /// Settings go through LACT's API and are stored in LACT's config.
    Lact,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IntegrationsConfig {
    #[serde(default)]
    pub gpu_backend: GpuBackend,
}

/// How amdcp relates to another tool that manages the same hardware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationStatus {
    /// amdcp sends its changes through this tool.
    Delegated,
    /// Both run without touching the same settings.
    Coexisting,
    /// The tool writes settings amdcp also writes; one will override the other.
    Conflict,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrationInfo {
    /// Stable id used for translations, e.g. `lact`, `ppd`.
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    /// Hardware areas the tool manages: `gpu`, `cpu`, `tdp`, `profile`, `fan`.
    pub areas: Vec<String>,
    pub status: IntegrationStatus,
    /// Short machine-readable reason, translated by the UI (e.g. `no_config`, `has_config`).
    pub reason: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuConfig {
    pub pstate_mode: Option<String>,
    pub governor: Option<String>,
    /// Only set in "advanced" mode: power-profiles-daemon owns EPP otherwise.
    pub epp: Option<String>,
    pub boost: Option<bool>,
    pub min_mhz: Option<u32>,
    pub max_mhz: Option<u32>,
    pub offline_cpus: Option<Vec<u32>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuConfig {
    pub performance_level: Option<PerformanceLevel>,
    pub power_profile: Option<u32>,
    pub sclk_min_mhz: Option<u32>,
    pub sclk_max_mhz: Option<u32>,
    pub mclk_max_mhz: Option<u32>,
    pub voltage_offset_mv: Option<i32>,
    pub power_cap_watts: Option<f32>,
}

impl GpuConfig {
    pub fn has_overdrive(&self) -> bool {
        self.sclk_min_mhz.is_some() || self.sclk_max_mhz.is_some() || self.mclk_max_mhz.is_some() || self.voltage_offset_mv.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RyzenAdjConfig {
    #[serde(flatten)]
    pub limits: RyzenAdjLimits,
    /// Re-apply interval in seconds, because firmware tends to restore its own limits.
    pub reapply_secs: Option<u32>,
}

// ---- snapshots -----------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemInfo {
    pub daemon_version: Option<String>,
    pub cpu: CpuInfo,
    pub cpu_caps: CpuCapabilities,
    pub gpus: Vec<GpuSystem>,
    pub ryzenadj: RyzenAdjStatus,
    pub ppd: Option<PpdStatus>,
    /// Services that write the same settings as amdcp (subset of `integrations`).
    pub conflicts: Vec<String>,
    pub integrations: Vec<IntegrationInfo>,
    /// GPU backend actually in use after resolving `auto`.
    pub gpu_backend: GpuBackend,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuSystem {
    pub info: GpuInfo,
    pub caps: GpuCapabilities,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RyzenAdjStatus {
    pub installed: bool,
    pub working: bool,
    /// The SMU accepts limits but its metrics table cannot be read (common on newer APUs),
    /// so current limits and live values are unknown.
    pub readback: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PpdStatus {
    pub active_profile: String,
    pub profiles: Vec<String>,
    pub degraded: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetricsSnapshot {
    pub timestamp_ms: u64,
    pub cpu: CpuMetrics,
    pub gpus: Vec<GpuMetricsEntry>,
    pub ryzenadj: Option<RyzenAdjInfo>,
    pub active_game: Option<ActiveGame>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuMetricsEntry {
    pub id: String,
    pub metrics: GpuMetrics,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateSnapshot {
    pub cpu: CpuSettings,
    pub gpus: Vec<GpuState>,
    pub ryzenadj: Option<RyzenAdjInfo>,
    /// Limits read at daemon start-up, before any config was applied.
    pub ryzenadj_defaults: Option<RyzenAdjInfo>,
    pub ppd: Option<PpdStatus>,
    pub config: Config,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuState {
    pub id: String,
    pub pci_slot: String,
    pub performance_level: Option<PerformanceLevel>,
    pub power_profiles: Vec<PowerProfile>,
    pub od: Option<OdTable>,
    pub power_cap: Option<PowerCap>,
    pub sclk_levels: Vec<DpmLevel>,
    pub mclk_levels: Vec<DpmLevel>,
}

// ---- local builders (no root needed) -----------------------------------------

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Hardware description without daemon-only parts (ryzenadj, PPD).
pub fn local_system_info() -> SystemInfo {
    SystemInfo {
        daemon_version: None,
        cpu: cpu::info(),
        cpu_caps: cpu::capabilities(),
        gpus: Gpu::discover().iter().map(|g| GpuSystem { info: g.info(), caps: g.capabilities() }).collect(),
        ryzenadj: RyzenAdjStatus::default(),
        ppd: None,
        conflicts: Vec::new(),
        integrations: Vec::new(),
        gpu_backend: GpuBackend::Native,
    }
}

pub fn gpu_state(gpu: &Gpu) -> GpuState {
    GpuState {
        id: gpu.id().to_owned(),
        pci_slot: gpu.info().pci_slot,
        performance_level: gpu.performance_level().ok(),
        power_profiles: gpu.power_profiles().unwrap_or_default(),
        od: gpu.od_table().ok(),
        power_cap: gpu.power_cap(),
        sclk_levels: gpu.dpm_levels(ClockDomain::Sclk).unwrap_or_default(),
        mclk_levels: gpu.dpm_levels(ClockDomain::Mclk).unwrap_or_default(),
    }
}

pub fn local_state(config: Config) -> StateSnapshot {
    StateSnapshot {
        cpu: cpu::settings(),
        gpus: Gpu::discover().iter().map(gpu_state).collect(),
        ryzenadj: None,
        ryzenadj_defaults: None,
        ppd: None,
        config,
    }
}

/// Collects CPU and GPU metrics; keeps the deltas needed for usage and power.
pub struct MetricsSampler {
    cpu: CpuSampler,
    gpus: Vec<Gpu>,
}

impl Default for MetricsSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl MetricsSampler {
    pub fn new() -> Self {
        Self { cpu: CpuSampler::new(), gpus: Gpu::discover() }
    }

    pub fn sample(&mut self) -> MetricsSnapshot {
        MetricsSnapshot {
            timestamp_ms: now_ms(),
            cpu: self.cpu.sample(),
            gpus: self.gpus.iter().map(|g| GpuMetricsEntry { id: g.id().to_owned(), metrics: g.metrics() }).collect(),
            ryzenadj: None,
            active_game: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_defaults() {
        let c: Config = serde_json::from_str("{}").unwrap();
        assert!(c.apply_on_boot);
        assert!(c.cpu.governor.is_none());
    }
}
