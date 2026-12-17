//! Per-game profiles: finds running games among processes, applies their
//! profile, and restores the previous state when they exit.
//!
//! Detection (every [`POLL`]):
//! - Steam games, native and Proton: `SteamAppId=<id>` in the process environment.
//! - Everything else: the executable or an argument lies below the install
//!   directory (Wine arguments like `Z:\games\x\x.exe` are normalised), or the
//!   process name matches.
//!
//! Only the settings a profile touches are snapshotted and restored, so the
//! rest of the system keeps whatever the user or other tools set meanwhile.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::sync::Arc;
use std::time::Duration;

use amdcp_core::cpu;
use amdcp_core::gpu::Gpu;
use amdcp_core::model::{self, ActiveGame, CpuConfig, GameMatch, GameProfile, GpuBackend, GpuConfig};
use amdcp_core::ryzenadj::RyzenAdjLimits;
use serde_json::{Map, Value};

use crate::apply;
use crate::integrations;
use crate::service::Shared;

pub const POLL: Duration = Duration::from_secs(2);

// ---- process matching ----------------------------------------------------------

#[derive(Debug, Default, Clone)]
pub struct ProcInfo {
    pub comm: String,
    pub exe: Option<String>,
    pub cmdline: Vec<String>,
    pub steam_app_id: Option<u32>,
}

