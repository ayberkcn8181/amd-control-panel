//! amdcp-daemon: privileged service behind the AMD Control Panel GUI.
//!
//! Runs as root under systemd, owns `io.github.amdcp.Daemon` on the system
//! bus, samples metrics once per second, re-applies the saved config at
//! start-up and keeps ryzenadj limits in place.
//!
//! `--session` runs it unprivileged on the session bus for GUI development:
//! reads work, writes fail with permission errors.

mod apply;
mod config;
mod dbus_clients;
mod games;
mod integrations;
mod lact;
mod service;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use amdcp_core::gpu::Gpu;
use amdcp_core::model::{Config, DBUS_NAME, DBUS_PATH, GpuBackend, MetricsSampler, MetricsSnapshot, RyzenAdjStatus};
use amdcp_core::ryzenadj::{RyzenAdj, RyzenAdjInfo};
use tokio::sync::{Mutex, RwLock};
use tracing_subscriber::EnvFilter;

use lact::Lact;
use service::{Daemon, Shared};

const METRICS_INTERVAL: Duration = Duration::from_secs(1);
/// ryzenadj spawns a process and maps the SMU table, so it is polled less often.
const RYZENADJ_POLL_EVERY: u32 = 3;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .without_time() // journald adds timestamps
        .init();

    let session = std::env::args().any(|a| a == "--session");
    if !session && !is_root() {
        tracing::warn!("not running as root: settings cannot be applied (use --session for development)");
    }

    let system_bus = zbus::Connection::system().await?;
    let config_path = config::path(session);
    let cfg = config::load(&config_path);
    tracing::info!("config: {}", config_path.display());

    let ryzenadj = RyzenAdj::locate();
    let (ryzenadj_status, probed) = probe_ryzenadj(ryzenadj.clone()).await;
    let ryzenadj_defaults = firmware_defaults(&cfg, probed, &config::state_dir(session));
    if let Some(e) = &ryzenadj_status.error {
        tracing::info!("ryzenadj unavailable: {e}");
    } else if ryzenadj_status.working && !ryzenadj_status.readback {
        tracing::info!("ryzenadj can set limits but cannot read the SMU metrics table on this APU");
    }

    let lact = Lact::default();
    let ppd = dbus_clients::ppd(&system_bus).await;
    {
        let (lact, requested, has_ppd) = (lact.clone(), cfg.integrations.gpu_backend, ppd.is_some());
        let bus_names = match zbus::fdo::DBusProxy::new(&system_bus).await {
            Ok(p) => p.list_names().await.map(|v| v.into_iter().map(|n| n.to_string()).collect()).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        let found = tokio::task::spawn_blocking(move || {
            let ctx = integrations::Context {
                gpu_backend: integrations::resolve_gpu_backend(requested, &lact),
                ppd_available: has_ppd,
                bus_names,
            };
            integrations::detect(&ctx, &lact)
        })
        .await?;
        for i in found {
            tracing::info!("integration: {} ({:?}, {})", i.name, i.status, i.reason.unwrap_or_default());
        }
    }

    if cfg.apply_on_boot {
        let (cfg, tool, lact) = (cfg.clone(), ryzenadj.clone().filter(|_| ryzenadj_status.working), lact.clone());
        tokio::task::spawn_blocking(move || {
            let backend = integrations::resolve_gpu_backend(cfg.integrations.gpu_backend, &lact);
            apply_all(&cfg, tool.as_ref(), backend)
        })
        .await?;
    }

    let shared = Arc::new(Shared {
        config_path,
        config: Mutex::new(cfg),
        metrics: RwLock::new(MetricsSnapshot::default()),
        ryzenadj: ryzenadj.filter(|_| ryzenadj_status.working),
        ryzenadj_status,
        ryzenadj_defaults,
        ppd,
        lact,
        active_game: Mutex::new(None),
        skip_polkit: session,
        system_bus,
    });

    tokio::spawn(metrics_loop(shared.clone()));
    tokio::spawn(ryzenadj_loop(shared.clone()));
    tokio::spawn(games::watch(shared.clone()));

    let builder = if session { zbus::connection::Builder::session() } else { zbus::connection::Builder::system() };
    let _conn = builder.name(DBUS_NAME).serve_at(DBUS_PATH, Daemon { shared }).build().await?;
    tracing::info!("serving {DBUS_NAME} on the {} bus", if session { "session" } else { "system" });

    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    tracing::info!("shutting down");
    Ok(())
}

fn is_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("Uid:")).map(|l| l.split_whitespace().nth(1) == Some("0")))
        .unwrap_or(false)
}

