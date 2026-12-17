//! Game library scanner: Steam (native and Flatpak), Lutris and Heroic
//! (Epic, GOG, Amazon). Runs in the GUI because only the user can read
//! their home directory. Everything is best effort: a launcher that is
//! missing or has an unexpected layout simply contributes no games.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use amdcp_core::model::GameEntry;
use serde_json::Value;

/// Steam apps that are tools or media rather than games.
fn is_steam_tool(appid: u32, name: &str) -> bool {
    appid == 228980
        || name.starts_with("Proton")
        || name.starts_with("Steam Linux Runtime")
        || name.starts_with("Steamworks")
        || name.to_lowercase().ends_with("soundtrack")
        || name.ends_with(" OST")
}

/// Quoted strings of a Valve KeyValues (VDF/ACF) text, in order.
fn vdf_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut s = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    if let Some(n) = chars.next() {
                        s.push(n);
                    }
                }
                '"' => break,
                c => s.push(c),
            }
        }
        out.push(s);
    }
    out
}

/// First value following `key` (case-insensitive), e.g. `"name" "Stardew Valley"`.
fn vdf_value(tokens: &[String], key: &str) -> Option<String> {
    tokens.windows(2).find(|w| w[0].eq_ignore_ascii_case(key)).map(|w| w[1].clone())
}

fn steam_roots(home: &Path) -> Vec<PathBuf> {
    let candidates = [
        ".local/share/Steam",
        ".steam/steam",
        ".steam/root",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ".var/app/com.valvesoftware.Steam/data/Steam",
    ];
    let mut seen = HashSet::new();
    candidates
        .iter()
        .filter_map(|c| fs::canonicalize(home.join(c)).ok())
        .filter(|p| p.join("steamapps").is_dir() && seen.insert(p.clone()))
        .collect()
}

/// Portrait art first, then the wide header. Steam has used three cache
/// layouts: `<id>_library_600x900.jpg`, `<id>/library_600x900.jpg`, and
/// (current) `<id>/<hash>/library_capsule.jpg`.
fn steam_cover(root: &Path, appid: u32) -> Option<String> {
    let cache = root.join("appcache/librarycache");
    let dir = cache.join(appid.to_string());
    let subdirs: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    let find = |name: &str| -> Option<PathBuf> {
        std::iter::once(dir.join(name))
            .chain(std::iter::once(cache.join(format!("{appid}_{name}"))))
            .chain(subdirs.iter().map(|s| s.join(name)))
            .find(|p| p.is_file())
    };
    ["library_600x900.jpg", "library_capsule.jpg", "library_header.jpg", "header.jpg"]
        .iter()
        .find_map(|n| find(n))
        .map(|p| p.to_string_lossy().into_owned())
}

fn steam_games(home: &Path, out: &mut Vec<GameEntry>) {
    for root in steam_roots(home) {
        let mut libraries = vec![root.clone()];
        if let Ok(text) = fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
            let tokens = vdf_tokens(&text);
            for w in tokens.windows(2) {
                if w[0].eq_ignore_ascii_case("path") {
                    libraries.push(PathBuf::from(&w[1]));
                }
            }
        }
        let mut seen_libs = HashSet::new();
        for lib in libraries.into_iter().filter(|l| seen_libs.insert(fs::canonicalize(l).unwrap_or(l.clone()))) {
            let Ok(entries) = fs::read_dir(lib.join("steamapps")) else { continue };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(e.path()) else { continue };
                let tokens = vdf_tokens(&text);
                let (Some(appid), Some(title)) =
                    (vdf_value(&tokens, "appid").and_then(|a| a.parse::<u32>().ok()), vdf_value(&tokens, "name"))
                else {
                    continue;
                };
                if is_steam_tool(appid, &title) || out.iter().any(|g| g.steam_app_id == Some(appid)) {
                    continue;
                }
                let install_dir = vdf_value(&tokens, "installdir")
                    .map(|d| lib.join("steamapps/common").join(d).to_string_lossy().into_owned());
                out.push(GameEntry {
                    id: format!("steam:{appid}"),
                    name: title,
                    source: "steam".into(),
                    install_dir,
                    steam_app_id: Some(appid),
                    cover: steam_cover(&root, appid),
                });
            }
        }
    }
}

