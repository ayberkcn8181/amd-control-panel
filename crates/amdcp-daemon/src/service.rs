//! The `io.github.amdcp.Daemon1` D-Bus interface.
//!
//! Structured data travels as JSON strings: the GUI already speaks serde, and
//! it keeps the wire API stable while the models evolve. Read methods are open
//! to everyone; every method that changes hardware state goes through polkit.

use std::path::PathBuf;
use std::sync::Arc;

use amdcp_core::gpu::Gpu;
use amdcp_core::model::{
    self, Config, CpuConfig, GameProfile, GpuBackend, GpuConfig, IntegrationStatus, MetricsSnapshot, RyzenAdjConfig,
    RyzenAdjStatus,
};
use amdcp_core::ryzenadj::{RyzenAdj, RyzenAdjInfo};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::{Mutex, RwLock};
use zbus::fdo;
use zbus::message::Header;
use zbus::{Connection, interface};

use crate::apply;
use crate::config;
use crate::dbus_clients::{self, PowerProfilesProxy};
use crate::games;
use crate::integrations;
use crate::lact::Lact;

pub struct Shared {
    pub config_path: PathBuf,
    pub config: Mutex<Config>,
    pub metrics: RwLock<MetricsSnapshot>,
    pub ryzenadj: Option<RyzenAdj>,
    pub ryzenadj_status: RyzenAdjStatus,
    pub ryzenadj_defaults: Option<RyzenAdjInfo>,
    pub ppd: Option<PowerProfilesProxy<'static>>,
    pub lact: Lact,
    /// Game whose profile is applied right now (owned by the game watcher).
    pub active_game: Mutex<Option<games::Applied>>,
    /// Development mode on the session bus: the daemon runs unprivileged, so there is nothing to guard.
    pub skip_polkit: bool,
    /// Connection to the system bus, for polkit and power-profiles-daemon.
    pub system_bus: Connection,
}

pub struct Daemon {
    pub shared: Arc<Shared>,
}

fn to_json<T: Serialize>(value: &T) -> fdo::Result<String> {
    serde_json::to_string(value).map_err(|e| fdo::Error::Failed(e.to_string()))
}

fn from_json<T: DeserializeOwned>(raw: &str) -> fdo::Result<T> {
    serde_json::from_str(raw).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))
}

/// Runs blocking hardware work off the async executor.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> fdo::Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| fdo::Error::Failed(e.to_string()))
}

async fn system_bus_names(bus: &Connection) -> Vec<String> {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(bus).await else { return Vec::new() };
    dbus.list_names().await.map(|names| names.into_iter().map(|n| n.to_string()).collect()).unwrap_or_default()
}

fn gpu_by_slot(slot: &str) -> fdo::Result<Gpu> {
    Gpu::discover()
        .into_iter()
        .find(|g| g.info().pci_slot == slot)
        .ok_or_else(|| fdo::Error::InvalidArgs(format!("no amdgpu device at {slot}")))
}

impl Daemon {
    async fn authorize(&self, header: &Header<'_>) -> fdo::Result<()> {
        if self.shared.skip_polkit {
            return Ok(());
        }
        dbus_clients::authorize(&self.shared.system_bus, header).await
    }

    /// The GPU backend in effect right now (`auto` resolved against LACT's availability).
    async fn gpu_backend(&self) -> fdo::Result<GpuBackend> {
        let requested = self.shared.config.lock().await.integrations.gpu_backend;
        let lact = self.shared.lact.clone();
        blocking(move || integrations::resolve_gpu_backend(requested, &lact)).await
    }

    /// Drops amdcp's own copy of a GPU's settings, writing the file only if one existed.
    async fn forget_gpu(&self, slot: &str) -> fdo::Result<()> {
        if !self.shared.config.lock().await.gpus.contains_key(slot) {
            return Ok(());
        }
        self.save(|c| {
            c.gpus.remove(slot);
        })
        .await
    }

    /// Saves `config` after a mutation succeeded. A failed save is reported but
    /// the hardware change stays in effect.
    async fn save(&self, update: impl FnOnce(&mut Config)) -> fdo::Result<()> {
        let mut cfg = self.shared.config.lock().await;
        update(&mut cfg);
        config::save(&self.shared.config_path, &cfg).map_err(|e| fdo::Error::IOError(format!("saving config: {e}")))
    }
}