async fn probe_ryzenadj(tool: Option<RyzenAdj>) -> (RyzenAdjStatus, Option<RyzenAdjInfo>) {
    let Some(tool) = tool else {
        let status = RyzenAdjStatus { installed: false, working: false, readback: false, error: Some("not installed".into()) };
        return (status, None);
    };
    let failed = |e: String| (RyzenAdjStatus { installed: true, working: false, readback: false, error: Some(e) }, None);
    match tokio::task::spawn_blocking(move || tool.info()).await {
        Ok(Ok(info)) => {
            let readback = info.has_readings();
            (RyzenAdjStatus { installed: true, working: true, readback, error: None }, readback.then_some(info))
        }
        Ok(Err(e)) => failed(e.to_string()),
        Err(e) => failed(e.to_string()),
    }
}

/// Firmware power limits, used by "reset". They can only be read while we
/// have not overridden them, i.e. while no ryzenadj limits are configured;
/// after that (daemon restart, resume) the last stored copy is used.
fn firmware_defaults(cfg: &Config, probed: Option<RyzenAdjInfo>, state_dir: &Path) -> Option<RyzenAdjInfo> {
    let path = state_dir.join("ryzenadj-defaults.json");
    if cfg.ryzenadj.limits.is_empty() {
        let info = probed?;
        if let Ok(json) = serde_json::to_string_pretty(&info) {
            let _ = std::fs::create_dir_all(state_dir);
            if let Err(e) = std::fs::write(&path, json) {
                tracing::debug!("storing ryzenadj defaults: {e}");
            }
        }
        Some(info)
    } else {
        std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok())
    }
}

fn apply_all(cfg: &Config, ryzenadj: Option<&RyzenAdj>, gpu_backend: GpuBackend) {
    tracing::info!("applying saved settings");
    let mut failures = Vec::new();
    if let Err(e) = apply::cpu(&cfg.cpu).into_result() {
        failures.push(e);
    }
    let gpus = Gpu::discover();
    // With LACT as the backend, LACT applies its own stored GPU config.
    let native_gpus = if gpu_backend == GpuBackend::Lact { Default::default() } else { cfg.gpus.clone() };
    for (slot, gcfg) in &native_gpus {
        match gpus.iter().find(|g| &g.info().pci_slot == slot) {
            Some(gpu) => {
                if let Err(e) = apply::gpu(gpu, gcfg).into_result() {
                    failures.push(e);
                }
            }
            None => tracing::warn!("configured GPU {slot} not present, skipping"),
        }
    }
    if let Some(tool) = ryzenadj
        && !cfg.ryzenadj.limits.is_empty()
        && let Err(e) = apply::ryzenadj(tool, &cfg.ryzenadj.limits).into_result()
    {
        failures.push(e);
    }
    if failures.is_empty() {
        tracing::info!("saved settings applied");
    } else {
        tracing::warn!("some settings failed to apply:\n{}", failures.join("\n"));
    }
}

async fn metrics_loop(shared: Arc<Shared>) {
    let mut sampler = MetricsSampler::new();
    let mut interval = tokio::time::interval(METRICS_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut tick: u32 = 0;
    let mut last_ryzenadj = None;
    loop {
        interval.tick().await;
        let mut snapshot = sampler.sample();
        if let Some(tool) = shared.ryzenadj.clone()
            && shared.ryzenadj_status.readback
            && tick.is_multiple_of(RYZENADJ_POLL_EVERY)
        {
            last_ryzenadj = tokio::task::spawn_blocking(move || tool.info().ok()).await.ok().flatten();
        }
        snapshot.ryzenadj = last_ryzenadj.clone();
        *shared.metrics.write().await = snapshot;
        tick = tick.wrapping_add(1);
    }
}

/// Firmware (amd_pmf, platform profiles, AC plug events) restores its own
/// power limits, so the saved ones are re-applied at the configured interval.
async fn ryzenadj_loop(shared: Arc<Shared>) {
    let Some(tool) = shared.ryzenadj.clone() else { return };
    loop {
        let (mut limits, secs) = {
            let cfg = shared.config.lock().await;
            (cfg.ryzenadj.limits.clone(), cfg.ryzenadj.reapply_secs.unwrap_or(0))
        };
        // While a game profile sets APU limits, those are what firmware must not undo.
        if let Some(game) = shared.active_game.lock().await.as_ref().and_then(|a| a.profile.ryzenadj.clone()) {
            limits = game;
        }
        if limits.is_empty() || secs == 0 {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        tokio::time::sleep(Duration::from_secs(u64::from(secs.max(1)))).await;
        let tool = tool.clone();
        if let Ok(Err(e)) = tokio::task::spawn_blocking(move || tool.apply(&limits)).await {
            tracing::warn!("re-applying ryzenadj limits: {e}");
        }
    }
}
