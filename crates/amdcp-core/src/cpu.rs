//! AMD Ryzen CPU support through cpufreq (`amd-pstate`/`acpi-cpufreq`),
//! `k10temp` and the RAPL powercap interface.
//!
//! Reference: <https://docs.kernel.org/admin-guide/pm/amd-pstate.html>

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::sysfs::{self, parse_cpu_list, read_opt, read_string};
use crate::{Error, Result};

const CPU_ROOT: &str = "/sys/devices/system/cpu";
const RAPL_ROOT: &str = "/sys/class/powercap";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuInfo {
    pub model: String,
    pub vendor: String,
    pub physical_cores: u32,
    pub threads: u32,
    /// `amd-pstate-epp`, `amd-pstate`, `acpi-cpufreq`, ...
    pub driver: Option<String>,
    /// `active`, `passive` or `guided` when amd-pstate is in use.
    pub pstate_mode: Option<String>,
    pub available_governors: Vec<String>,
    pub available_epp: Vec<String>,
    pub hw_min_mhz: Option<u32>,
    pub hw_max_mhz: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuCapabilities {
    pub governor: bool,
    pub epp: bool,
    pub boost: bool,
    pub freq_limits: bool,
    /// amd-pstate operating mode can be switched (`/sys/devices/system/cpu/amd_pstate/status`).
    pub pstate_mode: bool,
    /// At least one CPU other than cpu0 can be taken offline.
    pub core_hotplug: bool,
    /// Package energy counter is readable (usually root only).
    pub package_power: bool,
}

/// Current tunables. Read from cpu0 and assumed uniform across policies.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuSettings {
    pub governor: Option<String>,
    pub epp: Option<String>,
    pub boost: Option<bool>,
    pub min_mhz: Option<u32>,
    pub max_mhz: Option<u32>,
    pub online: Vec<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CpuMetrics {
    pub cores: Vec<CoreMetrics>,
    pub avg_mhz: Option<u32>,
    pub max_mhz: Option<u32>,
    /// Overall utilisation since the previous sample.
    pub usage_percent: Option<f32>,
    /// `Tctl` from k10temp (control temperature, may include an offset).
    pub tctl_celsius: Option<f32>,
    /// Per-CCD temperatures (`Tccd1`, `Tccd2`, ...).
    pub ccd_celsius: Vec<f32>,
    pub package_watts: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreMetrics {
    pub cpu: u32,
    pub online: bool,
    pub mhz: Option<u32>,
    pub usage_percent: Option<f32>,
}

fn cpu_path(cpu: u32, attr: &str) -> PathBuf {
    Path::new(CPU_ROOT).join(format!("cpu{cpu}")).join(attr)
}

fn present_cpus() -> Vec<u32> {
    read_string(Path::new(CPU_ROOT).join("present")).map(|s| parse_cpu_list(&s)).unwrap_or_default()
}

fn online_cpus() -> Vec<u32> {
    read_string(Path::new(CPU_ROOT).join("online")).map(|s| parse_cpu_list(&s)).unwrap_or_default()
}

fn cpuinfo_field(cpuinfo: &str, key: &str) -> Option<String> {
    cpuinfo
        .lines()
        .find(|l| l.split(':').next().is_some_and(|k| k.trim() == key))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_owned())
}

fn khz_to_mhz(khz: u64) -> u32 {
    (khz / 1000) as u32
}

/// Directory of every cpufreq policy (`policy0`, `policy1`, ...).
fn policies() -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(Path::new(CPU_ROOT).join("cpufreq")) else { return Vec::new() };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("policy")))
        .collect()
}

fn write_all_policies(attr: &str, value: &str) -> Result<()> {
    let policies = policies();
    if policies.is_empty() {
        return Err(Error::Unsupported("cpufreq".into()));
    }
    for p in policies {
        sysfs::write(p.join(attr), value)?;
    }
    Ok(())
}

