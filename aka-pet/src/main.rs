#![windows_subsystem = "windows"]

mod asr;
mod browser;
mod capture;
mod cua;
mod controls;
mod desktop;
mod douyin;
mod figures;
#[path = "../../aka-core/hosts/rust.rs"]
mod host;
#[path = "model-text.rs"]
mod model_text;
mod settings;
mod takeover;
mod supervisor;

use desktop::{get_spatial_state, move_window, pointer, spatial_snapshot, take_release_velocity};
use host::Client;
use serde_json::{json, Value};
use settings::Settings;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Instant,
};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow as Window,
    WebviewWindowBuilder, WindowEvent,
};

#[derive(Clone, Default)]
struct CoreInfo {
    configured: bool,
    profile: String,
    url: String,
    model: String,
    sleeping: bool,
    autonomy_seconds: u64,
}

struct PhysicsMemory {
    summary: String,
    at: Instant,
}

struct AppState {
    root: PathBuf,
    settings: Mutex<Settings>,
    runtime_key: Mutex<String>,
    runtime_vision_key: Mutex<String>,
    runtime_asr_key: Mutex<String>,
    core: Mutex<Option<Arc<Mutex<Client>>>>,
    info: Mutex<CoreInfo>,
    last_physics: Mutex<Option<PhysicsMemory>>,
    last_desktop_event: Mutex<Option<Instant>>,
}

fn profile_for_url(url: &str) -> String {
    let hash = Sha256::digest(url.as_bytes());
    hash[..12]
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<String>()
}

fn connect_with(
    root: &Path,
    profile: &str,
    url: &str,
    model: &str,
    api_key: &str,
    vision_url: &str,
    vision_model: &str,
    vision_key: &str,
    system_prompt: &str,
) -> Result<(Client, String, Value), String> {
    static CONNECT: Mutex<()> = Mutex::new(());
    let _connection=CONNECT.lock().unwrap();
    let url = url.trim();
    let model = model.trim();
    let vision_url = vision_url.trim();
    let vision_model = vision_model.trim();
    if url.is_empty() || model.is_empty() {
        return Err("missing_endpoint_or_model".into());
    }
    let profile = settings::resolve_profile(profile, url, profile_for_url)?;
    let prompt = if system_prompt.trim().is_empty() {
        model_text::DEFAULT.to_owned()
    } else {
        system_prompt.to_owned()
    };
    let custom_stickers = scan_user_stickers(&root.join("stickers"));
    let sticker_hint = if custom_stickers.is_empty() {
        String::new()
    } else {
        let names = custom_stickers
            .iter()
            .filter_map(|v| v["name"].as_str())
            .map(|n| format!("[{n}]"))
            .collect::<Vec<_>>()
            .join(" ");
        format!("\nAdditional custom stickers available: {names}.")
    };
    env::set_var("AKA_MODEL_URL", url);
    env::set_var("AKA_MODEL", model);
    env::set_var("AKA_API_KEY", api_key);
    if !vision_url.is_empty() && !vision_model.is_empty() {
        let effective_vk = if !vision_key.is_empty() {
            vision_key
        } else if vision_url == url {
            api_key
        } else {
            ""
        };
        env::set_var("AKA_VISION_URL", vision_url);
        env::set_var("AKA_VISION_MODEL", vision_model);
        env::set_var("AKA_VISION_API_KEY", effective_vk);
    } else {
        env::remove_var("AKA_VISION_URL");
        env::remove_var("AKA_VISION_MODEL");
        env::remove_var("AKA_VISION_API_KEY");
    }
    env::set_var(
        "AKA_SYSTEM_PROMPT",
        format!("{prompt}\n{}{sticker_hint}", model_text::EXPRESSION),
    );
    let core_bin = if cfg!(windows) {
        "aka-core.exe"
    } else {
        "aka-core"
    };
    let opened = Client::open(
        &root.join(core_bin),
        &root.join("local-data").join(&profile),
    );
    env::remove_var("AKA_API_KEY");
    env::remove_var("AKA_VISION_API_KEY");
    let mut client = opened?;
    let state = client.call(json!({"op":"runtime"}))?;
    if state["configured"] == true {
        Ok((client, profile, state))
    } else {
        let reason = state["error"]
            .as_str()
            .unwrap_or("invalid_model_config")
            .to_owned();
        Err(reason)
    }
}

fn sync_permissions_env(cfg: &Settings) {
    env::set_var("AKA_ALLOW_BROWSER", if cfg.allow_browser { "1" } else { "0" });
    env::set_var(
        "AKA_ALLOW_SCREEN_VIEW",
        if cfg.allow_screen_view { "1" } else { "0" },
    );
    env::set_var("AKA_ALLOW_CUA", if cfg.allow_cua { "1" } else { "0" });
    env::set_var(
        "AKA_ALLOW_TERMINAL",
        if cfg.allow_terminal { "1" } else { "0" },
    );
    browser::set_tool_permissions(
        cfg.allow_browser,
        cfg.allow_screen_view,
        cfg.allow_cua,
        cfg.allow_terminal,
    );
}

fn sync_core_permissions(state: &AppState, cfg: &Settings) {
    sync_permissions_env(cfg);
    if let Some(client) = state.core.lock().unwrap().clone() {
        let browser = cfg.allow_browser;
        let screen_view = cfg.allow_screen_view;
        let cua = cfg.allow_cua;
        let terminal = cfg.allow_terminal;
        std::thread::spawn(move || {
            if let Ok(mut core) = client.lock() {
                let _ = core.call(json!({
                    "op": "permissions",
                    "browser": browser,
                    "screen_view": screen_view,
                    "cua": cua,
                    "terminal": terminal
                }));
            }
        });
    }
}

