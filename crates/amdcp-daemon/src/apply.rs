//! Applies configuration sections to the hardware. All functions here are
//! blocking (sysfs writes, spawning ryzenadj) and run on the blocking pool.

use amdcp_core::cpu;
use amdcp_core::gpu::{Gpu, OdCommand, PerformanceLevel};
use amdcp_core::model::{CpuConfig, GpuConfig};
use amdcp_core::ryzenadj::{RyzenAdj, RyzenAdjInfo, RyzenAdjLimits};
use amdcp_core::sysfs::parse_cpu_list;

/// Collects every failure instead of stopping at the first one, so a single
/// unsupported knob does not prevent the rest from being applied.
#[derive(Debug, Default)]
pub struct Report(Vec<String>);

impl Report {
    fn check(&mut self, what: &str, result: amdcp_core::Result<()>) {
        if let Err(e) = result {
            tracing::warn!("{what}: {e}");
            self.0.push(format!("{what}: {e}"));
        }
    }

    pub fn into_result(self) -> Result<(), String> {
        if self.0.is_empty() { Ok(()) } else { Err(self.0.join("\n")) }
    }
}

pub fn cpu(cfg: &CpuConfig) -> Report {
    let mut r = Report::default();
    // Switching the amd-pstate mode re-initialises the driver, so it goes first.
    if let Some(mode) = &cfg.pstate_mode
        && cpu::info().pstate_mode.as_deref() != Some(mode) {
            r.check("amd-pstate mode", cpu::set_pstate_mode(mode));
        }
    if let Some(offline) = &cfg.offline_cpus {
        r.check("cpu hotplug", set_offline_cpus(offline));
    }
    if let Some(g) = &cfg.governor {
        r.check("governor", cpu::set_governor(g));
    }
    if let Some(e) = &cfg.epp {
        r.check("EPP", cpu::set_epp(e));
    }
    if let Some(b) = cfg.boost {
        r.check("boost", cpu::set_boost(b));
    }
    if cfg.min_mhz.is_some() || cfg.max_mhz.is_some() {
        r.check("frequency limits", cpu::set_freq_limits(cfg.min_mhz, cfg.max_mhz));
    }
    r
}

fn set_offline_cpus(offline: &[u32]) -> amdcp_core::Result<()> {
    let present = amdcp_core::sysfs::read_string("/sys/devices/system/cpu/present").map(|s| parse_cpu_list(&s))?;
    if present.iter().all(|c| offline.contains(c)) {
        return Err(amdcp_core::Error::InvalidValue("at least one CPU must stay online".into()));
    }
    for c in present.into_iter().filter(|&c| c != 0) {
        cpu::set_online(c, !offline.contains(&c))?;
    }
    Ok(())
}

/// Restores what the kernel would choose: boost on, full frequency range, all CPUs online.
/// Governor/EPP are left alone because power-profiles-daemon owns them.
pub fn cpu_reset() -> Report {
    let info = cpu::info();
    // amd-pstate boots with the minimum at the lowest *efficient* frequency, not the hardware minimum.
    let default_min = amdcp_core::sysfs::read_opt::<u32>("/sys/devices/system/cpu/cpu0/cpufreq/amd_pstate_lowest_nonlinear_freq")
        .map(|khz| khz / 1000)
        .or(info.hw_min_mhz);
    cpu(&CpuConfig {
        boost: cpu::capabilities().boost.then_some(true),
        offline_cpus: Some(Vec::new()),
        min_mhz: default_min,
        max_mhz: info.hw_max_mhz,
        ..Default::default()
    })
}

pub fn validate_gpu(cfg: &GpuConfig) -> Result<(), String> {
    let needs_manual = cfg.has_overdrive() || cfg.power_profile.is_some();
    if needs_manual && cfg.performance_level.is_some_and(|l| l != PerformanceLevel::Manual) {
        return Err("overdrive and power profiles need the `manual` performance level".into());
    }
    Ok(())
}

