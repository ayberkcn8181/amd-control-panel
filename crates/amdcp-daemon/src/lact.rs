//! Client for the LACT daemon (`lactd`) socket API.
//!
//! When LACT is installed, amdcp writes GPU settings through it instead of
//! sysfs, so both tools agree on one configuration and LACT keeps re-applying
//! it. Protocol: newline-delimited JSON on `/run/lactd.sock`,
//! `{"command": ..., "args": ...}` → `{"status": "ok"|"error", "data": ...}`.
//! Config changes are pending until `confirm_pending_config`, otherwise LACT
//! reverts them after a few seconds.
//!
//! Configs are handled as raw JSON so fields amdcp does not know about (fan
//! curves, NVIDIA options, newer LACT additions) pass through untouched.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use amdcp_core::model::GpuConfig;
use serde_json::{Map, Value, json};

const DEFAULT_SOCKET: &str = "/run/lactd.sock";
const TIMEOUT: Duration = Duration::from_secs(5);

/// LACT config keys that amdcp's GPU page controls. Everything else in the
/// config belongs to LACT and is preserved.
const OWNED_KEYS: [&str; 7] = [
    "performance_level",
    "power_profile_mode_index",
    "min_core_clock",
    "max_core_clock",
    "max_memory_clock",
    "voltage_offset",
    "power_cap",
];

#[derive(Debug, Clone)]
pub struct Lact {
    socket: PathBuf,
}

impl Default for Lact {
    fn default() -> Self {
        Self { socket: std::env::var_os("AMDCP_LACT_SOCKET").map(PathBuf::from).unwrap_or_else(|| DEFAULT_SOCKET.into()) }
    }
}

struct Conn {
    reader: BufReader<UnixStream>,
}

impl Conn {
    fn request(&mut self, command: &str, args: Option<Value>) -> Result<Value, String> {
        let mut req = json!({ "command": command });
        if let Some(args) = args {
            req["args"] = args;
        }
        let mut line = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        line.push('\n');
        self.reader.get_mut().write_all(line.as_bytes()).map_err(|e| format!("LACT: {e}"))?;
        let mut reply = String::new();
        self.reader.read_line(&mut reply).map_err(|e| format!("LACT: {e}"))?;
        let reply: Value = serde_json::from_str(&reply).map_err(|e| format!("LACT: invalid reply: {e}"))?;
        match reply.get("status").and_then(Value::as_str) {
            Some("ok") => Ok(reply.get("data").cloned().unwrap_or(Value::Null)),
            _ => Err(format!("LACT: {}", error_text(reply.get("data")))),
        }
    }
}

/// LACT errors are either a string or a `{description, source}` chain.
fn error_text(data: Option<&Value>) -> String {
    let mut parts = Vec::new();
    let mut cur = data;
    while let Some(v) = cur {
        match v {
            Value::String(s) => {
                parts.push(s.clone());
                break;
            }
            Value::Object(o) => {
                if let Some(d) = o.get("description").and_then(Value::as_str) {
                    parts.push(d.to_owned());
                }
                cur = o.get("source").filter(|s| !s.is_null());
            }
            _ => break,
        }
    }
    if parts.is_empty() { "request failed".to_owned() } else { parts.join(": ") }
}

impl Lact {
    fn connect(&self) -> Result<Conn, String> {
        let stream = UnixStream::connect(&self.socket).map_err(|e| format!("LACT ({}): {e}", self.socket.display()))?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
        Ok(Conn { reader: BufReader::new(stream) })
    }

    pub fn available(&self) -> bool {
        self.connect().and_then(|mut c| c.request("ping", None)).is_ok()
    }

    pub fn version(&self) -> Option<String> {
        let info = self.connect().ok()?.request("system_info", None).ok()?;
        info.get("version").and_then(Value::as_str).map(str::to_owned)
    }