fn build_state(root: PathBuf) -> AppState {
    let mut cfg = Settings::load(&root);
    sync_permissions_env(&cfg);
    let env_url = env::var("AKA_MODEL_URL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let env_model = env::var("AKA_MODEL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let env_key = env::var("AKA_API_KEY").ok().filter(|s| !s.is_empty());
    let env_prompt = env::var("AKA_SYSTEM_PROMPT")
        .ok()
        .filter(|s| !s.is_empty());
    env::remove_var("AKA_API_KEY");

    if let Some(u) = &env_url {
        if cfg.model_url.is_empty() {
            cfg.model_url = u.clone();
        }
    }
    if let Some(m) = &env_model {
        if cfg.model_name.is_empty() {
            cfg.model_name = m.clone();
        }
    }

    let url = env_url.unwrap_or_else(|| cfg.model_url.clone());
    let model = env_model.unwrap_or_else(|| cfg.model_name.clone());
    let prompt = env_prompt.unwrap_or_else(|| cfg.system_prompt.clone());
    let key = env_key.unwrap_or_else(|| {
        if cfg.remember_key && !cfg.encrypted_key.is_empty() {
            settings::decrypt_key(&cfg.encrypted_key).unwrap_or_default()
        } else {
            String::new()
        }
    });
    let vision_key = if cfg.remember_key && !cfg.encrypted_vision_key.is_empty() {
        settings::decrypt_key(&cfg.encrypted_vision_key).unwrap_or_default()
    } else {
        String::new()
    };
    let asr_key = if cfg.remember_key && !cfg.encrypted_asr_key.is_empty() {
        settings::decrypt_key(&cfg.encrypted_asr_key).unwrap_or_default()
    } else {
        String::new()
    };
    asr::set_hotkey(&cfg.asr_hotkey);

    let resolved_profile = if url.is_empty() {
        cfg.profile.clone()
    } else {
        settings::resolve_profile(&cfg.profile, &url, profile_for_url)
            .unwrap_or_else(|_| profile_for_url(&url))
    };

    let mut info = CoreInfo {
        configured: false,
        profile: resolved_profile.clone(),
        url: url.clone(),
        model: model.clone(),
        sleeping: false,
        autonomy_seconds: 0,
    };

    let core = if !url.is_empty() && !model.is_empty() {
        match connect_with(
            &root,
            &resolved_profile,
            &url,
            &model,
            &key,
            &cfg.vision_url,
            &cfg.vision_model,
            &vision_key,
            &prompt,
        ) {
            Ok((client, profile, runtime)) => {
                info.configured = true;
                info.profile = profile;
                info.autonomy_seconds = runtime["autonomySeconds"].as_u64().unwrap_or(0);
                info.sleeping = runtime["policy"]["sleeping"].as_bool().unwrap_or(false);
                Some(Arc::new(Mutex::new(client)))
            }
            Err(_) => None,
        }
    } else {
        None
    };

    AppState {
        root,
        settings: Mutex::new(cfg),
        runtime_key: Mutex::new(key),
        runtime_vision_key: Mutex::new(vision_key),
        runtime_asr_key: Mutex::new(asr_key),
        core: Mutex::new(core),
        info: Mutex::new(info),
        last_physics: Mutex::new(None),
        last_desktop_event: Mutex::new(None),
    }
}

fn current_payload(state: &AppState) -> Value {
    let cfg = state.settings.lock().unwrap().clone();
    let info = state.info.lock().unwrap().clone();
    let has_runtime_key = !state.runtime_key.lock().unwrap().is_empty();
    let has_runtime_vision_key = !state.runtime_vision_key.lock().unwrap().is_empty();
    let has_runtime_asr_key = !state.runtime_asr_key.lock().unwrap().is_empty();
    json!({
        "settings": cfg.to_public_json(),
        "configured": info.configured,
        "profile": info.profile,
        "url": if info.url.is_empty() { cfg.model_url } else { info.url },
        "model": if info.model.is_empty() { cfg.model_name } else { info.model },
        "sleeping": info.sleeping,
        "autonomySeconds": info.autonomy_seconds,
        "hasKey": has_runtime_key || !cfg.encrypted_key.is_empty(),
        "hasVisionKey": has_runtime_vision_key || !cfg.encrypted_vision_key.is_empty(),
        "hasAsrKey": has_runtime_asr_key || !cfg.encrypted_asr_key.is_empty(),
    })
}

#[tauri::command]
fn ready(window: Window, state: tauri::State<AppState>) -> Value {
    let _ = window.show();
    let mut v=current_payload(&state);
    if let Some([profile,act])=&state.settings.lock().unwrap().stable_activity{
        if v["profile"]==*profile{v["activity"]=json!(act)}
    }
    v
}

#[tauri::command]
fn stable_activity(state:tauri::State<AppState>,activity:String,profile:String)->Result<(),String>{
    if !matches!(activity.as_str(),""|"browse-read"|"ponder"|"look"|"jot-note"|"sip-tea"|"write-diary"|"browse-forum"|"watch-video"|"music-sway"|"scroll-phone"){return Err("unknown_pose".into())}
    if profile!=state.info.lock().unwrap().profile{return Err("profile_changed".into())}
    let mut cfg=state.settings.lock().unwrap();
    let next=(!activity.is_empty()).then_some([profile,activity]);
    if cfg.stable_activity!=next{cfg.stable_activity=next;cfg.save(&state.root)?}
    Ok(())
}

fn save_window_pos(app: &AppHandle) {
    let state = app.state::<AppState>();
    if let Some(main_win) = app.get_webview_window("main") {
        let mut cfg = state.settings.lock().unwrap();
        if cfg.remember_pos {
            if let Ok(pos) = main_win.outer_position() {
                cfg.window_pos = Some([pos.x, pos.y]);
                let _ = cfg.save(&state.root);
            }
        }
    }
}

fn record_offline(app: &AppHandle) {
    let current = app.state::<AppState>().core.lock().unwrap().clone();
    if let Some(client) = current {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok(mut core) = client.lock() {
                let _ = core.call(json!({"op":"daily","session":"desktop","action":{"op":"offline"}}));
            }
            let _ = done.send(());
        });
        let _ = wait.recv_timeout(std::time::Duration::from_millis(900));
    }
}

fn shutdown_app(app: &AppHandle) {
    record_offline(app);
    save_window_pos(app);
    app.exit(0);
}

fn restart_app(app: &AppHandle) {
    record_offline(app);
    save_window_pos(app);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(exe) = env::current_exe() {
            if let Some(dir) = exe.parent() {
                let staged = dir.join("Aka-new.exe");
                if staged.exists() {
                    let pid = std::process::id();
                    let script = format!(
                        "for ($i=0; $i -lt 40; $i++) {{ if (-not (Get-Process -Id {pid} -ErrorAction SilentlyContinue)) {{ break }}; Start-Sleep -Milliseconds 100 }}; Move-Item -LiteralPath '{}' -Destination '{}' -Force; Start-Process -FilePath '{}' -WorkingDirectory '{}'",
                        staged.display().to_string().replace('\'', "''"),
                        exe.display().to_string().replace('\'', "''"),
                        exe.display().to_string().replace('\'', "''"),
                        dir.display().to_string().replace('\'', "''"),
                    );
                    let _ = Command::new("powershell")
                        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn();
                    app.exit(0);
                    return;
                }
            }
        }
    }
    app.restart();
}

#[tauri::command]
fn quit(app: AppHandle) {
    shutdown_app(&app);
}

#[tauri::command]
fn open_settings(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        let _ = app.emit("settings-visibility", true);
        return Ok(());
    }
    Err("settings_window_missing".into())
}

#[tauri::command]
fn close_settings(app: AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.hide();
    }
    let _ = app.emit("settings-visibility", false);
}

#[tauri::command]
fn drag_settings(window: Window) -> Result<(), String> {
    window.start_dragging().map_err(|_| "drag_failed".into())
}

#[tauri::command]
fn minimize_settings(window: Window) -> Result<(), String> {
    window.minimize().map_err(|_| "minimize_failed".into())
}

#[tauri::command]
fn toggle_maximize_settings(window: Window) -> Result<bool, String> {
    let maximized = window.is_maximized().unwrap_or(false);
    if maximized {
        window
            .unmaximize()
            .map_err(|_| "unmaximize_failed".to_owned())?;
        Ok(false)
    } else {
        window
            .maximize()
            .map_err(|_| "maximize_failed".to_owned())?;
        Ok(true)
    }
}

#[tauri::command]
fn is_settings_maximized(window: Window) -> bool {
    window.is_maximized().unwrap_or(false)
}

#[tauri::command]
fn start_resize_settings(window: Window, direction: String) -> Result<(), String> {
    desktop::start_resize_window(&window, &direction)
}

#[tauri::command]
fn get_settings(state: tauri::State<AppState>) -> Value {
    current_payload(&state)
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: tauri::State<AppState>,
    patch: Value,
) -> Result<Value, String> {
    let updated = {
        let mut cfg = state.settings.lock().unwrap();
        cfg.apply_patch(&patch);
        cfg.save(&state.root)?;
        cfg.clone()
    };
    sync_core_permissions(&state, &updated);
    asr::set_hotkey(&updated.asr_hotkey);
    desktop::set_pet_scale(updated.scale);
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.set_always_on_top(updated.always_on_top);
    }
    let payload = current_payload(&state);
    let _ = app.emit("settings-changed", &payload);
    Ok(payload)
}

#[tauri::command]
fn pet_command(app: AppHandle, kind: String, value: Value) {
    let _ = app.emit("pet-command", json!({"kind": kind, "value": value}));
}