pub fn info() -> CpuInfo {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let present = present_cpus();
    let cores: BTreeSet<(String, String)> = present
        .iter()
        .filter_map(|&c| {
            Some((
                read_string(cpu_path(c, "topology/physical_package_id")).ok()?,
                read_string(cpu_path(c, "topology/core_id")).ok()?,
            ))
        })
        .collect();
    let list = |attr: &str| -> Vec<String> {
        read_string(cpu_path(0, &format!("cpufreq/{attr}")))
            .map(|s| s.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default()
    };
    CpuInfo {
        model: cpuinfo_field(&cpuinfo, "model name").unwrap_or_else(|| "Unknown CPU".into()),
        vendor: cpuinfo_field(&cpuinfo, "vendor_id").unwrap_or_default(),
        physical_cores: cores.len().max(1) as u32,
        threads: present.len() as u32,
        driver: read_string(cpu_path(0, "cpufreq/scaling_driver")).ok(),
        pstate_mode: read_string(Path::new(CPU_ROOT).join("amd_pstate/status")).ok(),
        available_governors: list("scaling_available_governors"),
        available_epp: list("energy_performance_available_preferences"),
        hw_min_mhz: read_opt(cpu_path(0, "cpufreq/cpuinfo_min_freq")).map(khz_to_mhz),
        hw_max_mhz: read_opt(cpu_path(0, "cpufreq/cpuinfo_max_freq")).map(khz_to_mhz),
    }
}

fn boost_path() -> Option<PathBuf> {
    [Path::new(CPU_ROOT).join("cpufreq/boost"), cpu_path(0, "cpufreq/boost")]
        .into_iter()
        .find(|p| p.exists())
}

pub fn capabilities() -> CpuCapabilities {
    let cf = |attr: &str| cpu_path(0, &format!("cpufreq/{attr}")).exists();
    CpuCapabilities {
        governor: cf("scaling_governor"),
        epp: cf("energy_performance_preference"),
        boost: boost_path().is_some(),
        freq_limits: cf("scaling_max_freq"),
        pstate_mode: Path::new(CPU_ROOT).join("amd_pstate/status").exists(),
        core_hotplug: present_cpus().iter().any(|&c| c != 0 && cpu_path(c, "online").exists()),
        package_power: rapl_package().is_some_and(|p| fs::read_to_string(p.join("energy_uj")).is_ok()),
    }
}

pub fn settings() -> CpuSettings {
    let cf = |attr: &str| cpu_path(0, &format!("cpufreq/{attr}"));
    CpuSettings {
        governor: read_string(cf("scaling_governor")).ok(),
        epp: read_string(cf("energy_performance_preference")).ok(),
        boost: boost_path().and_then(read_opt::<u8>).map(|b| b == 1),
        min_mhz: read_opt(cf("scaling_min_freq")).map(khz_to_mhz),
        max_mhz: read_opt(cf("scaling_max_freq")).map(khz_to_mhz),
        online: online_cpus(),
    }
}

// ---- setters (root) ----------------------------------------------------------

pub fn set_governor(governor: &str) -> Result<()> {
    if !info().available_governors.iter().any(|g| g == governor) {
        return Err(Error::InvalidValue(format!("unknown governor {governor}")));
    }
    write_all_policies("scaling_governor", governor)
}

/// Sets the energy-performance preference. Under amd-pstate active mode the
/// `performance` governor pins EPP to `performance`, so this switches the
/// governor to `powersave` first when a different preference is requested.
pub fn set_epp(epp: &str) -> Result<()> {
    let info = info();
    if !info.available_epp.iter().any(|e| e == epp) {
        return Err(Error::InvalidValue(format!("unknown EPP value {epp}")));
    }
    if epp != "performance" && settings().governor.as_deref() == Some("performance") {
        write_all_policies("scaling_governor", "powersave")?;
    }
    write_all_policies("energy_performance_preference", epp)
}

pub fn set_boost(enabled: bool) -> Result<()> {
    let value = if enabled { "1" } else { "0" };
    let global = Path::new(CPU_ROOT).join("cpufreq/boost");
    if global.exists() {
        sysfs::write(global, value)
    } else {
        write_all_policies("boost", value)
    }
}

/// Limits the scaling range. `None` restores the hardware limit.
pub fn set_freq_limits(min_mhz: Option<u32>, max_mhz: Option<u32>) -> Result<()> {
    let info = info();
    let (hw_min, hw_max) = (info.hw_min_mhz.unwrap_or(0), info.hw_max_mhz.unwrap_or(u32::MAX));
    let min = min_mhz.unwrap_or(hw_min);
    let max = max_mhz.unwrap_or(hw_max);
    if min > max || min < hw_min || max > hw_max {
        return Err(Error::InvalidValue(format!("{min}-{max} MHz is outside {hw_min}-{hw_max} MHz")));
    }
    // Order matters: the kernel rejects min > current max and vice versa.
    let current_max = settings().max_mhz.unwrap_or(hw_max);
    let (min_khz, max_khz) = ((min * 1000).to_string(), (max * 1000).to_string());
    if min > current_max {
        write_all_policies("scaling_max_freq", &max_khz)?;
        write_all_policies("scaling_min_freq", &min_khz)
    } else {
        write_all_policies("scaling_min_freq", &min_khz)?;
        write_all_policies("scaling_max_freq", &max_khz)
    }
}

/// Switches the amd-pstate operating mode (`active`, `passive`, `guided`).
pub fn set_pstate_mode(mode: &str) -> Result<()> {
    if !matches!(mode, "active" | "passive" | "guided") {
        return Err(Error::InvalidValue(format!("unknown amd-pstate mode {mode}")));
    }
    sysfs::write(Path::new(CPU_ROOT).join("amd_pstate/status"), mode)
}

/// Brings a logical CPU online or offline. cpu0 cannot be taken offline.
pub fn set_online(cpu: u32, online: bool) -> Result<()> {
    if cpu == 0 && !online {
        return Err(Error::InvalidValue("cpu0 cannot be taken offline".into()));
    }
    let path = cpu_path(cpu, "online");
    if !path.exists() {
        return Err(Error::Unsupported(format!("cpu{cpu} hotplug")));
    }
    sysfs::write(path, if online { "1" } else { "0" })
}

// ---- metrics -----------------------------------------------------------------

fn rapl_package() -> Option<PathBuf> {
    fs::read_dir(RAPL_ROOT)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name().is_some_and(|n| {
                let n = n.to_string_lossy();
                n.matches(':').count() == 1 // top-level zones only, e.g. `intel-rapl:0`
            }) && read_string(p.join("name")).is_ok_and(|n| n.starts_with("package"))
        })
}