/// Lower-cases and turns Wine paths (`Z:\home\u\Game\x.exe`) into Unix ones.
fn normalize(path: &str) -> String {
    let p = path.replace('\\', "/");
    let p = p.strip_prefix("Z:").or_else(|| p.strip_prefix("z:")).unwrap_or(&p);
    p.to_lowercase()
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

pub fn matches(p: &ProcInfo, m: &GameMatch) -> bool {
    if m.steam_app_id.is_some() && p.steam_app_id == m.steam_app_id {
        return true;
    }
    if let Some(dir) = m.install_dir.as_deref().filter(|d| d.len() > 1) {
        let mut dir = normalize(dir);
        if !dir.ends_with('/') {
            dir.push('/');
        }
        let inside = |s: &str| normalize(s).starts_with(&dir);
        if p.exe.as_deref().is_some_and(inside) || p.cmdline.iter().any(|a| inside(a)) {
            return true;
        }
    }
    let names = [Some(p.comm.as_str()), p.exe.as_deref().map(basename), p.cmdline.first().map(|a| basename(a))];
    m.process_names.iter().any(|want| names.iter().flatten().any(|n| n.eq_ignore_ascii_case(want)))
}

fn read_proc(pid: i32) -> Option<ProcInfo> {
    let dir = format!("/proc/{pid}");
    // Games never run as root; skipping root processes also avoids most of the reads.
    if fs::metadata(&dir).ok()?.uid() == 0 {
        return None;
    }
    let cmdline: Vec<String> = fs::read(format!("{dir}/cmdline"))
        .ok()?
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    if cmdline.is_empty() {
        return None; // kernel thread or zombie
    }
    let environ = fs::read(format!("{dir}/environ")).unwrap_or_default();
    let steam_app_id = environ
        .split(|b| *b == 0)
        .find_map(|kv| kv.strip_prefix(b"SteamAppId="))
        .and_then(|v| std::str::from_utf8(v).ok()?.parse().ok())
        .filter(|id| *id != 0);
    Some(ProcInfo {
        comm: fs::read_to_string(format!("{dir}/comm")).map(|s| s.trim().to_owned()).unwrap_or_default(),
        exe: fs::read_link(format!("{dir}/exe")).ok().map(|p| p.to_string_lossy().into_owned()),
        cmdline,
        steam_app_id,
    })
}

/// Remembers which game (if any) each PID belongs to, so a process is only
/// inspected once per profile set.
#[derive(Default)]
pub struct Scanner {
    cache: HashMap<i32, Option<String>>,
    profiles: BTreeMap<String, GameProfile>,
}

impl Scanner {
    /// Returns `(game id, pid)` of the running games, oldest PID first.
    pub fn scan(&mut self, profiles: &BTreeMap<String, GameProfile>) -> Vec<(String, i32)> {
        if &self.profiles != profiles {
            self.cache.clear();
            self.profiles = profiles.clone();
        }
        let pids: Vec<i32> = fs::read_dir("/proc")
            .map(|d| d.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect())
            .unwrap_or_default();
        self.cache.retain(|pid, _| pids.contains(pid));
        let mut found = Vec::new();
        for pid in pids {
            let game = self.cache.entry(pid).or_insert_with(|| {
                let info = read_proc(pid)?;
                profiles.iter().find(|(_, p)| p.enabled && matches(&info, &p.matcher)).map(|(id, _)| id.clone())
            });
            if let Some(id) = game {
                found.push((id.clone(), pid));
            }
        }
        found.sort_by_key(|(_, pid)| *pid);
        found
    }
}

// ---- apply / restore -------------------------------------------------------------

#[derive(Debug, Clone)]
enum GpuSnapshot {
    Native { slot: String, cfg: GpuConfig },
    Lact { slot: String, raw: Map<String, Value> },
}

/// State to put back when the game exits; only what the profile changed.
#[derive(Debug, Clone, Default)]
struct Snapshot {
    ppd: Option<String>,
    cpu: Option<CpuConfig>,
    gpu: Option<GpuSnapshot>,
    ryzenadj: Option<RyzenAdjLimits>,
}

/// A game whose profile is applied right now.
#[derive(Debug, Clone)]
pub struct Applied {
    pub info: ActiveGame,
    pub profile: GameProfile,
    snapshot: Snapshot,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

fn native_gpu_state(gpu: &Gpu, touched: &GpuConfig) -> GpuConfig {
    let od = gpu.od_table().ok();
    let od_val = |section: &str, index: Option<u32>| -> Option<i64> {
        let s = od.as_ref()?.section(section)?;
        let e = s.entries.iter().find(|e| e.index == index).or(if index.is_none() { s.entries.first() } else { None })?;
        e.values.first().map(|v| v.value)
    };
    let active_profile = gpu.power_profiles().ok().and_then(|ps| ps.iter().find(|p| p.active).map(|p| p.index));
    GpuConfig {
        // Always restored: OD and power-profile writes switch the GPU to manual.
        performance_level: gpu.performance_level().ok(),
        power_profile: touched.power_profile.and(active_profile),
        sclk_min_mhz: touched.sclk_min_mhz.and(od_val("SCLK", Some(0)).map(|v| v as u32)),
        sclk_max_mhz: touched.sclk_max_mhz.and(od_val("SCLK", Some(1)).map(|v| v as u32)),
        mclk_max_mhz: touched.mclk_max_mhz.and(od_val("MCLK", Some(1)).map(|v| v as u32)),
        voltage_offset_mv: touched.voltage_offset_mv.and(od_val("VDDGFX_OFFSET", None).map(|v| v as i32)),
        power_cap_watts: touched.power_cap_watts.and(gpu.power_cap().map(|c| c.current_watts)),
    }
}

pub async fn activate(shared: &Arc<Shared>, id: &str, profile: &GameProfile, pid: i32) -> Applied {
    let mut errors = Vec::new();
    let mut snapshot = Snapshot::default();
    let cfg = shared.config.lock().await.clone();

    if let (Some(want), Some(ppd)) = (&profile.power_profile, &shared.ppd) {
        match ppd.active_profile().await {
            Ok(current) => {
                snapshot.ppd = Some(current);
                if let Err(e) = ppd.set_active_profile(want).await {
                    errors.push(format!("power profile: {e}"));
                }
            }
            Err(e) => errors.push(format!("power profile: {e}")),
        }
    }

    if !profile.cpu.is_empty() {
        let game_cpu = profile.cpu.clone();
        let result = blocking(move || {
            let s = cpu::settings();
            let before = CpuConfig {
                boost: game_cpu.boost.and(s.boost),
                epp: game_cpu.epp.as_ref().and(s.epp.clone()),
                // EPP changes can switch the governor (amd-pstate active mode).
                governor: game_cpu.epp.as_ref().and(s.governor.clone()),
                min_mhz: game_cpu.max_mhz.and(s.min_mhz),
                max_mhz: game_cpu.max_mhz.and(s.max_mhz),
                ..Default::default()
            };
            let apply_cfg = CpuConfig {
                boost: game_cpu.boost,
                epp: game_cpu.epp.clone(),
                min_mhz: game_cpu.max_mhz.and(s.min_mhz).map(|min| min.min(game_cpu.max_mhz.unwrap_or(min))),
                max_mhz: game_cpu.max_mhz,
                ..Default::default()
            };
            (before, apply::cpu(&apply_cfg).into_result())
        })
        .await;
        if let Some((before, result)) = result {
            snapshot.cpu = Some(before);
            if let Err(e) = result {
                errors.push(e);
            }
        }
    }

    if let Some(gcfg) = profile.gpu.clone() {
        let lact = shared.lact.clone();
        let backend = cfg.integrations.gpu_backend;
        let result = blocking(move || -> Result<GpuSnapshot, String> {
            let gpu = Gpu::primary().ok_or("no AMD GPU")?;
            let slot = gpu.info().pci_slot;
            apply::validate_gpu_hardware(&gpu, &gcfg)?;
            if integrations::resolve_gpu_backend(backend, &lact) == GpuBackend::Lact {
                let raw = lact.snapshot(&slot)?;
                lact.apply_partial(&slot, &gcfg)?;
                Ok(GpuSnapshot::Lact { slot, raw })
            } else {
                let before = native_gpu_state(&gpu, &gcfg);
                apply::gpu(&gpu, &gcfg).into_result()?;
                Ok(GpuSnapshot::Native { slot, cfg: before })
            }
        })
        .await;
        match result {
            Some(Ok(s)) => snapshot.gpu = Some(s),
            Some(Err(e)) => errors.push(format!("GPU: {e}")),
            None => {}
        }
    }

    if let (Some(limits), Some(tool)) = (profile.ryzenadj.clone(), shared.ryzenadj.clone()) {
        // Prefer live limits; without readback, what amdcp itself last applied.
        let live = shared.metrics.read().await.ryzenadj.clone().filter(|i| i.has_readings());
        snapshot.ryzenadj = live
            .as_ref()
            .map(apply::ryzenadj_defaults)
            .or_else(|| (!cfg.ryzenadj.limits.is_empty()).then(|| cfg.ryzenadj.limits.clone()))
            .or_else(|| shared.ryzenadj_defaults.as_ref().map(apply::ryzenadj_defaults));
        if let Some(Err(e)) = blocking(move || apply::ryzenadj(&tool, &limits).into_result()).await {
            errors.push(e);
        }
    }

    tracing::info!("game started: {} (pid {pid}){}", profile.name, if errors.is_empty() { String::new() } else { format!(", errors: {errors:?}") });
    Applied {
        info: ActiveGame { id: id.to_owned(), name: profile.name.clone(), pid, since_ms: model::now_ms(), errors },
        profile: profile.clone(),
        snapshot,
    }
}

pub async fn deactivate(shared: &Arc<Shared>, applied: Applied) {
    let s = applied.snapshot;
    let mut errors = Vec::new();
    if let (Some(prev), Some(ppd)) = (s.ppd, &shared.ppd)
        && let Err(e) = ppd.set_active_profile(&prev).await
    {
        errors.push(format!("power profile: {e}"));
    }
    if let Some(prev) = s.cpu
        && let Some(Err(e)) = blocking(move || apply::cpu(&prev).into_result()).await
    {
        errors.push(e);
    }
    if let Some(gpu) = s.gpu {
        let lact = shared.lact.clone();
        let result = blocking(move || match gpu {
            GpuSnapshot::Lact { slot, raw } => lact.restore(&slot, raw),
            GpuSnapshot::Native { slot, cfg } => {
                let gpu = Gpu::discover().into_iter().find(|g| g.info().pci_slot == slot).ok_or("GPU disappeared")?;
                apply::gpu(&gpu, &cfg).into_result()
            }
        })
        .await;
        if let Some(Err(e)) = result {
            errors.push(format!("GPU: {e}"));
        }
    }
    match (s.ryzenadj, shared.ryzenadj.clone()) {
        (Some(prev), Some(tool)) => {
            if let Some(Err(e)) = blocking(move || apply::ryzenadj(&tool, &prev).into_result()).await {
                errors.push(e);
            }
        }
        (None, Some(_)) if applied.profile.ryzenadj.is_some() => {
            errors.push("APU limits: previous values unknown, left as set by the game profile".into())
        }
        _ => {}
    }
    if errors.is_empty() {
        tracing::info!("game exited: {}, settings restored", applied.info.name);
    } else {
        tracing::warn!("game exited: {}, restore problems: {errors:?}", applied.info.name);
    }
}

/// Polls processes and switches profiles as games start and stop.
pub async fn watch(shared: Arc<Shared>) {
    let mut scanner = Scanner::default();
    let mut interval = tokio::time::interval(POLL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let games = shared.config.lock().await.games.clone();
        let profiles: BTreeMap<String, GameProfile> = if games.enabled {
            games.profiles.into_iter().filter(|(_, p)| p.enabled && !p.matcher.is_empty()).collect()
        } else {
            BTreeMap::new()
        };
        let running = if profiles.is_empty() {
            Vec::new()
        } else {
            let (mut sc, ps) = (std::mem::take(&mut scanner), profiles.clone());
            match tokio::task::spawn_blocking(move || {
                let r = sc.scan(&ps);
                (sc, r)
            })
            .await
            {
                Ok((sc, r)) => {
                    scanner = sc;
                    r
                }
                Err(_) => Vec::new(),
            }
        };

        let mut active = shared.active_game.lock().await;
        // Keep the current game while it runs and its profile is unchanged.
        if let Some(a) = active.as_ref()
            && running.iter().any(|(id, _)| id == &a.info.id)
            && profiles.get(&a.info.id) == Some(&a.profile)
        {
            continue;
        }
        if let Some(prev) = active.take() {
            deactivate(&shared, prev).await;
        }
        if let Some((id, pid)) = running.last()
            && let Some(profile) = profiles.get(id)
        {
            *active = Some(activate(&shared, id, profile, *pid).await);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(comm: &str, exe: &str, args: &[&str], app: Option<u32>) -> ProcInfo {
        ProcInfo {
            comm: comm.into(),
            exe: Some(exe.into()),
            cmdline: args.iter().map(|s| (*s).to_owned()).collect(),
            steam_app_id: app,
        }
    }

    #[test]
    fn steam_app_id() {
        let m = GameMatch { steam_app_id: Some(413150), ..Default::default() };
        assert!(matches(&proc("StardewValley", "/x/StardewValley", &[], Some(413150)), &m));
        assert!(!matches(&proc("StardewValley", "/x/StardewValley", &[], Some(1)), &m));
    }

    #[test]
    fn install_dir_native_and_wine() {
        let m = GameMatch { install_dir: Some("/games/Example".into()), ..Default::default() };
        assert!(matches(&proc("run.sh", "/usr/bin/bash", &["/bin/bash", "/games/Example/run.sh"], None), &m));
        assert!(matches(&proc("example.exe", "/opt/proton/bin/wine64-preloader", &["Z:\\games\\Example\\example.exe"], None), &m));
        // A sibling directory with the same prefix must not match.
        assert!(!matches(&proc("x", "/games/ExampleOld/x", &["/games/ExampleOld/x"], None), &m));
    }

    #[test]
    fn process_names() {
        let m = GameMatch { process_names: vec!["Cyberpunk2077.exe".into()], ..Default::default() };
        assert!(matches(&proc("Cyberpunk2077.e", "/w/wine64-preloader", &["C:\\Games\\cyberpunk2077.exe"], None), &m));
    }

    #[test]
    fn empty_matcher_matches_nothing() {
        assert!(GameMatch::default().is_empty());
        assert!(!matches(&proc("a", "/a", &["/a"], None), &GameMatch::default()));
    }
}
