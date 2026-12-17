//! Detection of other tools that manage the same hardware, and how amdcp
//! works alongside each of them.
//!
//! | Tool | Areas | Relation |
//! |---|---|---|
//! | LACT | GPU, fans | delegated: GPU writes go through its API |
//! | power-profiles-daemon / tuned-ppd / system76-power | power profile | delegated: the `org.freedesktop.UPower.PowerProfiles` API |
//! | falcond | power profile, CPU scheduler during games | coexisting; flagged in game profiles |
//! | GameMode | CPU governor (and GPU level if enabled) during games | coexisting; flagged in game profiles |
//! | PowerStation, asusd | TDP / platform profile on request | coexisting |
//! | CoolerControl | fans | coexisting |
//! | CoreCtrl, TuxClocker, radeon-profile, amdgpu-clocks | GPU (CPU) | conflict, no usable API |
//! | Handheld Daemon (hhd) | TDP | conflict |
//! | TuneD (without tuned-ppd), TLP, auto-cpufreq | CPU governor/EPP | conflict |

use std::fs;
use std::process::Command;

use amdcp_core::gpu::Gpu;
use amdcp_core::model::{GpuBackend, IntegrationInfo, IntegrationStatus};

use crate::lact::Lact;

/// Names of active systemd services (empty without systemd).
fn active_units() -> Vec<String> {
    let Ok(out) = Command::new("systemctl")
        .args(["list-units", "--type=service", "--state=active", "--plain", "--no-legend", "--no-pager"])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.split_whitespace().next().map(str::to_owned)).collect()
}

/// Resolves `auto` to the backend that will actually be used.
pub fn resolve_gpu_backend(requested: GpuBackend, lact: &Lact) -> GpuBackend {
    match requested {
        GpuBackend::Auto if lact.available() => GpuBackend::Lact,
        GpuBackend::Auto => GpuBackend::Native,
        other => other,
    }
}

fn info(id: &str, name: &str, areas: &[&str], status: IntegrationStatus, reason: &str) -> IntegrationInfo {
    IntegrationInfo {
        id: id.to_owned(),
        name: name.to_owned(),
        version: None,
        areas: areas.iter().map(|a| (*a).to_owned()).collect(),
        status,
        reason: Some(reason.to_owned()),
    }
}

/// `key=value` / `key = value` lines from ini-like files, later files first.
fn ini_value(files: &[&str], key: &str) -> Option<String> {
    files.iter().find_map(|f| {
        fs::read_to_string(f).ok()?.lines().find_map(|l| {
            let l = l.trim();
            if l.starts_with([';', '#']) {
                return None;
            }
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_owned()).filter(|v| !v.is_empty())
        })
    })
}

/// GameMode's system-wide settings (user overrides live in the user's home; the GUI reads those).
const GAMEMODE_INI: [&str; 2] = ["/etc/gamemode.ini", "/usr/share/gamemode/gamemode.ini"];

fn gamemode_installed() -> bool {
    ["/usr/bin/gamemoded", "/usr/local/bin/gamemoded", "/run/current-system/sw/bin/gamemoded"]
        .iter()
        .any(|p| std::path::Path::new(p).exists())
}

/// Inputs gathered on the async side (D-Bus) for [`detect`].
pub struct Context {
    pub gpu_backend: GpuBackend,
    pub ppd_available: bool,
    /// Names currently owned on the system bus.
    pub bus_names: Vec<String>,
}