#[derive(Debug, Clone, Copy, Default)]
struct CpuTimes {
    busy: u64,
    total: u64,
}

/// `/proc/stat` lines: aggregate first, then one per online CPU.
fn read_proc_stat() -> (CpuTimes, Vec<(u32, CpuTimes)>) {
    let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
    let mut total = CpuTimes::default();
    let mut per_cpu = Vec::new();
    for line in stat.lines().take_while(|l| l.starts_with("cpu")) {
        let mut parts = line.split_whitespace();
        let label = parts.next().unwrap_or_default();
        let v: Vec<u64> = parts.filter_map(|p| p.parse().ok()).collect();
        if v.len() < 5 {
            continue;
        }
        // user nice system idle iowait irq softirq steal (guest is already in user)
        let idle = v[3] + v[4];
        let sum: u64 = v.iter().take(8).sum();
        let t = CpuTimes { busy: sum - idle, total: sum };
        match label.strip_prefix("cpu").filter(|s| !s.is_empty()) {
            Some(n) => {
                if let Ok(n) = n.parse() {
                    per_cpu.push((n, t))
                }
            }
            None => total = t,
        }
    }
    (total, per_cpu)
}

fn usage(prev: CpuTimes, now: CpuTimes) -> Option<f32> {
    let dt = now.total.checked_sub(prev.total)?;
    let db = now.busy.checked_sub(prev.busy)?;
    (dt > 0).then(|| (db as f32 / dt as f32 * 100.0).clamp(0.0, 100.0))
}

/// Produces [`CpuMetrics`]. Usage and package power are deltas, so the
/// first sample has them unset; call [`CpuSampler::sample`] periodically.
pub struct CpuSampler {
    k10temp: Option<PathBuf>,
    rapl: Option<PathBuf>,
    prev_total: CpuTimes,
    prev_cores: Vec<(u32, CpuTimes)>,
    prev_energy: Option<(u64, Instant)>,
}