#[tauri::command]
async fn sync_pet_state(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    sleeping: bool,
    explicit_wake: bool,
    profile: String,
) -> Result<(), String> {
    let client = state.core.lock().unwrap().clone();
    if state.info.lock().unwrap().profile != profile {
        return Err("profile_changed".into());
    }
    if let Some(client) = client {
        let current = client.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
            core.call(json!({"op":"autonomy","session":"desktop","sleeping":sleeping,
                "preserveBedtime": !sleeping && !explicit_wake}))
        })
        .await
        .map_err(|_| "worker".to_owned())??;
        if !state.core.lock().unwrap().as_ref().is_some_and(|v| Arc::ptr_eq(v, &current)) {
            return Err("profile_changed".into());
        }
    }
    let mut info = state.info.lock().unwrap();
    if info.profile != profile { return Err("profile_changed".into()); }
    info.sleeping = sleeping;
    let _ = app.emit("pet-state", json!({"sleeping": sleeping}));
    Ok(())
}

#[tauri::command]
async fn save_model_config(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    url: String,
    model: String,
    api_key: String,
    vision_url: Option<String>,
    vision_model: Option<String>,
    vision_key: Option<String>,
    remember_key: bool,
    system_prompt: String,
    profile: Option<String>,
) -> Result<Value, String> {
    let url = url.trim().to_owned();
    let model = model.trim().to_owned();
    let vision_url = vision_url
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| state.settings.lock().unwrap().vision_url.clone());
    let vision_model = vision_model
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| state.settings.lock().unwrap().vision_model.clone());
    let requested_profile = profile
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| state.settings.lock().unwrap().profile.clone());
    let effective_key = if !api_key.is_empty() {
        api_key
    } else {
        state.runtime_key.lock().unwrap().clone()
    };
    let effective_vision_key = match vision_key {
        Some(k) if !k.is_empty() => k,
        _ => state.runtime_vision_key.lock().unwrap().clone(),
    };

    let root = state.root.clone();
    let profile_c = requested_profile.clone();
    let url_c = url.clone();
    let model_c = model.clone();
    let key_c = effective_key.clone();
    let v_url_c = vision_url.clone();
    let v_model_c = vision_model.clone();
    let v_key_c = effective_vision_key.clone();
    let prompt_c = system_prompt.clone();

    let connected = tauri::async_runtime::spawn_blocking(move || {
        connect_with(
            &root, &profile_c, &url_c, &model_c, &key_c, &v_url_c, &v_model_c, &v_key_c, &prompt_c,
        )
    })
    .await
    .map_err(|_| "worker".to_owned())??;

    let (client, profile, runtime) = connected;
    {
        let mut cfg = state.settings.lock().unwrap();
        cfg.model_url = url.clone();
        cfg.model_name = model.clone();
        cfg.vision_url = vision_url;
        cfg.vision_model = vision_model;
        cfg.profile = profile.clone();
        cfg.system_prompt = system_prompt;
        cfg.remember_key = remember_key;
        cfg.encrypted_key = if remember_key && !effective_key.is_empty() {
            settings::encrypt_key(&effective_key)?
        } else {
            String::new()
        };
        cfg.encrypted_vision_key = if remember_key && !effective_vision_key.is_empty() {
            settings::encrypt_key(&effective_vision_key)?
        } else {
            String::new()
        };
        cfg.save(&state.root)?;
    }
    *state.runtime_key.lock().unwrap() = effective_key;
    *state.runtime_vision_key.lock().unwrap() = effective_vision_key;
    *state.core.lock().unwrap() = Some(Arc::new(Mutex::new(client)));
    {
        let mut info = state.info.lock().unwrap();
        info.configured = true;
        info.profile = profile;
        info.url = url;
        info.model = model;
        info.autonomy_seconds = runtime["autonomySeconds"].as_u64().unwrap_or(0);
        info.sleeping = runtime["policy"]["sleeping"].as_bool().unwrap_or(false);
    }

    let payload = current_payload(&state);
    let _ = app.emit("settings-changed", &payload);
    Ok(payload)
}