/// `game: exe:` / `working_dir:` from a Lutris game YAML, without a YAML parser.
fn lutris_yaml_dir(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_game = false;
    let mut exe = None;
    for line in text.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            in_game = line.trim_end() == "game:";
            continue;
        }
        if !in_game {
            continue;
        }
        let l = line.trim();
        if let Some(v) = l.strip_prefix("working_dir:") {
            return Some(v.trim().trim_matches(['"', '\'']).to_owned());
        }
        if let Some(v) = l.strip_prefix("exe:") {
            exe = Some(v.trim().trim_matches(['"', '\'']).to_owned());
        }
    }
    exe.and_then(|e| Path::new(&e).parent().map(|p| p.to_string_lossy().into_owned()))
}

fn lutris_games(home: &Path, out: &mut Vec<GameEntry>) {
    for base in [".local/share/lutris", ".var/app/net.lutris.Lutris/data/lutris"] {
        let base = home.join(base);
        let Ok(db) = rusqlite::Connection::open_with_flags(base.join("pga.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        else {
            continue;
        };
        let Ok(mut stmt) = db.prepare(
            "SELECT slug, name, COALESCE(runner,''), COALESCE(directory,''), COALESCE(configpath,''), \
             COALESCE(service,'') FROM games WHERE installed = 1",
        ) else {
            continue;
        };
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        });
        let Ok(rows) = rows else { continue };
        for (slug, name, runner, directory, configpath, service) in rows.flatten() {
            // Steam games imported into Lutris are already listed from Steam.
            if runner == "steam" || service == "steam" {
                continue;
            }
            let install_dir = Some(directory)
                .filter(|d| !d.is_empty())
                .or_else(|| lutris_yaml_dir(&base.join("games").join(format!("{configpath}.yml"))))
                .or_else(|| lutris_yaml_dir(&home.join(".config/lutris/games").join(format!("{configpath}.yml"))));
            let cover = [base.join("coverart"), home.join(".cache/lutris/coverart")]
                .iter()
                .map(|d| d.join(format!("{slug}.jpg")))
                .find(|p| p.is_file())
                .map(|p| p.to_string_lossy().into_owned());
            out.push(GameEntry { id: format!("lutris:{slug}"), name, source: "lutris".into(), install_dir, steam_app_id: None, cover });
        }
    }
}

fn folder_title(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_owned())
}

fn heroic_games(home: &Path, out: &mut Vec<GameEntry>) {
    for base in [".config/heroic", ".var/app/com.heroicgameslauncher.hgl/config/heroic"] {
        let base = home.join(base);
        let read = |p: &str| fs::read_to_string(base.join(p)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let mut push = |store: &str, app: &str, title: Option<&str>, path: &str| {
            let id = format!("heroic:{store}:{app}");
            if path.is_empty() || out.iter().any(|g| g.id == id) {
                return;
            }
            out.push(GameEntry {
                id,
                name: title.map(str::to_owned).unwrap_or_else(|| folder_title(path)),
                source: "heroic".into(),
                install_dir: Some(path.to_owned()),
                steam_app_id: None,
                cover: None,
            });
        };
        // Epic (legendary): {"AppName": {"title", "install_path"}}
        if let Some(Value::Object(games)) = read("legendaryConfig/legendary/installed.json") {
            for (app, g) in games {
                let path = g.get("install_path").and_then(Value::as_str).unwrap_or_default();
                push("epic", &app, g.get("title").and_then(Value::as_str), path);
            }
        }
        // GOG: {"installed": [{"appName", "install_path"}]}
        if let Some(list) = read("gog_store/installed.json").and_then(|v| v.get("installed").cloned()) {
            for g in list.as_array().into_iter().flatten() {
                let app = g.get("appName").and_then(Value::as_str).unwrap_or_default();
                let path = g.get("install_path").and_then(Value::as_str).unwrap_or_default();
                push("gog", app, g.get("title").and_then(Value::as_str), path);
            }
        }
        // Amazon (nile): [{"id", "path"}]
        if let Some(Value::Array(list)) = read("nile_config/nile/installed.json") {
            for g in list {
                let app = g.get("id").and_then(Value::as_str).unwrap_or_default();
                let path = g.get("path").and_then(Value::as_str).unwrap_or_default();
                push("amazon", app, None, path);
            }
        }
    }
}

pub fn scan(home: &Path) -> Vec<GameEntry> {
    let mut games = Vec::new();
    steam_games(home, &mut games);
    lutris_games(home, &mut games);
    heroic_games(home, &mut games);
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

// ---- falcond profiles ---------------------------------------------------------------

#[derive(serde::Serialize, Default)]
pub struct FalcondInfo {
    pub running: bool,
    /// A `Proton` profile with performance mode: applies to every Proton game.
    pub proton_performance: bool,
    /// Profiles whose process name exists in the game's folder.
    pub matched: Vec<FalcondProfile>,
}

#[derive(serde::Serialize, Clone)]
pub struct FalcondProfile {
    pub name: String,
    pub performance_mode: bool,
    pub file: String,
}

fn conf_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_owned())
    })
}