impl Default for CpuSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuSampler {
    pub fn new() -> Self {
        let (prev_total, prev_cores) = read_proc_stat();
        let rapl = rapl_package();
        let prev_energy = rapl.as_ref().and_then(|p| read_opt(p.join("energy_uj"))).map(|e| (e, Instant::now()));
        Self { k10temp: sysfs::hwmon_by_name("k10temp"), rapl, prev_total, prev_cores, prev_energy }
    }

    pub fn sample(&mut self) -> CpuMetrics {
        let (total, per_cpu) = read_proc_stat();
        let online: BTreeSet<u32> = online_cpus().into_iter().collect();

        let cores: Vec<CoreMetrics> = present_cpus()
            .into_iter()
            .map(|cpu| {
                let is_online = online.contains(&cpu);
                let now = per_cpu.iter().find(|(n, _)| *n == cpu).map(|(_, t)| *t);
                let prev = self.prev_cores.iter().find(|(n, _)| *n == cpu).map(|(_, t)| *t);
                CoreMetrics {
                    cpu,
                    online: is_online,
                    mhz: is_online.then(|| read_opt(cpu_path(cpu, "cpufreq/scaling_cur_freq")).map(khz_to_mhz)).flatten(),
                    usage_percent: prev.zip(now).and_then(|(p, n)| usage(p, n)),
                }
            })
            .collect();

        let freqs: Vec<u32> = cores.iter().filter_map(|c| c.mhz).collect();
        let usage_percent = usage(self.prev_total, total);
        self.prev_total = total;
        self.prev_cores = per_cpu;

        let (tctl_celsius, ccd_celsius) = self.temperatures();

        CpuMetrics {
            avg_mhz: (!freqs.is_empty()).then(|| freqs.iter().sum::<u32>() / freqs.len() as u32),
            max_mhz: freqs.iter().copied().max(),
            cores,
            usage_percent,
            tctl_celsius,
            ccd_celsius,
            package_watts: self.package_power(),
        }
    }

    fn temperatures(&self) -> (Option<f32>, Vec<f32>) {
        let Some(dir) = &self.k10temp else { return (None, Vec::new()) };
        let mut tctl = None;
        let mut ccds = Vec::new();
        for i in 1..=12 {
            let Some(millideg) = read_opt::<i64>(dir.join(format!("temp{i}_input"))) else { continue };
            let label = read_string(dir.join(format!("temp{i}_label"))).unwrap_or_default();
            let c = millideg as f32 / 1000.0;
            match label.as_str() {
                "Tctl" => tctl = Some(c),
                l if l.starts_with("Tccd") => ccds.push(c),
                _ => {}
            }
        }
        (tctl, ccds)
    }

    fn package_power(&mut self) -> Option<f32> {
        let rapl = self.rapl.as_ref()?;
        let energy: u64 = read_opt(rapl.join("energy_uj"))?;
        let now = Instant::now();
        let watts = self.prev_energy.and_then(|(prev, t)| {
            let max: u64 = read_opt(rapl.join("max_energy_range_uj")).unwrap_or(u64::MAX);
            let delta = if energy >= prev { energy - prev } else { max - prev + energy };
            let secs = now.duration_since(t).as_secs_f32();
            (secs > 0.0).then(|| delta as f32 / 1_000_000.0 / secs)
        });
        self.prev_energy = Some((energy, now));
        watts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_delta() {
        let a = CpuTimes { busy: 100, total: 1000 };
        let b = CpuTimes { busy: 150, total: 1100 };
        assert_eq!(usage(a, b), Some(50.0));
        assert_eq!(usage(b, b), None);
    }

    #[test]
    fn cpuinfo_lookup() {
        let s = "vendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 9 270 w/ Radeon 780M Graphics\n";
        assert_eq!(cpuinfo_field(s, "model name").as_deref(), Some("AMD Ryzen 9 270 w/ Radeon 780M Graphics"));
    }
}