    /// LACT ids look like `1002:1900-1043:3A38-0000:65:00.0`; the PCI slot is the suffix.
    fn device_id(conn: &mut Conn, pci_slot: &str) -> Result<String, String> {
        let devices = conn.request("list_devices", None)?;
        devices
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d.get("id").and_then(Value::as_str))
            .find(|id| id.to_ascii_lowercase().ends_with(&format!("-{}", pci_slot.to_ascii_lowercase())))
            .map(str::to_owned)
            .ok_or_else(|| format!("LACT does not list a GPU at {pci_slot}"))
    }

    fn get_config(conn: &mut Conn, id: &str) -> Result<Map<String, Value>, String> {
        match conn.request("get_gpu_config", Some(json!({ "id": id })))? {
            Value::Object(map) => Ok(map),
            Value::Null => Ok(Map::new()),
            other => Err(format!("LACT: unexpected config {other}")),
        }
    }

    fn set_config(conn: &mut Conn, id: &str, config: Map<String, Value>) -> Result<(), String> {
        conn.request("set_gpu_config", Some(json!({ "id": id, "config": config })))?;
        // Without confirmation LACT rolls the change back after its timeout.
        conn.request("confirm_pending_config", Some(json!({ "command": "confirm" })))?;
        Ok(())
    }

    /// Whether LACT holds non-default settings for this GPU, i.e. would apply its own values.
    pub fn manages(&self, pci_slot: &str) -> bool {
        let Ok(mut conn) = self.connect() else { return false };
        let Ok(id) = Self::device_id(&mut conn, pci_slot) else { return false };
        Self::get_config(&mut conn, &id).is_ok_and(|c| has_effective_settings(&c))
    }

    /// Replaces the amdcp-owned part of LACT's config for this GPU with `cfg`.
    pub fn apply(&self, pci_slot: &str, cfg: &GpuConfig) -> Result<(), String> {
        let mut conn = self.connect()?;
        let id = Self::device_id(&mut conn, pci_slot)?;
        let mut config = Self::get_config(&mut conn, &id)?;
        merge(&mut config, cfg);
        Self::set_config(&mut conn, &id, config)
    }

    /// Sets only the fields that are `Some` in `cfg`, leaving the rest of LACT's
    /// config as it is (used for game profiles, which override a few values).
    pub fn apply_partial(&self, pci_slot: &str, cfg: &GpuConfig) -> Result<(), String> {
        let mut conn = self.connect()?;
        let id = Self::device_id(&mut conn, pci_slot)?;
        let mut config = Self::get_config(&mut conn, &id)?;
        overlay(&mut config, cfg);
        Self::set_config(&mut conn, &id, config)
    }

    /// The raw LACT config for this GPU, to restore later with [`Lact::restore`].
    pub fn snapshot(&self, pci_slot: &str) -> Result<Map<String, Value>, String> {
        let mut conn = self.connect()?;
        let id = Self::device_id(&mut conn, pci_slot)?;
        Self::get_config(&mut conn, &id)
    }

    pub fn restore(&self, pci_slot: &str, config: Map<String, Value>) -> Result<(), String> {
        let mut conn = self.connect()?;
        let id = Self::device_id(&mut conn, pci_slot)?;
        let mut config = config;
        // An empty snapshot means "LACT had nothing": return the GPU to automatic.
        if !has_effective_settings(&config) {
            config.insert("performance_level".into(), json!("auto"));
        }
        Self::set_config(&mut conn, &id, config)
    }

    /// Drops amdcp-owned settings; LACT restores the driver defaults for them.
    pub fn reset(&self, pci_slot: &str) -> Result<(), String> {
        let mut conn = self.connect()?;
        let id = Self::device_id(&mut conn, pci_slot)?;
        let mut config = Self::get_config(&mut conn, &id)?;
        merge(&mut config, &GpuConfig::default());
        config.insert("performance_level".into(), json!("auto"));
        Self::set_config(&mut conn, &id, config)
    }
}

/// A config left behind by a reset (`performance_level: auto`, fan control
/// off) changes nothing, so it does not count as LACT managing the GPU.
fn has_effective_settings(config: &Map<String, Value>) -> bool {
    config.iter().any(|(key, value)| match (key.as_str(), value) {
        (_, Value::Null | Value::Bool(false)) => false,
        ("performance_level", Value::String(s)) => s != "auto",
        (_, Value::Object(o)) => !o.is_empty(),
        (_, Value::Array(a)) => !a.is_empty(),
        _ => true,
    })
}

/// Sets the owned keys that are `Some` in `cfg`, keeping every other key.
fn overlay(config: &mut Map<String, Value>, cfg: &GpuConfig) {
    let mut set = |key: &str, value: Option<Value>| {
        if let Some(v) = value {
            config.insert(key.to_owned(), v);
        }
    };
    set("performance_level", cfg.performance_level.map(|l| json!(l)));
    set("power_profile_mode_index", cfg.power_profile.map(|i| json!(i)));
    set("min_core_clock", cfg.sclk_min_mhz.map(|v| json!(v)));
    set("max_core_clock", cfg.sclk_max_mhz.map(|v| json!(v)));
    set("max_memory_clock", cfg.mclk_max_mhz.map(|v| json!(v)));
    set("voltage_offset", cfg.voltage_offset_mv.map(|v| json!(v)));
    set("power_cap", cfg.power_cap_watts.map(|v| json!(v)));
}