#[interface(name = "io.github.amdcp.Daemon1")]
impl Daemon {
    #[zbus(property)]
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    async fn get_system_info(&self) -> fdo::Result<String> {
        let mut info = blocking(model::local_system_info).await?;
        info.daemon_version = Some(env!("CARGO_PKG_VERSION").to_owned());
        info.ryzenadj = self.shared.ryzenadj_status.clone();
        if let Some(p) = &self.shared.ppd {
            info.ppd = dbus_clients::ppd_status(p).await;
        }
        info.gpu_backend = self.gpu_backend().await?;
        let ctx = integrations::Context {
            gpu_backend: info.gpu_backend,
            ppd_available: info.ppd.is_some(),
            bus_names: system_bus_names(&self.shared.system_bus).await,
        };
        let lact = self.shared.lact.clone();
        info.integrations = blocking(move || integrations::detect(&ctx, &lact)).await?;
        info.conflicts =
            info.integrations.iter().filter(|i| i.status == IntegrationStatus::Conflict).map(|i| i.name.clone()).collect();
        to_json(&info)
    }

    async fn get_metrics(&self) -> fdo::Result<String> {
        let mut metrics = self.shared.metrics.read().await.clone();
        metrics.active_game = self.shared.active_game.lock().await.as_ref().map(|a| a.info.clone());
        to_json(&metrics)
    }

    async fn get_state(&self) -> fdo::Result<String> {
        let cfg = self.shared.config.lock().await.clone();
        let mut state = blocking(move || model::local_state(cfg)).await?;
        state.ryzenadj = self.shared.metrics.read().await.ryzenadj.clone();
        state.ryzenadj_defaults = self.shared.ryzenadj_defaults.clone();
        if let Some(p) = &self.shared.ppd {
            state.ppd = dbus_clients::ppd_status(p).await;
        }
        to_json(&state)
    }

    async fn apply_cpu(
        &self,
        config_json: &str,
        #[zbus(header)] header: Header<'_>
    ) -> fdo::Result<()> {
        let cfg: CpuConfig = from_json(config_json)?;
        self.authorize(&header).await?;
        let applied = cfg.clone();
        blocking(move || apply::cpu(&applied)).await?.into_result().map_err(fdo::Error::Failed)?;
        self.save(|c| c.cpu = cfg).await
    }

    async fn reset_cpu(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.authorize(&header).await?;
        let result = blocking(apply::cpu_reset).await?.into_result();
        self.save(|c| c.cpu = CpuConfig::default()).await?;
        result.map_err(fdo::Error::Failed)
    }

    async fn apply_gpu(
        &self,
        pci_slot: &str,
        config_json: &str,
        #[zbus(header)] header: Header<'_>
    ) -> fdo::Result<()> {
        let cfg: GpuConfig = from_json(config_json)?;
        apply::validate_gpu(&cfg).map_err(fdo::Error::InvalidArgs)?;
        let gpu = gpu_by_slot(pci_slot)?;
        self.authorize(&header).await?;
        let slot = pci_slot.to_owned();
        if self.gpu_backend().await? == GpuBackend::Lact {
            // LACT stores and re-applies the settings itself; keeping a copy
            // here would make two tools apply them at boot.
            let (lact, s) = (self.shared.lact.clone(), slot.clone());
            blocking(move || {
                apply::validate_gpu_hardware(&gpu, &cfg)?;
                lact.apply(&s, &cfg)
            })
            .await?
            .map_err(fdo::Error::Failed)?;
            return self.forget_gpu(&slot).await;
        }
        let applied = cfg.clone();
        blocking(move || apply::gpu(&gpu, &applied)).await?.into_result().map_err(fdo::Error::Failed)?;
        self.save(|c| {
            c.gpus.insert(slot, cfg);
        })
        .await
    }