#[tauri::command]
async fn test_model_config(
    state: tauri::State<'_, AppState>,
    url: String,
    model: String,
    api_key: String,
    profile: Option<String>,
) -> Result<Value, String> {
    let effective_key = if !api_key.is_empty() {
        api_key
    } else {
        state.runtime_key.lock().unwrap().clone()
    };
    let root = state.root.clone();
    let (prompt, saved_profile) = {
        let cfg = state.settings.lock().unwrap();
        (cfg.system_prompt.clone(), cfg.profile.clone())
    };
    let requested_profile = profile
        .map(|s| s.trim().to_owned())
        .unwrap_or(saved_profile);

    tauri::async_runtime::spawn_blocking(move || {
        let start = Instant::now();
        let (mut client, profile, _) = connect_with(
            &root,
            &requested_profile,
            &url,
            &model,
            &effective_key,
            "",
            "",
            "",
            &prompt,
        )?;
        let probe = client.call(json!({"op":"probe"}))?;
        if probe["ok"] != true {
            let reason = probe["error"]
                .as_str()
                .unwrap_or("model_probe_failed")
                .to_owned();
            return Err(reason);
        }
        Ok(json!({
            "ok": true,
            "profile": profile,
            "elapsedMs": start.elapsed().as_millis() as u64,
        }))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
fn list_profiles(state: tauri::State<'_, AppState>) -> Vec<String> {
    let base = state.root.join("local-data");
    let Ok(entries) = fs::read_dir(base) else {
        return vec![];
    };
    let mut names = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !path.is_dir() {
                return None;
            }
            let name = e.file_name().to_str()?.to_owned();
            if !settings::valid_profile(&name) {
                return None;
            }
            if path.join("aka.sqlite3").exists() || path.join("dialogue.sqlite3").exists() {
                Some(name)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[tauri::command]
async fn get_memory_overview(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    let info = state.info.lock().unwrap().clone();
    let data_dir = state.root.join("local-data").join(&info.profile);

    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        let status = core.call(json!({"op":"status"}))?;
        let plans_res = core.call(json!({"op":"memory","action":"plans"}))?;
        let runtime = core.call(json!({"op":"runtime"}))?;
        let growth = core.call(json!({"op":"memory","action":"growth"}))?;
        let rev = status["revision"].as_u64().unwrap_or(0);
        let mut persona = String::new();
        let mut after = String::new();
        for _ in 0..32 {
            let page = core.call(json!({"op":"read","revision":rev,"after":after}))?;
            if let Some(docs) = page["documents"].as_array() {
                for doc in docs {
                    if doc["key"].as_str() == Some("workspace/CONSTITUTION.md") {
                        persona = doc["text"].as_str().unwrap_or("").to_owned();
                    }
                }
            }
            if !persona.is_empty() {
                break;
            }
            match page["next"].as_str() {
                Some(next) if !next.is_empty() => after = next.to_owned(),
                _ => break,
            }
        }
        let archive_latest = core
            .call(json!({"op":"archive","limit":1,"offset":0}))
            .ok()
            .and_then(|v| v["messages"].as_array().and_then(|a| a.first()).and_then(|m| m["ts"].as_str()).map(str::to_owned));
        Ok(json!({
            "profile": info.profile,
            "dataDir": data_dir.to_string_lossy(),
            "documents": status["count"].as_u64().unwrap_or(0),
            "revision": rev,
            "intentions": plans_res["intentions"].clone(),
            "policy": runtime["policy"],
            "learning": growth["items"],
            "personalityVersion": growth["version"],
            "archiveLatest": archive_latest,
            "persona": persona,
            "autonomySeconds": info.autonomy_seconds,
        }))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn recall_memories(
    state: tauri::State<'_, AppState>,
    query: String,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"memory","action":"recall","query":query.trim()}))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn remember_memory(
    state: tauri::State<'_, AppState>,
    text: String,
    supersedes: Option<String>,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        let mut cmd = json!({"op":"memory","action":"remember","text":text.trim()});
        if let Some(id) = supersedes.filter(|s| !s.trim().is_empty()) {
            cmd["supersedes"] = json!(id.trim());
        }
        core.call(cmd)
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn forget_memory(state: tauri::State<'_, AppState>, id: String) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"memory","action":"forget","id":id.trim()}))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn add_plan(
    state: tauri::State<'_, AppState>,
    text: String,
    kind: String,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        let k = if kind == "shared" { "shared" } else { "personal" };
        core.call(json!({"op":"memory","action":"plan","kind":k,"text":text.trim()}))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn trigger_think(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    let pending = {
        let core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.port.start(json!({"op":"think","session":"desktop"}))?
    };
    let res = tauri::async_runtime::spawn_blocking(move || pending.finish(|_| {}))
        .await.map_err(|_| "worker".to_owned())??;
    if let Some(reply) = res["reply"].as_str() {
        if !state.core.lock().unwrap().as_ref().is_some_and(|active| Arc::ptr_eq(active,&client)) {
            return Ok(json!({"action":"silent"}));
        }
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        if core.call(json!({"op":"runtime"}))?["policy"]["sharing"] != true {
            return Ok(json!({"action":"silent"}));
        }
        let _ = app.emit("pet-command", json!({"kind":"say","value":reply}));
    }
    Ok(res)
}

#[tauri::command]
async fn save_persona(state: tauri::State<'_, AppState>, text: String) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"memory","action":"persona","text":text}))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn update_plan(
    state: tauri::State<'_, AppState>,
    id: String,
    status: String,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"memory","action":"update","id":id,"status":status}))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

fn task_document(task: &Value, csv: bool) -> Result<String, String> {
    let text = task["result"].as_str().filter(|s| !s.trim().is_empty()).ok_or("empty_result")?;
    let steps = task["steps"].as_array().ok_or("invalid_steps")?;
    let i = steps.iter().rposition(|s| matches!(s["kind"].as_str(), Some("lookup" | "history" | "think")))
        .ok_or("missing_work")?;
    if task["state"] != "done" || task["incomplete"] == true || steps[i]["kind"] != "think"
        || !task["log"].as_array().is_some_and(|log| log.iter().any(|e|
            e["status"] == "verified" && e["step"] == i + 1 && e["detail"] == text.chars().take(700).collect::<String>()))
    {
        return Err("unverified_result".into());
    }
    if !csv { return Ok(text.to_owned()); }
    let rows: Vec<Vec<Value>> = serde_json::from_str(text).map_err(|_| "invalid_table")?;
    let width = rows.first().map_or(0, Vec::len);
    if width == 0 || rows.iter().any(|row| row.len() != width) { return Err("invalid_table".into()); }
    let mut output = String::from("\u{feff}");
    for row in rows {
        let mut fields = Vec::new();
        for cell in row {
            let field = match cell {
                Value::String(s) => {
                    if s.trim_start_matches(|c:char| c.is_whitespace() || c.is_control() || c == '\u{feff}')
                        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']) {
                        format!("'{s}")
                    } else { s }
                }
                Value::Number(_) | Value::Bool(_) => cell.to_string(),
                Value::Null => String::new(),
                _ => return Err("invalid_table".into()),
            };
            fields.push(format!("\"{}\"", field.replace('"', "\"\"")));
        }
        output.push_str(&fields.join(","));
        output.push_str("\r\n");
    }
    Ok(output)
}

fn save_task_document(dir: &std::path::Path, text: &str, csv: bool) -> Result<Value, String> {
    use std::io::{Read, Seek, Write};
    let ext = if csv { "csv" } else { "txt" };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "clock_error")?.as_nanos();
    let path = dir.join(format!("task-{stamp}.{ext}"));
    let mut file = std::fs::OpenOptions::new().create_new(true).write(true).read(true).open(&path)
        .map_err(|_| "create_failed")?;
    let mut check = String::new();
    file.write_all(text.as_bytes()).and_then(|_| file.sync_all()).and_then(|_| file.rewind())
        .and_then(|_| file.read_to_string(&mut check)).map_err(|_| "verify_failed")?;
    if check != text { return Err("verify_failed".into()); }
    Ok(json!({"path":path}))
}

#[test]
fn task_export_verifies_content_and_escapes_spreadsheet_formulas() {
    let text = r#"[["名称","值"],["甲,乙"," =1+1"]]"#;
    let mut task = json!({"result":text,"steps":[{"kind":"think"}],"state":"ready",
        "log":[{"status":"verified","step":1,"detail":text}]});
    assert!(task_document(&task, false).is_err());
    task["state"] = json!("done");
    assert_eq!(task_document(&task, false).unwrap(), text);
    let csv = task_document(&task, true).unwrap();
    assert!(csv.contains("\"甲,乙\",\"' =1+1\""));
    let saved = save_task_document(&std::env::temp_dir(), &csv, true).unwrap();
    let path = saved["path"].as_str().unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), csv);
    std::fs::remove_file(path).unwrap();
}

#[tauri::command]
async fn life_settings(app: AppHandle,state: tauri::State<'_, AppState>, action: String, value: Option<String>) -> Result<Value, String> {
    let command = match action.as_str() {
        "daily" => {
            let mut action:Value=serde_json::from_str(value.as_deref().unwrap_or("{}")).map_err(|_|"invalid_query")?;
            if matches!(action["op"].as_str(),Some("tick"|"pulse")) {
                let idle = desktop::user_idle_seconds();
                action["idle"] = json!(idle >= 60);
                if action["op"] == "pulse" {
                    action["idleSeconds"] = json!(idle);
                    action["lastContact"] = json!(state.last_physics.lock().unwrap().as_ref()
                        .filter(|p| p.at.elapsed().as_secs() <= 7200)
                        .map(|p| json!({"summary":p.summary,"ageSeconds":p.at.elapsed().as_secs()})));
                    #[cfg(target_os = "windows")]
                    { action["windowSwitchAgeSeconds"] = json!(desktop::window_switch_age()); }
                }
            }
            json!({"op":"daily","session":"desktop","action":action})
        }
        "unfinished" => json!({"op":"unfinished","session":"desktop","dismiss":value}),
        "workspace" => {
            let v:Value=serde_json::from_str(value.as_deref().unwrap_or("{}")).map_err(|_|"invalid_query")?;
            json!({"op":"workspace","query":v["query"].as_str().unwrap_or(""),"item":v["item"],"offset":v["offset"].as_u64().unwrap_or(0)})
        },
        "sharing" => json!({"op":"autonomy","session":"desktop","sharing":value.as_deref()==Some("true")}),
        "versions" => json!({"op":"memory","action":"versions","id":value}),
        "personas" => json!({"op":"persona_history"}),
        "snapshot" => json!({"op":"snapshot"}),
        "list" => json!({"op":"snapshots"}),
        "preview" => json!({"op":"preview_snapshot","name":value}),
        "restore" => json!({"op":"restore_snapshot","name":value}),
        _ => return Err("unknown_action".into()),
    };
    let client = {
        let active=state.core.lock().unwrap();
        if let Some(expected)=command["action"]["profile"].as_str() {
            if expected!=state.info.lock().unwrap().profile {return Err("profile_changed".into())}
        }
        active.clone().ok_or_else(||"offline".to_owned())?
    };
    let current=client.clone();
    let export = if command["action"]["op"] == "tasks" {
        command["action"]["export"].as_str().map(|id| (id.to_owned(), command["action"]["csv"] == true))
    } else { None };
    let sync=action=="daily" && matches!(command["action"]["op"].as_str(),Some("schedule"|"decline"|"tick"|"bedtime"));
    let reply=tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_|"core_busy".to_owned())?;
        core.call(command)
    }).await.map_err(|_|"worker".to_owned())??;
    if !state.core.lock().unwrap().as_ref().is_some_and(|v|Arc::ptr_eq(v,&current)){return Err("profile_changed".into())}
    if let Some((id, csv)) = export {
        let active = state.core.lock().unwrap();
        if !active.as_ref().is_some_and(|v| Arc::ptr_eq(v, &current)) { return Err("profile_changed".into()); }
        let task = reply["tasks"].as_array().and_then(|list| list.iter().find(|p| p["id"] == id))
            .ok_or("unknown_task")?;
        let text = task_document(task, csv)?;
        return save_task_document(&app.path().document_dir().map_err(|_| "documents_unavailable")?, &text, csv);
    }
    if sync {
        if let Some(sleeping)=reply["sleeping"].as_bool(){
            let mut info=state.info.lock().unwrap();
            if info.sleeping!=sleeping{
                info.sleeping=sleeping;
                let _=app.emit("pet-state",json!({"sleeping":sleeping}));
                let _=app.emit("scheduled-rest",sleeping);
            }
        }
    }
    Ok(reply)
}