/// Blocking: talks to systemd and the LACT socket and reads config files.
pub fn detect(ctx: &Context, lact: &Lact) -> Vec<IntegrationInfo> {
    use IntegrationStatus::{Coexisting, Conflict, Delegated};
    let units = active_units();
    let active = |u: &str| units.iter().any(|x| x == u);
    let active_prefix = |p: &str| units.iter().any(|x| x.starts_with(p));
    let on_bus = |n: &str| ctx.bus_names.iter().any(|x| x == n);
    let mut out = Vec::new();

    if lact.available() {
        let (status, reason) = if ctx.gpu_backend == GpuBackend::Lact {
            (Delegated, "gpu_via_api")
        } else if Gpu::discover().iter().any(|g| lact.manages(&g.info().pci_slot)) {
            (Conflict, "has_gpu_config")
        } else {
            (Coexisting, "no_gpu_config")
        };
        let mut i = info("lact", "LACT", &["gpu", "fan"], status, reason);
        i.version = lact.version();
        out.push(i);
    }

    if ctx.ppd_available {
        let (id, name) = if active("com.system76.PowerDaemon.service") {
            ("system76-power", "system76-power")
        } else if active("tuned-ppd.service") {
            ("tuned-ppd", "tuned-ppd")
        } else {
            ("ppd", "power-profiles-daemon")
        };
        out.push(info(id, name, &["profile", "cpu"], Delegated, "profile_via_api"));
    }
    if active("tuned.service") && !active("tuned-ppd.service") {
        out.push(info("tuned", "TuneD", &["cpu"], Conflict, "cpu_tuning"));
    }

    // Game-time optimisers: they change settings only while a game runs.
    if active("falcond.service") {
        let perf = ini_value(&["/etc/falcond/config.conf"], "enable_performance_mode").is_none_or(|v| v == "true");
        out.push(info("falcond", "falcond", &["profile", "cpu"], Coexisting, if perf { "falcond_perf" } else { "falcond_sched" }));
    }
    if gamemode_installed() {
        let gov = ini_value(&GAMEMODE_INI, "desiredgov");
        let gpu = ini_value(&GAMEMODE_INI, "apply_gpu_optimisations").is_some_and(|v| v == "accept-responsibility")
            && ini_value(&GAMEMODE_INI, "amd_performance_level").is_some();
        let (areas, reason): (&[&str], &str) = match (gov.is_some(), gpu) {
            (_, true) => (&["cpu", "gpu"], "gamemode_gpu"),
            (true, false) => (&["cpu"], "gamemode_governor"),
            (false, false) => (&["cpu"], "gamemode_idle"),
        };
        out.push(info("gamemode", "GameMode", areas, Coexisting, reason));
    }

    if active("powerstation.service") {
        out.push(info("powerstation", "PowerStation", &["tdp", "gpu", "cpu"], Coexisting, "on_request"));
    }
    if active("asusd.service") {
        out.push(info("asusd", "asusctl", &["profile", "fan"], Coexisting, "platform_only"));
    }
    if active("coolercontrold.service") {
        out.push(info("coolercontrol", "CoolerControl", &["fan"], Coexisting, "fans_only"));
    }

    // Tools without an API amdcp could drive: they will override each other.
    if on_bus("org.corectrl.helper") {
        out.push(info("corectrl", "CoreCtrl", &["gpu", "cpu"], Conflict, "gpu_cpu_tuning"));
    }
    if on_bus("org.tuxclocker") {
        out.push(info("tuxclocker", "TuxClocker", &["gpu"], Conflict, "gpu_tuning"));
    }
    if active("radeon-profile-daemon.service") {
        out.push(info("radeon-profile", "radeon-profile", &["gpu"], Conflict, "gpu_tuning"));
    }
    if active("amdgpu-clocks.service") {
        out.push(info("amdgpu-clocks", "amdgpu-clocks", &["gpu"], Conflict, "gpu_boot_clocks"));
    }
    if active_prefix("hhd.service") || active_prefix("hhd@") {
        out.push(info("hhd", "Handheld Daemon", &["tdp", "fan"], Conflict, "tdp_limits"));
    }
    for (unit, id, name) in [("tlp.service", "tlp", "TLP"), ("auto-cpufreq.service", "auto-cpufreq", "auto-cpufreq")] {
        if active(unit) {
            out.push(info(id, name, &["cpu"], Conflict, "cpu_tuning"));
        }
    }
    if active("ryzenadj.service") {
        out.push(info("ryzenadj-service", "ryzenadj.service", &["tdp"], Conflict, "tdp_limits"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_lookup() {
        let dir = std::env::temp_dir().join(format!("amdcp-ini-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.ini"), dir.join("b.ini"));
        fs::write(&a, ";desiredgov=powersave\n[general]\n").unwrap();
        fs::write(&b, "[general]\ndesiredgov=performance\nname = \"cs2\"\n").unwrap();
        let files = [a.to_str().unwrap(), b.to_str().unwrap()];
        assert_eq!(ini_value(&files, "desiredgov").as_deref(), Some("performance"));
        assert_eq!(ini_value(&files, "name").as_deref(), Some("cs2"));
        assert_eq!(ini_value(&files, "missing"), None);
        fs::remove_dir_all(dir).unwrap();
    }
}