    async fn reset_gpu(
        &self,
        pci_slot: &str,
        #[zbus(header)] header: Header<'_>
    ) -> fdo::Result<()> {
        let gpu = gpu_by_slot(pci_slot)?;
        self.authorize(&header).await?;
        let result = if self.gpu_backend().await? == GpuBackend::Lact {
            let (lact, s) = (self.shared.lact.clone(), pci_slot.to_owned());
            blocking(move || lact.reset(&s)).await?
        } else {
            blocking(move || apply::gpu_reset(&gpu)).await?.into_result()
        };
        self.forget_gpu(pci_slot).await?;
        result.map_err(fdo::Error::Failed)
    }

    async fn apply_ryzen_adj(
        &self,
        config_json: &str,
        #[zbus(header)] header: Header<'_>
    ) -> fdo::Result<()> {
        let cfg: RyzenAdjConfig = from_json(config_json)?;
        cfg.limits.validate().map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        let tool = self.shared.ryzenadj.clone().ok_or_else(|| fdo::Error::NotSupported("ryzenadj is not installed".into()))?;
        self.authorize(&header).await?;
        let limits = cfg.limits.clone();
        blocking(move || apply::ryzenadj(&tool, &limits)).await?.into_result().map_err(fdo::Error::Failed)?;
        self.save(|c| c.ryzenadj = cfg).await
    }

    async fn reset_ryzen_adj(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.authorize(&header).await?;
        // Clear the config first so the re-apply loop stops fighting the firmware.
        self.save(|c| c.ryzenadj = RyzenAdjConfig::default()).await?;
        if let (Some(tool), Some(defaults)) = (self.shared.ryzenadj.clone(), self.shared.ryzenadj_defaults.as_ref()) {
            let limits = apply::ryzenadj_defaults(defaults);
            blocking(move || apply::ryzenadj(&tool, &limits)).await?.into_result().map_err(fdo::Error::Failed)?;
        }
        Ok(())
    }

    /// Changes the power-profiles-daemon profile (`power-saver`, `balanced`, `performance`).
    async fn set_power_profile(
        &self,
        profile: &str,
        #[zbus(header)] header: Header<'_>
    ) -> fdo::Result<()> {
        let ppd = self.shared.ppd.as_ref().ok_or_else(|| fdo::Error::NotSupported("power-profiles-daemon is not running".into()))?;
        self.authorize(&header).await?;
        ppd.set_active_profile(profile).await.map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// Creates or replaces the profile of one game (`steam:413150`, `lutris:<slug>`, ...).
    async fn set_game_profile(&self, id: &str, profile_json: &str, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let profile: GameProfile = from_json(profile_json)?;
        if id.is_empty() || profile.matcher.is_empty() {
            return Err(fdo::Error::InvalidArgs("a game profile needs an id and a Steam app id, folder or process name".into()));
        }
        if let Some(gpu) = &profile.gpu {
            apply::validate_gpu(gpu).map_err(fdo::Error::InvalidArgs)?;
        }
        if let Some(limits) = &profile.ryzenadj {
            limits.validate().map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        }
        self.authorize(&header).await?;
        let id = id.to_owned();
        self.save(|c| {
            c.games.profiles.insert(id, profile);
        })
        .await
    }

    async fn delete_game_profile(&self, id: &str, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.authorize(&header).await?;
        let id = id.to_owned();
        self.save(|c| {
            c.games.profiles.remove(&id);
        })
        .await
    }

    async fn set_games_enabled(&self, enabled: bool, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.authorize(&header).await?;
        self.save(|c| c.games.enabled = enabled).await
    }

    /// Chooses who writes GPU settings: `auto`, `native` or `lact`.
    async fn set_gpu_backend(&self, backend: &str, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let backend: GpuBackend = from_json(&format!("\"{backend}\""))?;
        if backend == GpuBackend::Lact {
            let lact = self.shared.lact.clone();
            if !blocking(move || lact.available()).await? {
                return Err(fdo::Error::NotSupported("LACT daemon (lactd) is not reachable".into()));
            }
        }
        self.authorize(&header).await?;
        self.save(|c| c.integrations.gpu_backend = backend).await
    }

    async fn set_apply_on_boot(
        &self,
        enabled: bool,
        #[zbus(header)] header: Header<'_>
    ) -> fdo::Result<()> {
        self.authorize(&header).await?;
        self.save(|c| c.apply_on_boot = enabled).await
    }
}