#[tauri::command]
async fn set_autonomy(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    seconds: u64,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    let res = tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"autonomy","session":"desktop","seconds":seconds}))
    })
    .await
    .map_err(|_| "worker".to_owned())??;
    state.info.lock().unwrap().autonomy_seconds = seconds;
    let _ = app.emit("autonomy-changed", seconds);
    Ok(res)
}

#[tauri::command]
async fn reflection_inbox(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    profile: String,
    ack: Option<String>,
) -> Result<Value, String> {
    let client = {
        let current = state.core.lock().unwrap();
        let info = state.info.lock().unwrap();
        if profile != info.profile || info.sleeping || info.autonomy_seconds == 0 {
            return Ok(Value::Null);
        }
        current.clone().ok_or_else(|| "offline".to_owned())?
    };
    let result = tauri::async_runtime::spawn_blocking(move || {
        let Ok(mut core) = client.try_lock() else {
            return Ok(Value::Null);
        };
        let reply = core.call(json!({"op":"inbox","ack":ack}));
        // Durable delivery lives in the inbox. Stream events only signal new work.
        core.take_activities();
        reply
    })
    .await
    .map_err(|_| "worker".to_owned())??;
    if result["accepted"].is_string() {
        let _ = app.emit("chat-updated", ());
    }
    Ok(result)
}

#[tauri::command]
async fn search_history(filter: Value, state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"transcript","filter":filter,"session":"desktop"}))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn get_chat_history(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"history","session":"desktop"}))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn clear_history(app: AppHandle, state: tauri::State<'_, AppState>, profile:String, revision:i64, backup:bool) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    if profile!=state.info.lock().unwrap().profile{return Err("profile_changed".into())}
    let res = tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"clear","session":"desktop","revision":revision,"backup":backup}))
    })
    .await
    .map_err(|_| "worker".to_owned())??;
    let _ = app.emit("chat-updated", json!({ "cleared": true }));
    Ok(res)
}

#[tauri::command]
fn list_custom_figures(state: tauri::State<AppState>) -> Vec<Value> {
    figures::list_figures(&state.root)
}

#[tauri::command]
fn import_custom_image(
    app: AppHandle,
    state: tauri::State<AppState>,
    name: String,
    data_url: String,
) -> Result<Value, String> {
    let meta = figures::import_image(&state.root, &name, &data_url)?;
    if let Some(mode) = meta["mode"].as_str() {
        let mut cfg = state.settings.lock().unwrap();
        cfg.apply_patch(&json!({ "figureMode": mode }));
        let _ = cfg.save(&state.root);
    }
    let payload = current_payload(&state);
    let _ = app.emit("settings-changed", &payload);
    Ok(json!({ "meta": meta, "payload": payload }))
}

#[tauri::command]
fn import_custom_live2d(
    app: AppHandle,
    state: tauri::State<AppState>,
    name: String,
    model3_json: String,
    rig_json: String,
    rig_bin_b64: String,
    atlas_data_url: String,
) -> Result<Value, String> {
    let meta = figures::import_live2d(
        &state.root,
        &name,
        &model3_json,
        &rig_json,
        &rig_bin_b64,
        &atlas_data_url,
    )?;
    if let Some(mode) = meta["mode"].as_str() {
        let mut cfg = state.settings.lock().unwrap();
        cfg.apply_patch(&json!({ "figureMode": mode }));
        let _ = cfg.save(&state.root);
    }
    let payload = current_payload(&state);
    let _ = app.emit("settings-changed", &payload);
    Ok(json!({ "meta": meta, "payload": payload }))
}

#[tauri::command]
fn load_custom_figure(state: tauri::State<AppState>, id: String) -> Result<Value, String> {
    figures::load_figure(&state.root, &id)
}

#[tauri::command]
fn delete_custom_figure(
    app: AppHandle,
    state: tauri::State<AppState>,
    id: String,
) -> Result<Value, String> {
    figures::delete_figure(&state.root, &id)?;
    let target_mode = format!("custom:{id}");
    {
        let mut cfg = state.settings.lock().unwrap();
        if cfg.figure_mode == target_mode {
            cfg.figure_mode = "dafeiyu".into();
            let _ = cfg.save(&state.root);
        }
    }
    let payload = current_payload(&state);
    let _ = app.emit("settings-changed", &payload);
    Ok(payload)
}

#[tauri::command]
fn open_data_dir(state: tauri::State<AppState>) -> Result<(), String> {
    let profile = state.info.lock().unwrap().profile.clone();
    let dir = if profile.is_empty() {
        state.root.join("local-data")
    } else {
        let p = state.root.join("local-data").join(&profile);
        if p.exists() {
            p
        } else {
            state.root.join("local-data")
        }
    };
    let _ = fs::create_dir_all(&dir);
    #[cfg(windows)]
    {
        Command::new("explorer.exe")
            .arg(&dir)
            .spawn()
            .map_err(|_| "open_dir_failed".to_owned())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&dir)
            .spawn()
            .map_err(|_| "open_dir_failed".to_owned())?;
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(&dir)
            .spawn()
            .map_err(|_| "open_dir_failed".to_owned())?;
    }
    Ok(())
}

fn request(text: &str) -> Value {
    if text == "/think" {
        return json!({"op":"think","session":"desktop"});
    }
    if let Some((action, body)) = text.split_once(' ') {
        if matches!(action, "/remember" | "/plan") {
            return json!({"op":"memory","action":&action[1..],"text":body.trim()});
        }
    }
    json!({"op":"chat","session":"desktop","text":text})
}

