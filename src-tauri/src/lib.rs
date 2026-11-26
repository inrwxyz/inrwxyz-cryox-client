//! CRYOX CLIENT — 100% Native Rust + Tauri v2 backend.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub mod accounts;
pub mod code_access;
pub mod content_watch;
pub mod discord;
pub mod dpapi;
pub mod horizon;
pub mod hud;
pub mod installer;
pub mod java;
pub mod launcher;
pub mod loaders;
pub mod modrinth;
pub mod modrinth_ext;
pub mod msauth;
pub mod perf;
pub mod playit;
pub mod playit_ext;
pub mod profiles;
pub mod servers;
pub mod settings;
pub mod system;
pub mod versions;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

struct AppClosing(AtomicBool);

fn shared_http_client() -> &'static reqwest::Client {
    static HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("Cryox-Client-Launcher/1.0.0")
            .connect_timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

pub async fn restart_server_by_id(
    app: AppHandle,
    id: &str,
    settings: &Value,
) -> Result<Value, String> {
    let _ = servers::stop_server(id);
    for _ in 0..120 {
        match servers::runtime_status(id).as_deref() {
            None | Some("offline") => break,
            _ => tokio::time::sleep(Duration::from_millis(500)).await,
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
    let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
    let java_dir = settings.get("javaDir").and_then(|s| s.as_str()).unwrap_or(".");
    servers::start_server(app, game_data_dir, config_dir, java_dir, id)
        .await
        .map(|s| json!(s))
}

fn emit_access_state(app: &AppHandle) {
    let _ = app.emit("inex-event", json!({
        "channel": "event:access-state",
        "data": code_access::get_status()
    }));
}

/// UI -> native Rust command dispatcher (`window.inexAPI`).
#[tauri::command]
async fn inex_invoke(
    app: AppHandle,
    channel: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    // Native Rust fast-paths
    match channel.as_str() {
        "get-bootstrap-state" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            let java_dir_str = settings.get("javaDir").and_then(|s| s.as_str()).unwrap_or(".");

            let profiles_state = profiles::list_profiles(config_dir_str, game_data_dir_str);
            let accounts_state = accounts::list_accounts(config_dir_str);
            let java_runtimes = java::detect_installed_runtimes(&PathBuf::from(java_dir_str));
            let show_snaps = settings.get("showSnapshots").and_then(|b| b.as_bool()).unwrap_or(false);
            let versions_data = versions::list_versions(&PathBuf::from(config_dir_str), show_snaps, false).await;
            let discord_status = discord::get_status();

            return Ok(json!({
                "settings": settings,
                "profilesState": profiles_state,
                "accountsState": accounts_state,
                "javaRuntimes": java_runtimes,
                "versionsData": versions_data,
                "runningProfileIds": launcher::get_running_profiles(),
                "discordStatus": discord_status
            }));
        }
        "servers:memory" => {
            return Ok(system::get_system_memory());
        }
        "settings:get" => {
            let mgr = settings::SettingsManager::new();
            return Ok(mgr.get_settings());
        }
        "settings:update" => {
            if let Some(partial) = args.first() {
                let mgr = settings::SettingsManager::new();
                let before = discord::rpc_enabled();
                let res = mgr.update_settings(partial);
                if before != discord::rpc_enabled() {
                    discord::apply_enabled_change(); // Discord on/off switch applies right away
                }
                return Ok(res);
            }
        }
        "settings:reset" => {
            let mgr = settings::SettingsManager::new();
            let res = mgr.reset_settings();
            return Ok(res);
        }
        "versions:list" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let config_dir = PathBuf::from(config_dir_str);
            let opts = args.first();
            let include_snapshots = opts.and_then(|a| a.get("includeSnapshots")).and_then(|b| b.as_bool()).unwrap_or(false)
                || settings.get("showSnapshots").and_then(|b| b.as_bool()).unwrap_or(false);
            let force_refresh = opts.and_then(|a| a.get("forceRefresh")).and_then(|b| b.as_bool()).unwrap_or(false);
            return Ok(versions::list_versions(&config_dir, include_snapshots, force_refresh).await);
        }
        "loaders:supported" => {
            let mc_version = args.first().and_then(|v| v.as_str()).unwrap_or("1.21.4");
            let supported = loaders::get_supported_loaders(shared_http_client(), mc_version).await;
            return Ok(json!(supported));
        }
        "profiles:list" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            return Ok(json!(profiles::list_profiles(config_dir_str, game_data_dir_str)));
        }
        "profiles:create" => {
            if let Some(payload) = args.first().cloned() {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let max_ram = settings.get("maxRamMB").and_then(|v| v.as_u64()).unwrap_or(16384) as u32;
                let def_ram = settings.get("defaultRamMB").and_then(|v| v.as_u64()).unwrap_or(4096) as u32;
                let created = profiles::create_profile(config_dir_str, game_data_dir_str, payload, max_ram, def_ram)?;
                // Performance Pack installs in the background so creating a profile stays instant.
                let pp = created.get("profile").cloned().unwrap_or(Value::Null);
                if pp.get("perfPackEnabled").and_then(|b| b.as_bool()).unwrap_or(false) {
                    let pid = pp.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let gdir = pp.get("gameDir").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let mcv = pp.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let ldr = pp.get("loader").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let app_bg = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = modrinth_ext::install_performance_pack(&app_bg, &pid, &gdir, &mcv, &ldr, None).await;
                    });
                }
                return Ok(created);
            }
        }
        "profiles:update" => {
            if let (Some(id_val), Some(updates)) = (args.get(0), args.get(1)) {
                if let Some(id) = id_val.as_str() {
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                    let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                    let max_ram = settings.get("maxRamMB").and_then(|v| v.as_u64()).unwrap_or(16384) as u32;
                    return profiles::update_profile(config_dir_str, game_data_dir_str, id, updates.clone(), max_ram);
                }
            }
        }
        "profiles:delete" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return profiles::delete_profile(config_dir_str, game_data_dir_str, id).map(|s| json!(s));
            }
        }
        "profiles:setActive" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let res = profiles::set_active_profile(config_dir_str, game_data_dir_str, id).map(|s| json!(s));
                discord::refresh_menu_presence();
                return res;
            }
        }
        "profiles:openFolder" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let p_state = profiles::list_profiles(config_dir_str, game_data_dir_str);
                if let Some(p) = p_state.profiles.iter().find(|p| p.id == id) {
                    profiles::open_profile_folder(&p.game_dir)?;
                    return Ok(json!({ "success": true }));
                }
            }
        }
        "accounts:list" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            return Ok(json!(accounts::list_accounts(config_dir_str)));
        }
        "accounts:setActive" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                return accounts::set_active_account(config_dir_str, id).map(|res| json!(res));
            }
        }
        "accounts:addLocal" => {
            if let Some(name) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                return accounts::add_local_account(config_dir_str, name).map(|res| json!(res));
            }
        }
        "accounts:remove" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                return accounts::remove_account(config_dir_str, id).map(|res| json!(res));
            }
        }
        "skins:addSlot" => {
            let name = args.first().and_then(|v| v.as_str());
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            return accounts::add_skin_slot(config_dir_str, name).map(|res| json!(res));
        }
        "skins:updateSlot" => {
            if let (Some(slot_id_val), Some(patch)) = (args.get(0), args.get(1)) {
                if let Some(slot_id) = slot_id_val.as_str() {
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                    return accounts::update_skin_slot(config_dir_str, slot_id, patch.clone()).map(|res| json!(res));
                }
            }
        }
        "skins:deleteSlot" => {
            if let Some(slot_id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                return accounts::delete_skin_slot(config_dir_str, slot_id).map(|res| json!(res));
            }
        }
        "content:search" => {
            let client = shared_http_client().clone();
            let empty = json!({});
            let opts = args.first().unwrap_or(&empty);
            let pid = opts.get("profileId").and_then(|v| v.as_str()).unwrap_or("");
            let ptype = opts.get("projectType").and_then(|v| v.as_str()).unwrap_or("mod");
            // the search and the "what is already in this profile" scan run side by side
            return Ok(match modrinth_ext::find_profile(pid) {
                Ok(profile) => {
                    // like x_client: results are ALWAYS locked to the profile's Minecraft version (+ loader for mods / modpacks)
                    let mod_like = ptype == "mod" || ptype == "modpack";
                    if mod_like && profile.loader == "vanilla" {
                        return Ok(json!({
                            "hits": [], "totalHits": 0, "offset": 0,
                            "limit": opts.get("limit").cloned().unwrap_or(json!(20)),
                            "vanillaLocked": true,
                            "message": "Vanilla profiles cannot install mods or modpacks as per official vanilla rules.",
                            "profileFilter": { "version": profile.version, "loader": "vanilla" }
                        }));
                    }
                    let mut locked = opts.clone();
                    let empty_field = |o: &Value, k: &str| o.get(k).and_then(|v| v.as_str()).map(|t| t.trim().is_empty()).unwrap_or(true);
                    if empty_field(&locked, "version") {
                        locked["version"] = json!(profile.version);
                    }
                    if mod_like && empty_field(&locked, "loader") {
                        locked["loader"] = json!(profile.loader);
                    }
                    let (mut res, _) = tokio::join!(
                        modrinth::search_projects(&client, &locked),
                        modrinth_ext::sync_installed_content(&profile, ptype)
                    );
                    res["profileFilter"] = json!({ "version": profile.version, "loader": profile.loader });
                    modrinth::mark_installed(&mut res, &profile.game_dir, ptype);
                    res
                }
                Err(_) => modrinth::search_projects(&client, opts).await,
            });
        }
        "content:syncInstalled" => {
            let pid = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let ptype = args.get(1).and_then(|v| v.as_str()).unwrap_or("mod");
            let profile = modrinth_ext::find_profile(pid)?;
            modrinth_ext::sync_installed_content(&profile, ptype).await;
            let (project_ids, local_ids) = modrinth::installed_sets(&profile.game_dir, ptype);
            return Ok(json!({
                "items": modrinth::list_installed_content(&profile.game_dir, ptype),
                "projectIds": project_ids,
                "localIds": local_ids
            }));
        }
        "content:watch" => {
            let pid = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let profile = modrinth_ext::find_profile(pid)?;
            content_watch::watch_profile(app.clone(), profile.id.clone(), profile.game_dir.clone())?;
            return Ok(json!({ "watching": true }));
        }
        "content:listInstalled" => {
            let profile_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let p_type = args.get(1).and_then(|v| v.as_str()).unwrap_or("mod");
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            let p_state = profiles::list_profiles(config_dir_str, game_data_dir_str);
            if let Some(p) = p_state.profiles.iter().find(|p| p.id == profile_id) {
                return Ok(json!(modrinth::list_installed_content(&p.game_dir, p_type)));
            }
            return Ok(json!([]));
        }
        "content:toggle" => {
            if let Some(opts) = args.first() {
                let profile_id = opts.get("profileId").and_then(|v| v.as_str()).unwrap_or("");
                let file_name = opts.get("fileName").and_then(|v| v.as_str()).unwrap_or("");
                let p_type = opts.get("projectType").and_then(|v| v.as_str()).unwrap_or("mod");
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let p_state = profiles::list_profiles(config_dir_str, game_data_dir_str);
                if let Some(p) = p_state.profiles.iter().find(|p| p.id == profile_id) {
                    return modrinth::toggle_installed_content(&p.game_dir, file_name, p_type);
                }
            }
        }
        "content:remove" => {
            if let Some(opts) = args.first() {
                let profile_id = opts.get("profileId").and_then(|v| v.as_str()).unwrap_or("");
                let file_name = opts.get("fileName").and_then(|v| v.as_str()).unwrap_or("");
                let p_type = opts.get("projectType").and_then(|v| v.as_str()).unwrap_or("mod");
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let p_state = profiles::list_profiles(config_dir_str, game_data_dir_str);
                if let Some(p) = p_state.profiles.iter().find(|p| p.id == profile_id) {
                    return modrinth::remove_installed_content(&p.game_dir, file_name, p_type);
                }
            }
        }
        "clipboard:writeText" => {
            let text = args.first().and_then(|v| v.as_str()).unwrap_or("").to_string();
            write_clipboard_text(&text)?;
            return Ok(Value::Null);
        }
        "shell:openExternal" => {
            let clean = args.first().and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let lower = clean.to_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                app.opener()
                    .open_url(clean.as_str(), None::<&str>)
                    .map_err(|e| e.to_string())?;
                return Ok(json!({ "opened": true }));
            }
            return Err("Invalid external URL.".to_string());
        }
        "discord:status" => {
            return Ok(json!(discord::get_status()));
        }
        "rust:listVersions" | "listRustVersions" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            return horizon::list_versions(config_dir, game_data_dir).await;
        }
        "rust:install" | "installRust" => {
            let payload = args.first().cloned().unwrap_or(Value::Null);
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            return horizon::install_version(app.clone(), game_data_dir, &payload).await;
        }
        "rust:launch" | "launchRust" => {
            let payload = args.first().cloned().unwrap_or(Value::Null);
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            return horizon::launch_profile(app.clone(), config_dir, game_data_dir, &payload).await;
        }
        "rust:openFolder" | "openRustFolder" => {
            let profile_id = args.first().and_then(|v| v.as_str()).unwrap_or("default");
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            let instance_dir = horizon::get_instances_dir(game_data_dir).join(profile_id);
            let _ = std::fs::create_dir_all(&instance_dir);
            let _ = std::process::Command::new("explorer").arg(&instance_dir).spawn();
            return Ok(json!({ "success": true, "path": instance_dir.to_string_lossy() }));
        }
        "shell:openDir" => {
            if let Some(key) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let install_dir = settings.get("installDir").and_then(|s| s.as_str()).unwrap_or(".");
                let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                let java_dir = settings.get("javaDir").and_then(|s| s.as_str()).unwrap_or(".");

                let hud_mods = PathBuf::from(config_dir).join("hud-mods").to_string_lossy().to_string();
                let target = match key {
                    "gameDataDir" => game_data_dir,
                    "installDir" => install_dir,
                    "configDir" => config_dir,
                    "javaDir" => java_dir,
                    "hudModsDir" => &hud_mods,
                    _ => game_data_dir,
                };
                let _ = std::fs::create_dir_all(target);
                let _ = Command::new("explorer").arg(target).spawn();
                return Ok(json!({ "opened": true }));
            }
        }
        "profile:launch" => {
            let profile_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let join_server = args.get(1).and_then(|v| {
                if let Some(s) = v.as_str() {
                    Some(s.to_string())
                } else if let Some(obj) = v.as_object() {
                    obj.get("joinServer").and_then(|s| s.as_str()).map(|s| s.to_string())
                } else {
                    None
                }
            });
            return launcher::launch_profile(app, profile_id, join_server).await;
        }
        "profile:stop" => {
            let profile_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            return launcher::stop_game(profile_id);
        }
        "hud:listJars" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let game_data_dir_str = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            let profile_id = args.first().and_then(|v| v.as_str());
            let p_state = profiles::list_profiles(config_dir_str, game_data_dir_str);
            let active = if let Some(id) = profile_id {
                p_state.profiles.into_iter().find(|p| p.id == id)
            } else {
                p_state.profiles.into_iter().next()
            };
            let (loader, ver) = match active {
                Some(ref p) => (Some(p.loader.as_str()), Some(p.version.as_str())),
                None => (None, None),
            };
            return Ok(json!({ "jars": hud::list_hud_jars(config_dir_str, loader, ver) }));
        }
        "hud:uploadJar" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let src: Option<PathBuf> = if let Some(s) = args.first().and_then(|v| v.as_str()) {
                Some(PathBuf::from(s))
            } else {
                app.dialog()
                    .file()
                    .set_title("Select HUD Mod Jar")
                    .add_filter("Minecraft Mod JAR", &["jar"])
                    .blocking_pick_file()
                    .and_then(|fp| fp.into_path().ok())
                    .map(clean_path)
            };
            return match src {
                Some(path) => {
                    let res = hud::copy_hud_jar(config_dir_str, &path)?;
                    Ok(json!(res))
                }
                None => Ok(json!({ "canceled": true })),
            };
        }
        "content:checkUpdates" => {
            let pid = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let pt = args.get(1).and_then(|v| v.as_str()).unwrap_or("mod");
            return modrinth_ext::check_content_updates(pid, pt).await;
        }
        "content:update" => {
            let empty = json!({});
            let opts = args.first().unwrap_or(&empty);
            let get = |k: &str| opts.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            return modrinth_ext::update_content(&app, &get("profileId"), &get("projectType"), &get("fileName"), &get("versionId")).await;
        }
        "content:install" => {
            let empty = json!({});
            let opts = args.first().unwrap_or(&empty);
            let pick = |k: &str| opts.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let profile_id = pick("profileId");
            let project_id = pick("projectId");
            if project_id.is_empty() {
                return Err("Missing project id for installation.".to_string());
            }
            let ptype = {
                let t = pick("projectType");
                if t.is_empty() { "mod".to_string() } else { t }
            };
            return modrinth_ext::install_content(
                &app,
                &profile_id,
                &project_id,
                &ptype,
                &pick("title"),
                &pick("author"),
                &pick("iconUrl"),
            )
            .await;
        }
        "servers:list" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            return Ok(json!(servers::list_servers(game_data_dir)));
        }
        "servers:get" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return servers::get_server(game_data_dir, id).map(|s| json!(s));
            }
        }
        "servers:versions" => {
            let loader = args.first().and_then(|v| v.as_str()).unwrap_or("vanilla");
            return servers::get_versions_for_loader(loader).await.map(|v| json!(v));
        }
        "servers:create" => {
            if let Some(payload) = args.first() {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return servers::create_server(game_data_dir, payload).await.map(|s| json!(s));
            }
        }
        "servers:update" => {
            if let (Some(id_val), Some(updates)) = (args.get(0), args.get(1)) {
                if let Some(id) = id_val.as_str() {
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                    return servers::update_server(game_data_dir, id, updates).map(|s| json!(s));
                }
            }
        }
        "servers:delete" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return servers::delete_server(game_data_dir, id);
            }
        }
        "servers:openFolder" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let dir = servers::get_server_dir(game_data_dir, id);
                let _ = std::process::Command::new("explorer").arg(dir).spawn();
                return Ok(json!({ "opened": true }));
            }
        }
        "servers:start" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
                let java_dir = settings.get("javaDir").and_then(|s| s.as_str()).unwrap_or(".");
                return servers::start_server(app, game_data_dir, config_dir, java_dir, id).await.map(|s| json!(s));
            }
        }
        "servers:stop" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                return servers::stop_server(id);
            }
        }
        "servers:kill" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                return servers::kill_server(id);
            }
        }
        "servers:command" => {
            if let (Some(id_val), Some(cmd_val)) = (args.get(0), args.get(1)) {
                if let (Some(id), Some(cmd)) = (id_val.as_str(), cmd_val.as_str()) {
                    return servers::send_command(id, cmd);
                }
            }
        }
        "servers:log" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                return Ok(json!(servers::get_server_log(id)));
            }
        }
        "servers:properties:read" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                let dir = servers::get_server_dir(game_data_dir, id);
                let values = servers::read_properties_values(&dir);
                let defaults = servers::default_properties_template();
                return Ok(json!({ "values": values, "defaults": defaults }));
            }
        }
        "servers:properties:write" => {
            if let (Some(id_val), Some(updates_val)) = (args.get(0), args.get(1)) {
                if let Some(id) = id_val.as_str() {
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                    let dir = servers::get_server_dir(game_data_dir, id);
                    if let Ok(updates) = serde_json::from_value::<HashMap<String, String>>(updates_val.clone()) {
                        servers::write_properties(&dir, &updates)?;
                        return Ok(json!({ "written": true }));
                    }
                }
            }
        }
        "servers:files:list" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let rel = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return servers::list_server_files(game_data_dir, id, rel);
            }
        }
        "servers:files:read" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let rel = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return servers::read_server_file(game_data_dir, id, rel);
            }
        }
        "servers:files:write" => {
            if let (Some(id_val), Some(rel_val), Some(content_val)) = (args.get(0), args.get(1), args.get(2)) {
                if let (Some(id), Some(rel), Some(content)) = (id_val.as_str(), rel_val.as_str(), content_val.as_str()) {
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                    return servers::write_server_file(game_data_dir, id, rel, content);
                }
            }
        }
        "accounts:microsoftUrl" => {
            return Ok(json!(msauth::get_microsoft_login_url()));
        }
        "accounts:microsoftLogin" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir_str = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let auth_url = msauth::get_microsoft_login_url();
            let res = ms_login_window(&app, &json!({
                "url": auth_url,
                "redirectPrefix": msauth::MS_REDIRECT_URI
            }))?;
            let redirect_url = res.get("url").and_then(|u| u.as_str()).ok_or_else(|| "Microsoft sign-in was cancelled.".to_string())?;
            return msauth::complete_microsoft_login(redirect_url, config_dir_str).await;
        }
        "access:status" => {
            return Ok(code_access::get_status());
        }
        "access:create" => {
            let srv_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            let exists = servers::get_server(game_data_dir, srv_id).is_ok();
            let was_waiting = code_access::get_status().get("phase").and_then(|p| p.as_str()) == Some("waiting");
            let res = code_access::create_code(srv_id, exists)?;
            if !was_waiting {
                if let Some(code) = res.get("code").and_then(|c| c.as_str()) {
                    let _ = app.emit("inex-event", json!({
                        "channel": "event:p2p-expect",
                        "data": { "code": code, "exp": res.get("exp").cloned().unwrap_or(Value::Null) }
                    }));
                }
            }
            emit_access_state(&app);
            return Ok(res);
        }
        "access:cancel" => {
            let before = code_access::get_status();
            let res = code_access::cancel_code();
            if let Some(code) = before.get("code").and_then(|c| c.as_str()) {
                let _ = app.emit("inex-event", json!({ "channel": "event:p2p-kick", "data": { "code": code } }));
            }
            emit_access_state(&app);
            return Ok(res);
        }
        "access:disconnect" => {
            let sc = code_access::current_session_code();
            let res = code_access::disconnect();
            if let Some(code) = sc {
                let _ = app.emit("inex-event", json!({ "channel": "event:p2p-kick", "data": { "code": code } }));
            }
            emit_access_state(&app);
            return Ok(res);
        }
        "p2p:claim" => {
            let code = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let sid = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let r = code_access::claim(code, sid);
            emit_access_state(&app);
            return r;
        }
        "p2p:hostOpened" => {
            let code = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let r = code_access::host_opened(code);
            emit_access_state(&app);
            return Ok(r);
        }
        "p2p:hostClosed" => {
            let code = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let r = code_access::host_closed(code);
            emit_access_state(&app);
            return Ok(r);
        }
        "p2p:exec" => {
            let code = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let method = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let exec_args = args.get(2).and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            return code_access::p2p_exec(&app, code, method, &exec_args, &settings).await;
        }
        "playit:state" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            return Ok(playit::get_playit_state(config_dir));
        }
        "playit:share" => {
            let srv_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
            let (port, bedrock_port, tunnel) = servers::tunnel_params(game_data_dir, srv_id);
            return playit_ext::share_any(app.clone(), config_dir.to_string(), srv_id.to_string(), port, bedrock_port, tunnel).await;
        }
        "playit:release" => {
            let srv_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            return Ok(playit::release_tunnel(app.clone(), config_dir, srv_id));
        }
        "playit:link" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            return playit::link_account(app.clone(), config_dir.to_string()).await;
        }
        "playit:cancelLink" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            return Ok(playit::cancel_link(app.clone(), config_dir));
        }
        "playit:unlink" => {
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let config_dir = settings.get("configDir").and_then(|s| s.as_str()).unwrap_or(".");
            return Ok(playit::unlink(app.clone(), config_dir));
        }
        "playit:manage" => {
            let _ = app.opener().open_url("https://playit.gg/account", None::<&str>);
            return Ok(json!({ "opened": true }));
        }
        "java:status" => {
            let required = args.first().and_then(|v| v.as_u64()).unwrap_or(21) as u32;
            let profile_setting = args.get(1).and_then(|v| v.as_str()).unwrap_or("auto").to_string();
            let settings = settings::SettingsManager::new().get_settings();
            let java_dir = settings.get("javaDir").and_then(|s| s.as_str()).unwrap_or(".").to_string();
            return tauri::async_runtime::spawn_blocking(move || {
                java::describe_java_status(std::path::Path::new(&java_dir), required, &profile_setting)
            })
            .await
            .map_err(|e| e.to_string());
        }
        "java:bundle" => {
            let major = args.first().and_then(|v| v.as_u64()).unwrap_or(21) as u32;
            let mgr = settings::SettingsManager::new();
            let settings = mgr.get_settings();
            let java_dir = settings.get("javaDir").and_then(|s| s.as_str()).unwrap_or(".");
            let client = shared_http_client();
            let app_for_progress = app.clone();
            let progress = move |stage: &str, percent: u32, detail: &str| {
                let _ = app_for_progress.emit(
                    "inex-event",
                    json!({
                        "channel": "event:install-progress",
                        "data": { "stage": stage, "percent": percent, "detail": detail }
                    }),
                );
            };
            let rt = java::bundle_portable_java_with_progress(client, std::path::Path::new(java_dir), major, &progress).await?;
            let runtimes = java::detect_installed_runtimes(std::path::Path::new(java_dir));
            return Ok(json!({ "runtimes": runtimes, "runtime": rt }));
        }
        "installation:cancel" => {
            let profile_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            return Ok(installer::cancel_installation(profile_id));
        }
        "window:minimize" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.minimize();
            }
            return Ok(Value::Null);
        }
        "window:maximize" => {
            if let Some(w) = app.get_webview_window("main") {
                if let Ok(is_max) = w.is_maximized() {
                    if is_max {
                        let _ = w.unmaximize();
                    } else {
                        let _ = w.maximize();
                    }
                } else {
                    let _ = w.maximize();
                }
            }
            return Ok(Value::Null);
        }
        "window:close" => {
            graceful_shutdown(app.clone()).await;
            return Ok(Value::Null);
        }
        "dialog:selectDirectory" => {
            let default_dir = args.first().and_then(Value::as_str).map(|s| s.to_string());
            let app_c = app.clone();
            let picked = tauri::async_runtime::spawn_blocking(move || {
                let mut b = app_c.dialog().file();
                if let Some(d) = default_dir {
                    let p = PathBuf::from(d);
                    if p.is_dir() {
                        b = b.set_directory(p);
                    }
                }
                b.blocking_pick_folder()
            })
            .await
            .map_err(|e| e.to_string())?;
            match picked {
                Some(fp) => {
                    if let Ok(p) = fp.into_path() {
                        let picked = clean_path(p).to_string_lossy().to_string();
                        // x_client contract: { canceled, path }  (renderer reads `res.path`); filePaths kept for compatibility
                        return Ok(json!({ "canceled": false, "path": picked, "filePaths": [picked] }));
                    }
                    return Ok(json!({ "canceled": true, "path": Value::Null, "filePaths": [] }));
                }
                None => return Ok(json!({ "canceled": true, "path": Value::Null, "filePaths": [] })),
            }
        }
        "servers:restart" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                return restart_server_by_id(app.clone(), id, &settings).await;
            }
        }
        "servers:stats" => {
            let id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            return Ok(json!(servers::get_server_stats(id)));
        }
        "servers:players:list" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return Ok(servers::get_player_lists(game_data_dir, id));
            }
        }
        "servers:players:action" => {
            if let (Some(id_val), Some(act_val), Some(name_val)) = (args.get(0), args.get(1), args.get(2)) {
                if let (Some(id), Some(act), Some(name)) = (id_val.as_str(), act_val.as_str(), name_val.as_str()) {
                    let reason = args.get(3).and_then(|v| v.as_str());
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                    return servers::player_action(game_data_dir, id, act, name, reason);
                }
            }
        }
        "servers:addons:list" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return Ok(json!(servers::list_server_addons(game_data_dir, id)));
            }
        }
        "servers:addons:search" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let empty = json!({});
                let opts = args.get(1).unwrap_or(&empty);
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return Ok(servers::search_server_addons(shared_http_client(), game_data_dir, id, opts).await);
            }
        }
        "servers:addons:install" => {
            if let (Some(id_val), Some(opts)) = (args.get(0), args.get(1)) {
                if let Some(id) = id_val.as_str() {
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                    return servers::install_server_addon(shared_http_client(), game_data_dir, id, opts).await;
                }
            }
        }
        "servers:addons:toggle" => {
            if let (Some(id_val), Some(file_val)) = (args.get(0), args.get(1)) {
                if let (Some(id), Some(file)) = (id_val.as_str(), file_val.as_str()) {
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                    return servers::toggle_server_addon(game_data_dir, id, file);
                }
            }
        }
        "servers:addons:remove" => {
            if let (Some(id_val), Some(file_val)) = (args.get(0), args.get(1)) {
                if let (Some(id), Some(file)) = (id_val.as_str(), file_val.as_str()) {
                    let mgr = settings::SettingsManager::new();
                    let settings = mgr.get_settings();
                    let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                    return servers::remove_server_addon(game_data_dir, id, file);
                }
            }
        }
        "servers:network" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return Ok(servers::get_server_network(game_data_dir, id));
            }
        }
        "servers:bedrock:install" => {
            if let Some(id) = args.first().and_then(|v| v.as_str()) {
                let mgr = settings::SettingsManager::new();
                let settings = mgr.get_settings();
                let game_data_dir = settings.get("gameDataDir").and_then(|s| s.as_str()).unwrap_or(".");
                return servers::install_bedrock_support(shared_http_client(), game_data_dir, id).await;
            }
        }
        _ => {}
    }

    eprintln!("[CRYOX Native] Request not handled (bad arguments or item not found): {}", channel);
    if matches!(channel.as_str(), "profiles:openFolder" | "servers:openFolder" | "shell:openDir") {
        return Ok(Value::Null);
    }
    Err(format!("Invalid request or item not found ({channel})."))
}