fn od_commands(cfg: &GpuConfig) -> Vec<OdCommand> {
    let mut cmds = Vec::new();
    if let Some(mhz) = cfg.sclk_min_mhz {
        cmds.push(OdCommand::Sclk { index: 0, mhz });
    }
    if let Some(mhz) = cfg.sclk_max_mhz {
        cmds.push(OdCommand::Sclk { index: 1, mhz });
    }
    if let Some(mhz) = cfg.mclk_max_mhz {
        cmds.push(OdCommand::Mclk { index: 1, mhz });
    }
    if let Some(mv) = cfg.voltage_offset_mv {
        cmds.push(OdCommand::VoltageOffset { mv });
    }
    cmds
}

/// Checks values against the ranges this GPU reports, for backends (LACT)
/// that would otherwise only fail deep inside another daemon.
pub fn validate_gpu_hardware(gpu: &Gpu, cfg: &GpuConfig) -> Result<(), String> {
    if cfg.has_overdrive() {
        let table = gpu.od_table().map_err(|e| format!("overdrive: {e}"))?;
        for cmd in od_commands(cfg) {
            cmd.validate(&table).map_err(|e| format!("overdrive: {e}"))?;
        }
        if let (Some(min), Some(max)) = (cfg.sclk_min_mhz, cfg.sclk_max_mhz)
            && min > max
        {
            return Err(format!("overdrive: minimum core clock {min} MHz is above the maximum {max} MHz"));
        }
    }
    if let Some(w) = cfg.power_cap_watts {
        let cap = gpu.power_cap().ok_or("power cap: not supported by this GPU")?;
        let (min, max) = (cap.min_watts.unwrap_or(0.0), cap.max_watts.unwrap_or(f32::MAX));
        if !(min..=max).contains(&w) {
            return Err(format!("power cap: {w} W is outside {min}-{max} W"));
        }
    }
    if let Some(p) = cfg.power_profile
        && !gpu.power_profiles().unwrap_or_default().iter().any(|x| x.index == p)
    {
        return Err(format!("power profile: no profile {p}"));
    }
    Ok(())
}

pub fn gpu(gpu: &Gpu, cfg: &GpuConfig) -> Report {
    let mut r = Report::default();
    if let Some(w) = cfg.power_cap_watts {
        r.check("power cap", gpu.set_power_cap(w));
    }
    if cfg.has_overdrive() {
        r.check("overdrive", gpu.apply_od(&od_commands(cfg)));
    }
    if let Some(p) = cfg.power_profile {
        r.check("power profile", gpu.set_power_profile(p));
    }
    if let Some(level) = cfg.performance_level
        && gpu.performance_level().ok() != Some(level) {
            r.check("performance level", gpu.set_performance_level(level));
        }
    r
}

pub fn gpu_reset(gpu: &Gpu) -> Report {
    let mut r = Report::default();
    let caps = gpu.capabilities();
    if caps.overdrive {
        // The driver only accepts OD writes in manual mode.
        r.check("performance level", gpu.set_performance_level(PerformanceLevel::Manual));
        r.check("overdrive reset", gpu.reset_od());
    }
    if let Some(default) = gpu.power_cap().and_then(|c| c.default_watts) {
        r.check("power cap", gpu.set_power_cap(default));
    }
    if caps.performance_level {
        r.check("performance level", gpu.set_performance_level(PerformanceLevel::Auto));
    }
    r
}

pub fn ryzenadj(tool: &RyzenAdj, limits: &RyzenAdjLimits) -> Report {
    let mut r = Report::default();
    r.check("ryzenadj", tool.apply(limits));
    r
}

/// Limits to restore on reset, taken from what the firmware set before we touched anything.
pub fn ryzenadj_defaults(info: &RyzenAdjInfo) -> RyzenAdjLimits {
    RyzenAdjLimits {
        stapm_watts: info.stapm.limit,
        fast_watts: info.fast.limit,
        slow_watts: info.slow.limit,
        tctl_celsius: info.tctl.limit.map(|t| t.round() as u32),
        apu_skin_celsius: info.apu_skin.limit.map(|t| t.round() as u32),
    }
}