fn spatial_context_line(app: &AppHandle, state: &AppState) -> String {
    let mut parts = Vec::new();
    if let Some(main_win) = app.get_webview_window("main") {
        if let Ok(s) = spatial_snapshot(&main_win) {
            let zone = s["zoneLabel"].as_str().unwrap_or("桌面");
            let fx = s["footX"].as_i64().unwrap_or(0);
            let fy = s["footY"].as_i64().unwrap_or(0);
            let ww = s["workW"].as_i64().unwrap_or(0);
            let wh = s["workH"].as_i64().unwrap_or(0);
            let alt = s["altitude"].as_i64().unwrap_or(0);
            let rx = (s["rx"].as_f64().unwrap_or(0.5) * 100.0).round() as i64;
            let ry = (s["ry"].as_f64().unwrap_or(1.0) * 100.0).round() as i64;
            parts.push(format!(
                "2D位置: {zone} (脚底 x={fx}/{ww} [{rx}%], y={fy}/{wh} [{ry}%], 离任务栏高度 {alt}px)"
            ));
        }
    }
    if let Some(mem) = state.last_physics.lock().unwrap().as_ref() {
        let secs = mem.at.elapsed().as_secs();
        if secs <= 120 {
            parts.push(format!("最近体感: {}（{}秒前）", mem.summary, secs));
        }
    }
    let info=state.info.lock().unwrap().clone();
    if info.sleeping{parts.push("正在休息，可以保持睡姿轻声回答".to_owned())}
    else if let Some([profile,act])=&state.settings.lock().unwrap().stable_activity{
        if *profile==info.profile {parts.push(format!("当前姿态 {act}，可边做边聊"))}
    }
    parts.push(format!("用户键鼠: {}", desktop::user_activity_summary()));
    if let Some(win_title) = desktop::foreground_window_summary() {
        parts.push(format!("当前在看窗口: {win_title}"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("[空间与体感感知: {}]", parts.join("；"))
    }
}

#[tauri::command]
fn report_touch(state: tauri::State<'_, AppState>, zone: String, count: u32) {
    let area = match zone.trim() {
        "head" => "头顶",
        "ear" => "耳朵/发饰",
        "body" => "肩膀/裙身",
        "paw" => "手",
        "tail" => "裙摆/尾巴",
        _ => "身体",
    };
    let n = count.max(1);
    let summary = if n == 1 {
        format!("被轻轻摸/点了一下{area}")
    } else {
        format!("被连续摸/点了 {n} 下{area}")
    };
    *state.last_physics.lock().unwrap() = Some(PhysicsMemory {
        summary,
        at: Instant::now(),
    });
}

#[tauri::command]
async fn report_physics(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    force_level: String,
    peak_speed: f64,
    max_altitude: i32,
    wall_hits: Vec<String>,
    summary: String,
    notify_model: bool,
) -> Result<Option<String>, String> {
    *state.last_physics.lock().unwrap() = Some(PhysicsMemory {
        summary: format!("被抛起，高度 {max_altitude} px，峰速 {peak_speed:.0} px/s，碰壁 {} 次",wall_hits.len()),
        at: Instant::now(),
    });
    if !notify_model {
        return Ok(None);
    }
    {
        let mut last = state.last_desktop_event.lock().unwrap();
        if last.is_some_and(|t| t.elapsed().as_secs() < 4) {
            return Ok(None);
        }
        *last = Some(Instant::now());
    }
    let Some(client) = state.core.lock().unwrap().clone() else {
        return Ok(None);
    };
    let pos_line = spatial_context_line(&app, &state);
    let walls = if wall_hits.is_empty() {
        "未撞到屏幕边缘".to_owned()
    } else {
        format!("撞到屏幕边缘: {}", wall_hits.join("、"))
    };
    let event_text = format!(
        "The user picked up and released Aka on the desktop. Force level: {force_level} (initial speed {:.0} px/s, max altitude {max_altitude} px, {walls}). {summary} {pos_line} React briefly and naturally in the user's language.",
        peak_speed
    );
    let reply = tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        let res = core.call(json!({"op":"desktop","session":"desktop","text":event_text}))?;
        let _ = core.take_activities();
        Ok::<Option<String>, String>(res["reply"].as_str().map(str::to_owned))
    })
    .await
    .map_err(|_| "worker".to_owned())??;
    if reply.is_some() {
        let _ = app.emit("chat-updated", json!({ "updated": true }));
    }
    Ok(reply)
}

#[tauri::command]
async fn pause_chat(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let client = state.core.lock().unwrap().clone().ok_or_else(|| "offline".to_owned())?;
    let pending = {
        let core = client.lock().map_err(|_| "core_busy".to_owned())?;
        let epoch = takeover::begin();
        let pending = core.port.start(json!({"op":"pause","session":"desktop"}))?;
        let _ = app.emit("chat-running", json!({"epoch":epoch,"busy":false}));
        browser::dismiss_question();
        pending
    };
    tauri::async_runtime::spawn_blocking(move || pending.finish(|_| {}))
        .await.map_err(|_| "worker".to_owned())?
}

#[tauri::command]
async fn chat(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    text: String,
    images: Option<Vec<String>>,
    resume_id: Option<String>,
) -> Result<String, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    let trimmed = text.trim().to_owned();
    let img_list: Vec<String> = images
        .unwrap_or_default()
        .into_iter()
        .filter(|u| u.starts_with("data:image/"))
        .take(4)
        .collect();
    let effective_text = if trimmed.is_empty() && !img_list.is_empty() {
        "请看看这张图片".to_owned()
    } else {
        trimmed
    };
    let mut cmd = request(&effective_text);
    if cmd["op"] == "chat" {
        if let Some(id)=resume_id{cmd["resumeId"]=json!(id);}
        let ctx = spatial_context_line(&app, &state);
        if !ctx.is_empty() {
            cmd["text"] = json!(format!("{ctx}\n{effective_text}"));
        }
        if !img_list.is_empty() {
            cmd["images"] = json!(img_list);
        }
    }
    let (pending, epoch) = {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        let _ = core.take_activities();
        let epoch = if cmd["op"] == "chat" {
            let epoch = takeover::begin();
            cmd["op"] = json!("interject");
            cmd["epoch"] = json!(epoch);
            Some(epoch)
        } else { None };
        let pending = core.port.start(cmd)?;
        if let Some(epoch) = epoch {
            browser::dismiss_question();
            let _ = app.emit("chat-running", json!({"epoch":epoch,"busy":true}));
        }
        (pending, epoch)
    };
    let reply = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let result = pending.finish(|_| {})?;
        if let Some(reply) = result["reply"].as_str() {
            return Ok(reply.to_owned());
        }
        if let Some(summary) = result["saved"]["summary"].as_str() {
            return Ok(format!("✓ {summary}"));
        }
        Ok("…".to_string())
    })
    .await
    .map_err(|_| "worker".to_owned())?;
    if let Some(epoch) = epoch {
        if !takeover::current(epoch) {
            if matches!(&reply, Err(code) if code == "paused") {
                return Err("paused".into());
            }
            return Err("interrupted".into());
        }
        let _ = app.emit("chat-running", json!({"epoch":epoch,"busy":false}));
    }
    let reply = reply?;
    let _ = app.emit("bedtime-changed", ());
    let _ = app.emit("chat-updated", json!({ "updated": true }));
    Ok(reply)
}

fn b64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn sticker_mime(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        _ => None,
    }
}

fn scan_user_stickers(dir: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    let mut add_file = |group: &str, path: &Path| {
        if out.len() >= 120 {
            return;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return;
        };
        let Some(mime) = sticker_mime(ext) else {
            return;
        };
        let Some(name) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 24 && !s.contains(['[', ']', '\r', '\n']))
        else {
            return;
        };
        let Ok(bytes) = fs::read(path) else {
            return;
        };
        if bytes.is_empty() || bytes.len() > 2 * 1024 * 1024 {
            return;
        }
        let url = format!("data:{mime};base64,{}", b64_encode(&bytes));
        out.push(json!({ "name": name, "group": group, "url": url }));
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.starts_with('.') {
            continue;
        }
        if path.is_file() {
            add_file("custom", &path);
        } else if path.is_dir() {
            if let Ok(children) = fs::read_dir(&path) {
                for child in children.flatten() {
                    let cp = child.path();
                    if cp.is_file() && !child.file_name().to_string_lossy().starts_with('.') {
                        add_file(&fname, &cp);
                    }
                }
            }
        }
    }
    out
}