fn falcond_profiles() -> Vec<FalcondProfile> {
    let mode = fs::read_to_string("/etc/falcond/config.conf")
        .ok()
        .and_then(|t| conf_value(&t, "profile_mode"))
        .filter(|m| m != "none")
        .unwrap_or_default();
    let base = Path::new("/usr/share/falcond/profiles");
    let dirs = [if mode.is_empty() { base.to_path_buf() } else { base.join(&mode) }, base.join("user")];
    let mut out: Vec<FalcondProfile> = Vec::new();
    // User profiles come last and replace system ones with the same name.
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for e in entries.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "conf")) {
            let Ok(text) = fs::read_to_string(e.path()) else { continue };
            let Some(name) = conf_value(&text, "name") else { continue };
            let profile = FalcondProfile {
                performance_mode: conf_value(&text, "performance_mode").is_some_and(|v| v == "true"),
                name,
                file: e.path().to_string_lossy().into_owned(),
            };
            out.retain(|p| !p.name.eq_ignore_ascii_case(&profile.name));
            out.push(profile);
        }
    }
    out
}

/// File names below `dir` (bounded walk, games can hold many files).
fn file_names(dir: &Path, depth: usize, budget: &mut usize, out: &mut HashSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() && depth > 0 {
            file_names(&e.path(), depth - 1, budget, out);
        } else if ft.is_file() {
            out.insert(e.file_name().to_string_lossy().to_lowercase());
        }
    }
}

pub fn falcond_info(install_dir: Option<&str>) -> FalcondInfo {
    let running = std::process::Command::new("systemctl")
        .args(["is-active", "--quiet", "falcond.service"])
        .status()
        .is_ok_and(|s| s.success());
    if !running {
        return FalcondInfo::default();
    }
    let profiles = falcond_profiles();
    let enabled = fs::read_to_string("/etc/falcond/config.conf")
        .ok()
        .and_then(|t| conf_value(&t, "enable_performance_mode"))
        .is_none_or(|v| v == "true");
    let proton_performance =
        enabled && profiles.iter().any(|p| p.name.eq_ignore_ascii_case("proton") && p.performance_mode);
    let mut matched = Vec::new();
    if let Some(dir) = install_dir.filter(|d| !d.is_empty()) {
        let mut names = HashSet::new();
        let mut budget = 20_000;
        file_names(Path::new(dir), 4, &mut budget, &mut names);
        matched = profiles.into_iter().filter(|p| names.contains(&p.name.to_lowercase())).collect();
    }
    FalcondInfo { running, proton_performance, matched }
}

// ---- GameMode -------------------------------------------------------------------------

