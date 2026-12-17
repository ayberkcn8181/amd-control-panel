//! Tauri backend: forwards UI requests to amdcp-daemon over D-Bus. When the
//! daemon is not reachable it falls back to reading the hardware directly,
//! which works for everything except applying settings.

mod games;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use amdcp_core::model::{self, Config, DBUS_NAME, DBUS_PATH, GameEntry, MetricsSampler};
use base64::Engine;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Mutex;
use zbus::proxy;

#[proxy(
    interface = "io.github.amdcp.Daemon1",
    default_service = "io.github.amdcp.Daemon",
    default_path = "/io/github/amdcp/Daemon"
)]
trait Daemon {
    #[zbus(property)]
    fn version(&self) -> zbus::Result<String>;
    fn get_system_info(&self) -> zbus::Result<String>;
    fn get_metrics(&self) -> zbus::Result<String>;
    fn get_state(&self) -> zbus::Result<String>;
    fn apply_cpu(&self, config_json: &str) -> zbus::Result<()>;
    fn reset_cpu(&self) -> zbus::Result<()>;
    fn apply_gpu(&self, pci_slot: &str, config_json: &str) -> zbus::Result<()>;
    fn reset_gpu(&self, pci_slot: &str) -> zbus::Result<()>;
    fn apply_ryzen_adj(&self, config_json: &str) -> zbus::Result<()>;
    fn reset_ryzen_adj(&self) -> zbus::Result<()>;
    fn set_power_profile(&self, profile: &str) -> zbus::Result<()>;
    fn set_apply_on_boot(&self, enabled: bool) -> zbus::Result<()>;
    fn set_gpu_backend(&self, backend: &str) -> zbus::Result<()>;
    fn set_game_profile(&self, id: &str, profile_json: &str) -> zbus::Result<()>;
    fn delete_game_profile(&self, id: &str) -> zbus::Result<()>;
    fn set_games_enabled(&self, enabled: bool) -> zbus::Result<()>;
}

#[proxy(
    interface = "com.feralinteractive.GameMode",
    default_service = "com.feralinteractive.GameMode",
    default_path = "/com/feralinteractive/GameMode"
)]
trait GameMode {
    #[zbus(property)]
    fn client_count(&self) -> zbus::Result<i32>;
}

/// Polkit may show a password prompt while a call is pending.
const CALL_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Default)]
struct Backend {
    proxy: Mutex<Option<DaemonProxy<'static>>>,
    local: Mutex<Option<MetricsSampler>>,
    /// Cover images found by the last scan; the only files `game_cover` serves.
    covers: Mutex<HashSet<String>>,
    session_bus: Mutex<Option<zbus::Connection>>,
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| "HOME is not set".to_owned())
}

impl Backend {
    /// Returns a live proxy, (re)connecting if needed. `AMDCP_SESSION=1`
    /// talks to a development daemon started with `--session`.
    async fn daemon(&self) -> Option<DaemonProxy<'static>> {
        let mut guard = self.proxy.lock().await;
        if let Some(p) = guard.as_ref() {
            if name_has_owner(p).await {
                return Some(p.clone());
            }
            *guard = None;
        }
        let builder = if std::env::var_os("AMDCP_SESSION").is_some() {
            zbus::connection::Builder::session()
        } else {
            zbus::connection::Builder::system()
        };
        let conn = builder.method_timeout(CALL_TIMEOUT).build().await.ok()?;
        let proxy = DaemonProxy::new(&conn).await.ok()?;
        if !name_has_owner(&proxy).await {
            return None;
        }
        *guard = Some(proxy.clone());
        Some(proxy)
    }
}

async fn name_has_owner(p: &DaemonProxy<'_>) -> bool {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(p.inner().connection()).await else { return false };
    let Ok(name) = zbus::names::BusName::try_from(DBUS_NAME) else { return false };
    dbus.name_has_owner(name).await.unwrap_or(false)
}