#[tauri::command]
fn answer_pet_ask(
    id: String,
    index: Option<usize>,
    choice: Option<String>,
    dismissed: Option<bool>,
) -> bool {
    let payload = if dismissed.unwrap_or(false) {
        json!({ "ok": true, "dismissed": true })
    } else {
        json!({ "ok": true, "index": index, "choice": choice })
    };
    browser::resolve_pet_ask(&id, payload)
}

#[tauri::command]
async fn poll_alarms(
    state: tauri::State<'_, AppState>,
    profile:String,
    ack: Option<String>,
) -> Result<Value, String> {
    let client={
        let current=state.core.lock().unwrap();
        if state.info.lock().unwrap().profile!=profile {return Err("profile_changed".into())}
        current.clone().ok_or_else(|| "offline".to_owned())?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        let cmd = match ack {
            Some(id) => json!({ "op": "alarms", "ack": id }),
            None => json!({ "op": "alarms" }),
        };
        core.call(cmd)
    })
    .await
    .map_err(|_| "join_error".to_owned())?
}

#[tauri::command]
fn list_user_stickers(state: tauri::State<'_, AppState>) -> Vec<Value> {
    scan_user_stickers(&state.root.join("stickers"))
}

#[tauri::command]
async fn get_routine(state: tauri::State<'_, AppState>, day: String, offset: u32) -> Result<Value, String> {
    let client = state.core.lock().unwrap().clone().ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"routine","session":"desktop","day":day,"offset":offset}))
    }).await.map_err(|_| "join_error".to_owned())?
}

#[tauri::command]
async fn record_walk(state: tauri::State<'_, AppState>, started: i64, ended: i64, running: bool) -> Result<Value, String> {
    let client = state.core.lock().unwrap().clone().ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"walk","session":"desktop","started":started,"ended":ended,"running":running}))
    }).await.map_err(|_| "join_error".to_owned())?
}

#[tauri::command]
async fn nudge_affect(
    state: tauri::State<'_, AppState>,
    valence: Option<f32>,
    arousal: Option<f32>,
    mood_label: Option<String>,
    cause: Option<String>,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        let mut cmd = json!({ "op": "frontier", "action": "update_affect" });
        if let Some(v) = valence {
            cmd["valence"] = json!(v);
        }
        if let Some(a) = arousal {
            cmd["arousal"] = json!(a);
        }
        if let Some(m) = mood_label {
            cmd["moodLabel"] = json!(m);
        }
        if let Some(c) = cause {
            cmd["cause"] = json!(c);
        }
        core.call(cmd)
    })
    .await
    .map_err(|_| "join_error".to_owned())?
}

#[tauri::command]
async fn get_frontier_state(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({ "op": "frontier", "action": "get" }))
    })
    .await
    .map_err(|_| "join_error".to_owned())?
}

#[tauri::command]
async fn consolidate_frontier(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({ "op": "frontier", "action": "consolidate" }))
    })
    .await
    .map_err(|_| "join_error".to_owned())?
}

#[tauri::command]
async fn forget_frontier_item(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({ "op": "frontier", "action": "forget", "id": id }))
    })
    .await
    .map_err(|_| "join_error".to_owned())?
}

#[tauri::command]
fn set_browser_visible(app: AppHandle, visible: bool) -> Value {
    let applied = browser::set_browser_visible(&app, visible);
    json!({ "visible": browser::is_browser_visible(), "hasOpenTab": applied })
}

#[tauri::command]
fn get_browser_visible() -> bool {
    browser::is_browser_visible()
}

#[tauri::command]
fn save_asr_config(
    app: AppHandle,
    state: tauri::State<AppState>,
    engine: String,
    hotkey: String,
    auto_send: bool,
    language: String,
    url: String,
    model: String,
    api_key: String,
    sherpa_bin: String,
    sherpa_model_dir: String,
) -> Result<Value, String> {
    let hk_trimmed = hotkey.trim().to_owned();
    if !hk_trimmed.is_empty() && asr::parse_hotkey(&hk_trimmed).is_none() {
        return Err("invalid_asr_hotkey".into());
    }
    let effective_key = if !api_key.is_empty() {
        api_key
    } else {
        state.runtime_asr_key.lock().unwrap().clone()
    };
    {
        let mut cfg = state.settings.lock().unwrap();
        if matches!(engine.as_str(), "web" | "api" | "sherpa" | "sapi") {
            cfg.asr_engine = engine;
        }
        cfg.asr_hotkey = hk_trimmed.clone();
        cfg.asr_auto_send = auto_send;
        let lang = language.trim().to_ascii_lowercase();
        if lang == "auto" || (lang.len() == 2 && lang.chars().all(|c| c.is_ascii_alphabetic())) {
            cfg.asr_language = lang;
        }
        cfg.asr_url = url.trim().to_owned();
        cfg.asr_model = model.trim().to_owned();
        cfg.asr_sherpa_bin = sherpa_bin.trim().to_owned();
        cfg.asr_sherpa_model_dir = sherpa_model_dir.trim().to_owned();
        cfg.encrypted_asr_key = if cfg.remember_key && !effective_key.is_empty() {
            settings::encrypt_key(&effective_key)?
        } else {
            String::new()
        };
        cfg.save(&state.root)?;
    }
    *state.runtime_asr_key.lock().unwrap() = effective_key;
    asr::set_hotkey(&hk_trimmed);
    let payload = current_payload(&state);
    let _ = app.emit("settings-changed", &payload);
    Ok(payload)
}

#[tauri::command]
async fn check_asr_engine(
    state: tauri::State<'_, AppState>,
    engine: String,
    language: String,
    url: String,
    model: String,
    api_key: String,
    sherpa_bin: String,
    sherpa_model_dir: String,
) -> Result<Value, String> {
    let effective_key = if !api_key.is_empty() {
        api_key
    } else {
        state.runtime_asr_key.lock().unwrap().clone()
    };
    let cfg = asr::AsrConfig {
        engine,
        language,
        url,
        model,
        api_key: effective_key,
        sherpa_bin,
        sherpa_model_dir,
    };
    tauri::async_runtime::spawn_blocking(move || asr::check_engine(&cfg))
        .await
        .map_err(|_| "worker".to_owned())
}

#[tauri::command]
fn asr_start_recording() -> Result<(), String> {
    asr::start_recording()
}

pub(crate) fn current_asr_config(app: &AppHandle) -> asr::AsrConfig {
    let state = app.state::<AppState>();
    let s = state.settings.lock().unwrap();
    let key = state.runtime_asr_key.lock().unwrap().clone();
    let effective_key = if !key.is_empty() {
        key
    } else if !s.asr_url.is_empty() && s.asr_url == s.model_url {
        state.runtime_key.lock().unwrap().clone()
    } else {
        String::new()
    };
    asr::AsrConfig {
        engine: s.asr_engine.clone(),
        language: s.asr_language.clone(),
        url: s.asr_url.clone(),
        model: s.asr_model.clone(),
        api_key: effective_key,
        sherpa_bin: s.asr_sherpa_bin.clone(),
        sherpa_model_dir: s.asr_sherpa_model_dir.clone(),
    }
}