// ---------------------------------------------------------------------------------------------
// Native OS Helpers
// ---------------------------------------------------------------------------------------------

/// Puts text on the Windows clipboard via PowerShell stdin, UTF-8 safe.
fn write_clipboard_text(text: &str) -> Result<(), String> {
    let mut cmd = Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "[Console]::InputEncoding=[System.Text.Encoding]::UTF8; $t=[Console]::In.ReadToEnd(); Set-Clipboard -Value $t",
    ]);
    cmd.stdin(Stdio::piped());
    cmd.stdout(Stdio::null());
    cmd.stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Could not access the clipboard: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("Could not write to the clipboard: {e}"))?;
    }
    let _ = child.wait();
    Ok(())
}

/// Windows' `\\?\` verbatim prefix confuses Java/paths; strip it.
fn clean_path(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().to_string();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p,
    }
}

// ---------------------------------------------------------------------------------------------

// [ms-login-fix] Microsoft sign-in window. Opens `url` in a small separate window with a throw-away browser
// profile, waits until the page tries to go to `redirectPrefix` (the sign-in result), stops that navigation and
// returns the address. Returns { canceled: true } when the window is closed or after 10 minutes.
fn ms_login_window(app: &AppHandle, args: &Value) -> Result<Value, String> {
    use std::sync::mpsc;

    let url = args
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing sign-in address.".to_string())?
        .to_string();
    let prefix = args
        .get("redirectPrefix")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing redirect address.".to_string())?
        .to_string();
    if !url.starts_with("https://") || !prefix.starts_with("https://") {
        return Err("Invalid sign-in address.".to_string());
    }
    let parsed = url.parse::<tauri::Url>().map_err(|e| e.to_string())?;

    if let Some(w) = app.get_webview_window("mslogin") {
        let _ = w.set_focus();
        return Err("A Microsoft sign-in window is already open.".to_string());
    }

    // fresh browser profile for every sign-in, so no cookies of an earlier account are left behind
    let data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("mslogin-webview");
    let _ = std::fs::remove_dir_all(&data_dir);

    let (tx, rx) = mpsc::channel::<Option<String>>();
    let tx_nav = Mutex::new(tx.clone());
    let tx_close = Mutex::new(tx);
    let prefix_nav = prefix.clone();

    let win = WebviewWindowBuilder::new(app, "mslogin", WebviewUrl::External(parsed))
        .title("Microsoft sign-in")
        .inner_size(520.0, 720.0)
        .center()
        .data_directory(data_dir.clone())
        .on_navigation(move |u| {
            if u.as_str().starts_with(prefix_nav.as_str()) {
                if let Ok(t) = tx_nav.lock() {
                    let _ = t.send(Some(u.to_string()));
                }
                false
            } else {
                true
            }
        })
        .build()
        .map_err(|e| e.to_string())?;

    win.on_window_event(move |e| {
        if let WindowEvent::Destroyed = e {
            if let Ok(t) = tx_close.lock() {
                let _ = t.send(None);
            }
        }
    });

    let outcome = rx.recv_timeout(Duration::from_secs(600));
    let _ = win.close();
    let _ = std::fs::remove_dir_all(&data_dir); // best effort; it is cleared again before the next sign-in

    match outcome {
        Ok(Some(u)) => Ok(json!({ "canceled": false, "url": u })),
        _ => Ok(json!({ "canceled": true })),
    }
}

/// Closes the launcher and can never hang: the window disappears at once, running servers are force-killed
/// (like the old Node version), tunnels are stopped, and the process is force-exited after 5 s whatever happens.
/// Used by the close button AND by Alt+F4 / taskbar close.
async fn graceful_shutdown(app: AppHandle) {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(5));
        std::process::exit(0);
    });
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    servers::kill_all_servers();
    playit_ext::stop_all();
    app.exit(0);
}

pub fn run() {
    tauri::Builder::default()
        // Must be the FIRST plugin: a second launch exits right away and just brings the running window to the front.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppClosing(AtomicBool::new(false)))
        .invoke_handler(tauri::generate_handler![inex_invoke])
        .setup(|_app| {
            // Discord "In Menus" presence from startup
            discord::start();
            discord::refresh_menu_presence();
            discord::request_server_sync();
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() != "main" {
                    return;
                }
                api.prevent_close();
                let app = window.app_handle().clone();
                if app.state::<AppClosing>().0.swap(true, Ordering::SeqCst) {
                    return;
                }
                tauri::async_runtime::spawn(graceful_shutdown(app));
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building CRYOX CLIENT")
        .run(|_, _| {});
}