/// D-Bus errors arrive as `org.freedesktop.DBus.Error.Failed: <message>`;
/// the UI only needs the message.
fn err(e: impl std::fmt::Display) -> String {
    let s = e.to_string();
    match s.split_once(": ") {
        Some((name, msg)) if name.starts_with("org.freedesktop.") || name.starts_with("io.github.") => msg.to_owned(),
        _ => s,
    }
}

fn parse(raw: zbus::Result<String>) -> Result<Value, String> {
    serde_json::from_str(&raw.map_err(err)?).map_err(err)
}

fn json<T: Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(err)
}

const NO_DAEMON: &str = "daemon_unavailable";

#[derive(Serialize)]
struct DaemonStatus {
    connected: bool,
    version: Option<String>,
    path: &'static str,
}

#[tauri::command]
async fn daemon_status(b: tauri::State<'_, Backend>) -> Result<DaemonStatus, String> {
    let proxy = b.daemon().await;
    let version = match &proxy {
        Some(p) => p.version().await.ok(),
        None => None,
    };
    Ok(DaemonStatus { connected: proxy.is_some(), version, path: DBUS_PATH })
}

#[tauri::command]
async fn get_system(b: tauri::State<'_, Backend>) -> Result<Value, String> {
    match b.daemon().await {
        Some(p) => parse(p.get_system_info().await),
        None => json(&tokio_blocking(model::local_system_info).await?),
    }
}

#[tauri::command]
async fn get_metrics(b: tauri::State<'_, Backend>) -> Result<Value, String> {
    if let Some(p) = b.daemon().await {
        // Drop the local sampler so it starts fresh if the daemon goes away again.
        b.local.lock().await.take();
        return parse(p.get_metrics().await);
    }
    let mut local = b.local.lock().await;
    let sampler = local.get_or_insert_with(MetricsSampler::new);
    json(&sampler.sample())
}

#[tauri::command]
async fn get_state(b: tauri::State<'_, Backend>) -> Result<Value, String> {
    match b.daemon().await {
        Some(p) => parse(p.get_state().await),
        None => json(&tokio_blocking(|| model::local_state(Config::default())).await?),
    }
}

async fn tokio_blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(err)
}

macro_rules! daemon_call {
    ($b:expr, |$p:ident| $call:expr) => {{
        let $p = $b.daemon().await.ok_or(NO_DAEMON)?;
        $call.await.map_err(err)
    }};
}

#[tauri::command]
async fn apply_cpu(b: tauri::State<'_, Backend>, config: Value) -> Result<(), String> {
    daemon_call!(b, |p| p.apply_cpu(&config.to_string()))
}

#[tauri::command]
async fn reset_cpu(b: tauri::State<'_, Backend>) -> Result<(), String> {
    daemon_call!(b, |p| p.reset_cpu())
}

#[tauri::command]
async fn apply_gpu(b: tauri::State<'_, Backend>, pci_slot: String, config: Value) -> Result<(), String> {
    daemon_call!(b, |p| p.apply_gpu(&pci_slot, &config.to_string()))
}

#[tauri::command]
async fn reset_gpu(b: tauri::State<'_, Backend>, pci_slot: String) -> Result<(), String> {
    daemon_call!(b, |p| p.reset_gpu(&pci_slot))
}

#[tauri::command]
async fn apply_ryzenadj(b: tauri::State<'_, Backend>, config: Value) -> Result<(), String> {
    daemon_call!(b, |p| p.apply_ryzen_adj(&config.to_string()))
}

#[tauri::command]
async fn reset_ryzenadj(b: tauri::State<'_, Backend>) -> Result<(), String> {
    daemon_call!(b, |p| p.reset_ryzen_adj())
}

#[tauri::command]
async fn set_power_profile(b: tauri::State<'_, Backend>, profile: String) -> Result<(), String> {
    daemon_call!(b, |p| p.set_power_profile(&profile))
}