#[tauri::command]
async fn asr_stop_and_transcribe(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    let cfg = {
        let s = state.settings.lock().unwrap();
        let key = state.runtime_asr_key.lock().unwrap().clone();
        let effective_key = if !key.is_empty() {
            key
        } else if !s.asr_url.is_empty() && s.asr_url == s.model_url {
            state.runtime_key.lock().unwrap().clone()
        } else {
            String::new()
        };
        asr::AsrConfig {
            engine: s.asr_engine.clone(),
            language: s.asr_language.clone(),
            url: s.asr_url.clone(),
            model: s.asr_model.clone(),
            api_key: effective_key,
            sherpa_bin: s.asr_sherpa_bin.clone(),
            sherpa_model_dir: s.asr_sherpa_model_dir.clone(),
        }
    };
    tauri::async_runtime::spawn_blocking(move || {
        let pcm = asr::stop_recording()?;
        asr::transcribe_pcm(&pcm, &cfg)
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

fn main() {
    let root = env::current_exe().unwrap().parent().unwrap().to_path_buf();
    #[cfg(windows)]
    if !supervisor::boot(&root){return}
    let profile = root.join("webview");
    fs::create_dir_all(&profile).expect("Cannot create the WebView2 profile");
    env::set_var("AKA_AGENT_TOOLS", "1");
    if let Ok(bridge) = browser::start_bridge(profile.clone()) {
        env::set_var("AKA_TOOL_BRIDGE_URL", bridge.url);
        env::set_var("AKA_TOOL_BRIDGE_TOKEN", bridge.token);
    }
    let state = build_state(root.clone());
    let initial_cfg = state.settings.lock().unwrap().clone();
    sync_permissions_env(&initial_cfg);
    desktop::set_pet_scale(initial_cfg.scale);
    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            ready,
            stable_activity,
            quit,
            chat,
            pause_chat,
            pointer,
            get_spatial_state,
            desktop::avoidance_area,
            move_window,
            take_release_velocity,
            report_touch,
            report_physics,
            open_settings,
            close_settings,
            drag_settings,
            minimize_settings,
            toggle_maximize_settings,
            is_settings_maximized,
            start_resize_settings,
            get_settings,
            update_settings,
            pet_command,
            sync_pet_state,
            save_model_config,
            test_model_config,
            list_profiles,
            get_memory_overview,
            recall_memories,
            remember_memory,
            forget_memory,
            add_plan,
            trigger_think,
            save_persona,
            update_plan,
            life_settings,
            set_autonomy,
            reflection_inbox,
            search_history,
            get_chat_history,
            clear_history,
            open_data_dir,
            list_custom_figures,
            import_custom_image,
            import_custom_live2d,
            load_custom_figure,
            delete_custom_figure,
            answer_pet_ask,
            poll_alarms,
            list_user_stickers,
            record_walk,
            get_routine,
            get_frontier_state,
            nudge_affect,
            consolidate_frontier,
            forget_frontier_item,
            set_browser_visible,
            get_browser_visible,
            save_asr_config,
            check_asr_engine,
            asr_start_recording,
            asr_stop_and_transcribe,
        ])
        .setup(move |app| {
            browser::attach_app(app.handle().clone());
            asr::start_hotkey_watcher(app.handle().clone());
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .data_directory(profile.clone())
                    .title("Aka")
                    .inner_size(380., 432.)
                    .decorations(false)
                    .shadow(false)
                    .resizable(false)
                    .always_on_top(initial_cfg.always_on_top)
                    .transparent(true)
                    .visible(false)
                    .focused(false)
                    .skip_taskbar(true)
                    .on_navigation(|url| {
                        url.host_str() == Some("tauri.localhost")
                            && matches!(url.path(), "/" | "/index.html" | "/settings.html")
                    })
                    .build()?;
            desktop::attach(&window)?;
            let closing=app.handle().clone();
            window.on_window_event(move|event|{
                if let WindowEvent::CloseRequested{api,..}=event{
                    api.prevent_close();
                    shutdown_app(&closing);
                }
            });

            let settings_win = WebviewWindowBuilder::new(
                app,
                "settings",
                WebviewUrl::App("settings.html".into()),
            )
            .data_directory(profile)
            .title("Aka 配置面板")
            .inner_size(740., 530.)
            .min_inner_size(620., 440.)
            .decorations(false)
            .shadow(false)
            .resizable(true)
            .maximizable(true)
            .minimizable(true)
            .transparent(true)
            .center()
            .visible(false)
            .on_navigation(|url| {
                url.host_str() == Some("tauri.localhost")
                    && matches!(url.path(), "/" | "/index.html" | "/settings.html")
            })
            .build()?;
            desktop::apply_rounded_window(&settings_win);
            let app_handle = app.handle().clone();
            let sw_handle = settings_win.clone();
            settings_win.on_window_event(move |event| match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = sw_handle.hide();
                    let _ = app_handle.emit("settings-visibility", false);
                }
                WindowEvent::Resized(_) => {
                    let maximized = sw_handle.is_maximized().unwrap_or(false);
                    let _ = app_handle.emit("settings-window-state", json!({ "maximized": maximized }));
                }
                _ => {}
            });

            let mut positioned = false;
            if initial_cfg.remember_pos {
                if let Some([x, y]) = initial_cfg.window_pos {
                    if let Ok(Some(mon)) = window.monitor_from_point(x as f64, y as f64) {
                        let work = mon.work_area();
                        let size = window.outer_size()?;
                        let cx = x.clamp(
                            work.position.x,
                            work.position.x + work.size.width.saturating_sub(size.width) as i32,
                        );
                        let cy = y.clamp(
                            work.position.y,
                            work.position.y + work.size.height.saturating_sub(size.height) as i32,
                        );
                        window.set_position(PhysicalPosition::new(cx, cy))?;
                        positioned = true;
                    }
                }
            }
            if !positioned {
                if let Some(monitor) = window.primary_monitor()? {
                    let work = monitor.work_area();
                    let size = window.outer_size()?;
                    window.set_position(PhysicalPosition::new(
                        work.position.x + work.size.width.saturating_sub(size.width + 16) as i32,
                        work.position.y + work.size.height.saturating_sub(size.height) as i32,
                    ))?;
                }
            }
            let item_settings =
                MenuItem::with_id(app, "tray_settings", "打开配置面板", true, None::<&str>)?;
            let item_toggle =
                MenuItem::with_id(app, "tray_toggle", "显示 / 隐藏桌宠", true, None::<&str>)?;
            let item_sep = PredefinedMenuItem::separator(app)?;
            let item_restart =
                MenuItem::with_id(app, "tray_restart", "重启桌宠", true, None::<&str>)?;
            let item_quit =
                MenuItem::with_id(app, "tray_quit", "退出桌宠", true, None::<&str>)?;
            let tray_menu = Menu::with_items(
                app,
                &[&item_settings, &item_toggle, &item_sep, &item_restart, &item_quit],
            )?;
            let mut tray_builder = TrayIconBuilder::with_id("aka-tray")
                .menu(&tray_menu)
                .tooltip("Aka 桌宠")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "tray_settings" => {
                        let _ = open_settings(app.clone());
                    }
                    "tray_toggle" => {
                        if let Some(win) = app.get_webview_window("main") {
                            if win.is_visible().unwrap_or(true) {
                                let _ = win.hide();
                            } else {
                                let _ = win.show();
                                let _ = win.unminimize();
                            }
                        }
                    }
                    "tray_restart" => {
                        restart_app(app);
                    }
                    "tray_quit" => {
                        shutdown_app(app);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.unminimize();
                        }
                    }
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            tray_builder.build(app)?;
            supervisor::supervise(app.handle().clone());

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Aka startup failed");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_commands_can_save_a_document() {
        for text in [
            "/forget 1",
            r#"{"op":"write"}"#,
            "/remember",
            "/think twice",
        ] {
            assert_eq!(request(text)["op"], "chat");
        }
        assert_eq!(request("/remember green tea")["text"], "green tea");
        assert_eq!(request("/plan walk")["action"], "plan");
        assert_eq!(request("/think")["op"], "think");
    }
}