#[derive(serde::Serialize, Default)]
pub struct GameModeInfo {
    pub installed: bool,
    /// Games currently registered with GameMode (session bus), if reachable.
    pub active_clients: Option<i32>,
    pub desiredgov: Option<String>,
    /// `amd_performance_level` when GPU optimisations are enabled.
    pub gpu_level: Option<String>,
}

fn ini_lookup(files: &[PathBuf], key: &str) -> Option<String> {
    files.iter().find_map(|f| {
        fs::read_to_string(f).ok()?.lines().find_map(|l| {
            let l = l.trim();
            if l.starts_with([';', '#']) {
                return None;
            }
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().to_owned()).filter(|v| !v.is_empty())
        })
    })
}

pub fn gamemode_config(home: &Path) -> GameModeInfo {
    let installed = ["/usr/bin/gamemoded", "/usr/local/bin/gamemoded", "/run/current-system/sw/bin/gamemoded"]
        .iter()
        .any(|p| Path::new(p).exists());
    // Search order from GameMode's README; [gpu] keys are ignored in the user file.
    let all = [home.join(".config/gamemode.ini"), "/etc/gamemode.ini".into(), "/usr/share/gamemode/gamemode.ini".into()];
    let system = &all[1..];
    let gpu_on = ini_lookup(system, "apply_gpu_optimisations").is_some_and(|v| v == "accept-responsibility");
    GameModeInfo {
        installed,
        active_clients: None,
        desiredgov: ini_lookup(&all, "desiredgov"),
        gpu_level: gpu_on.then(|| ini_lookup(system, "amd_performance_level")).flatten(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p amdcp-app -- --ignored --nocapture scan_this_machine`
    #[test]
    #[ignore]
    fn scan_this_machine() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        for g in scan(&home) {
            println!("{:<28} {:<38} {:?} cover={}", g.id, g.name, g.install_dir, g.cover.is_some());
        }
        let f = falcond_info(Some("/games/Example"));
        println!("falcond running={} proton_perf={} matched={}", f.running, f.proton_performance, f.matched.len());
        let gm = gamemode_config(&home);
        println!("gamemode installed={} gov={:?} gpu={:?}", gm.installed, gm.desiredgov, gm.gpu_level);
    }

    #[test]
    fn acf_parsing() {
        let acf = "\"AppState\"\n{\n\t\"appid\"\t\t\"413150\"\n\t\"name\"\t\t\"Stardew \\\"Valley\\\"\"\n\t\"installdir\"\t\t\"Stardew Valley\"\n\t\"UserConfig\"\n\t{\n\t\t\"name\"\t\t\"other\"\n\t}\n}";
        let t = vdf_tokens(acf);
        assert_eq!(vdf_value(&t, "appid").as_deref(), Some("413150"));
        assert_eq!(vdf_value(&t, "name").as_deref(), Some("Stardew \"Valley\""));
        assert_eq!(vdf_value(&t, "installdir").as_deref(), Some("Stardew Valley"));
    }

    #[test]
    fn steam_tools_are_hidden() {
        assert!(is_steam_tool(1493710, "Proton Experimental"));
        assert!(is_steam_tool(1, "Steam Linux Runtime 3.0 (sniper)"));
        assert!(is_steam_tool(2, "In Stars And Time Soundtrack"));
        assert!(!is_steam_tool(413150, "Stardew Valley"));
    }

    #[test]
    fn lutris_yaml() {
        let dir = std::env::temp_dir().join(format!("amdcp-lutris-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("g.yml");
        fs::write(&f, "# comment\ngame:\n  exe: /games/Example/run.sh\nsystem:\n  working_dir: /nope\n").unwrap();
        assert_eq!(lutris_yaml_dir(&f).as_deref(), Some("/games/Example"));
        fs::write(&f, "game:\n  exe: /games/X/x.exe\n  working_dir: /games/X\n").unwrap();
        assert_eq!(lutris_yaml_dir(&f).as_deref(), Some("/games/X"));
        fs::remove_dir_all(dir).unwrap();
    }
}