/// Writes `cfg` into a LACT config: owned keys are set when `Some` and removed
/// when `None` (the UI always sends the complete desired state).
fn merge(config: &mut Map<String, Value>, cfg: &GpuConfig) {
    for key in OWNED_KEYS {
        config.remove(key);
    }
    overlay(config, cfg);
}

#[cfg(test)]
mod tests {
    use super::*;
    use amdcp_core::gpu::PerformanceLevel;
    use std::os::unix::net::UnixListener;

    #[test]
    fn merge_keeps_foreign_keys() {
        let mut config: Map<String, Value> = serde_json::from_str(
            r#"{"fan_control_enabled":true,"fan_control_settings":{"mode":"curve"},"max_core_clock":2000,"power_cap":100.0}"#,
        )
        .unwrap();
        merge(
            &mut config,
            &GpuConfig { performance_level: Some(PerformanceLevel::Manual), sclk_max_mhz: Some(2400), ..Default::default() },
        );
        assert_eq!(config["fan_control_enabled"], json!(true));
        assert_eq!(config["fan_control_settings"]["mode"], json!("curve"));
        assert_eq!(config["performance_level"], json!("manual"));
        assert_eq!(config["max_core_clock"], json!(2400));
        assert!(!config.contains_key("power_cap"), "unset owned keys are cleared");
    }

    /// Runs a fake lactd that answers from a script and records the requests.
    fn fake_lactd(replies: Vec<&'static str>) -> (Lact, std::thread::JoinHandle<Vec<Value>>) {
        let dir = std::env::temp_dir().join(format!("amdcp-lact-{}-{}", std::process::id(), replies.len()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("lactd.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut seen = Vec::new();
            for reply in replies {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                seen.push(serde_json::from_str(&line).unwrap());
                reader.get_mut().write_all(format!("{reply}\n").as_bytes()).unwrap();
            }
            seen
        });
        (Lact { socket }, handle)
    }

    #[test]
    fn apply_sets_and_confirms() {
        let (lact, server) = fake_lactd(vec![
            r#"{"status":"ok","data":[{"id":"1002:1900-1043:3A38-0000:65:00.0","name":"780M"}]}"#,
            r#"{"status":"ok","data":{"fan_control_enabled":false}}"#,
            r#"{"status":"ok","data":5}"#,
            r#"{"status":"ok","data":null}"#,
        ]);
        lact.apply("0000:65:00.0", &GpuConfig { performance_level: Some(PerformanceLevel::High), ..Default::default() }).unwrap();
        let seen = server.join().unwrap();
        assert_eq!(seen[1]["args"]["id"], json!("1002:1900-1043:3A38-0000:65:00.0"));
        assert_eq!(seen[2]["command"], json!("set_gpu_config"));
        assert_eq!(seen[2]["args"]["config"]["performance_level"], json!("high"));
        assert_eq!(seen[2]["args"]["config"]["fan_control_enabled"], json!(false));
        assert_eq!(seen[3], json!({"command":"confirm_pending_config","args":{"command":"confirm"}}));
    }

    #[test]
    fn overlay_keeps_unset_owned_keys() {
        let mut config: Map<String, Value> = serde_json::from_str(r#"{"max_core_clock":2400,"power_cap":30.0}"#).unwrap();
        overlay(&mut config, &GpuConfig { performance_level: Some(PerformanceLevel::High), ..Default::default() });
        assert_eq!(config["max_core_clock"], json!(2400));
        assert_eq!(config["performance_level"], json!("high"));
    }

    #[test]
    fn reset_leftovers_are_not_effective() {
        let leftover: Map<String, Value> = serde_json::from_str(r#"{"fan_control_enabled":false,"performance_level":"auto"}"#).unwrap();
        assert!(!has_effective_settings(&leftover));
        let tuned: Map<String, Value> = serde_json::from_str(r#"{"performance_level":"auto","max_core_clock":2400}"#).unwrap();
        assert!(has_effective_settings(&tuned));
    }

    #[test]
    fn structured_error_chain() {
        let data = json!({"description":"Failed to deserialize","source":{"description":"unknown variant `bogus`","source":null}});
        assert_eq!(error_text(Some(&data)), "Failed to deserialize: unknown variant `bogus`");
    }

    #[test]
    fn errors_are_reported() {
        let (lact, server) = fake_lactd(vec![r#"{"status":"error","data":"device not found"}"#]);
        let err = lact.apply("0000:65:00.0", &GpuConfig::default()).unwrap_err();
        assert!(err.contains("device not found"), "{err}");
        server.join().unwrap();
    }
}