#[tauri::command]
async fn set_apply_on_boot(b: tauri::State<'_, Backend>, enabled: bool) -> Result<(), String> {
    daemon_call!(b, |p| p.set_apply_on_boot(enabled))
}

#[tauri::command]
async fn set_gpu_backend(b: tauri::State<'_, Backend>, backend: String) -> Result<(), String> {
    daemon_call!(b, |p| p.set_gpu_backend(&backend))
}

#[tauri::command]
async fn set_game_profile(b: tauri::State<'_, Backend>, id: String, profile: Value) -> Result<(), String> {
    daemon_call!(b, |p| p.set_game_profile(&id, &profile.to_string()))
}

#[tauri::command]
async fn delete_game_profile(b: tauri::State<'_, Backend>, id: String) -> Result<(), String> {
    daemon_call!(b, |p| p.delete_game_profile(&id))
}

#[tauri::command]
async fn set_games_enabled(b: tauri::State<'_, Backend>, enabled: bool) -> Result<(), String> {
    daemon_call!(b, |p| p.set_games_enabled(enabled))
}

#[tauri::command]
async fn scan_games(b: tauri::State<'_, Backend>) -> Result<Vec<GameEntry>, String> {
    let home = home()?;
    let games = tokio_blocking(move || games::scan(&home)).await?;
    *b.covers.lock().await = games.iter().filter_map(|g| g.cover.clone()).collect();
    Ok(games)
}

/// Returns a cover image as a data URL. Only paths from the last scan are served.
#[tauri::command]
async fn game_cover(b: tauri::State<'_, Backend>, path: String) -> Result<String, String> {
    if !b.covers.lock().await.contains(&path) {
        return Err("unknown cover".into());
    }
    let mime = if path.ends_with(".png") { "image/png" } else { "image/jpeg" };
    let bytes = tokio_blocking(move || std::fs::read(path)).await?.map_err(err)?;
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

#[tauri::command]
async fn falcond_info(install_dir: Option<String>) -> Result<games::FalcondInfo, String> {
    tokio_blocking(move || games::falcond_info(install_dir.as_deref())).await
}

#[tauri::command]
async fn gamemode_status(b: tauri::State<'_, Backend>) -> Result<games::GameModeInfo, String> {
    let home = home()?;
    let mut info = tokio_blocking(move || games::gamemode_config(&home)).await?;
    if !info.installed {
        return Ok(info);
    }
    let mut guard = b.session_bus.lock().await;
    if guard.is_none() {
        *guard = zbus::Connection::session().await.ok();
    }
    if let Some(conn) = guard.as_ref() {
        // Only ask a running instance; a property read would otherwise D-Bus-activate gamemoded.
        let running = match zbus::fdo::DBusProxy::new(conn).await {
            Ok(dbus) => match zbus::names::BusName::try_from("com.feralinteractive.GameMode") {
                Ok(name) => dbus.name_has_owner(name).await.unwrap_or(false),
                Err(_) => false,
            },
            Err(_) => false,
        };
        info.active_clients = if running {
            match GameModeProxy::new(conn).await {
                Ok(p) => p.client_count().await.ok(),
                Err(_) => None,
            }
        } else {
            Some(0)
        };
    }
    Ok(info)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // WebKitGTK's DMA-BUF renderer shows a blank window on some hybrid
    // NVIDIA laptops; the compositing fallback is reliable everywhere.
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: called before any other thread exists.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    tauri::Builder::default()
        .manage(Backend::default())
        .invoke_handler(tauri::generate_handler![
            daemon_status,
            get_system,
            get_metrics,
            get_state,
            apply_cpu,
            reset_cpu,
            apply_gpu,
            reset_gpu,
            apply_ryzenadj,
            reset_ryzenadj,
            set_power_profile,
            set_apply_on_boot,
            set_gpu_backend,
            set_game_profile,
            delete_game_profile,
            set_games_enabled,
            scan_games,
            game_cover,
            falcond_info,
            gamemode_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running AMD Control Panel");
}
