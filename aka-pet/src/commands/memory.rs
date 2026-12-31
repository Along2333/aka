//! Memory, plans, persona, life settings, inbox, and chat history IPC commands.

use crate::{desktop, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

#[tauri::command]
pub(crate) async fn get_memory_overview(state: tauri::State<'_, AppState>) -> Result<Value, String> {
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
            .and_then(|v| {
                v["messages"]
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|m| m["ts"].as_str())
                    .map(str::to_owned)
            });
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
pub(crate) async fn recall_memories(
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
pub(crate) async fn remember_memory(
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
pub(crate) async fn forget_memory(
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
        core.call(json!({"op":"memory","action":"forget","id":id.trim()}))
    })
    .await
    .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
pub(crate) async fn add_plan(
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
pub(crate) async fn trigger_think(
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
        .await
        .map_err(|_| "worker".to_owned())??;
    if let Some(reply) = res["reply"].as_str() {
        if !state
            .core
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, &client))
        {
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
pub(crate) async fn save_persona(
    state: tauri::State<'_, AppState>,
    text: String,
) -> Result<Value, String> {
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
pub(crate) async fn update_plan(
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

pub(crate) fn task_document(task: &Value, csv: bool) -> Result<String, String> {
    let text = task["result"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("empty_result")?;
    let steps = task["steps"].as_array().ok_or("invalid_steps")?;
    let i = steps
        .iter()
        .rposition(|s| matches!(s["kind"].as_str(), Some("lookup" | "history" | "think")))
        .ok_or("missing_work")?;
    if task["state"] != "done"
        || task["incomplete"] == true
        || steps[i]["kind"] != "think"
        || !task["log"].as_array().is_some_and(|log| {
            log.iter().any(|e| {
                e["status"] == "verified"
                    && e["step"] == i + 1
                    && e["detail"] == text.chars().take(700).collect::<String>()
            })
        })
    {
        return Err("unverified_result".into());
    }
    if !csv {
        return Ok(text.to_owned());
    }
    let rows: Vec<Vec<Value>> = serde_json::from_str(text).map_err(|_| "invalid_table")?;
    let width = rows.first().map_or(0, Vec::len);
    if width == 0 || rows.iter().any(|row| row.len() != width) {
        return Err("invalid_table".into());
    }
    let mut output = String::from("\u{feff}");
    for row in rows {
        let mut fields = Vec::new();
        for cell in row {
            let field = match cell {
                Value::String(s) => {
                    if s.trim_start_matches(|c: char| {
                        c.is_whitespace() || c.is_control() || c == '\u{feff}'
                    })
                    .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
                    {
                        format!("'{s}")
                    } else {
                        s
                    }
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

pub(crate) fn save_task_document(
    dir: &std::path::Path,
    text: &str,
    csv: bool,
) -> Result<Value, String> {
    use std::io::{Read, Seek, Write};
    let ext = if csv { "csv" } else { "txt" };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "clock_error")?
        .as_nanos();
    let path = dir.join(format!("task-{stamp}.{ext}"));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .read(true)
        .open(&path)
        .map_err(|_| "create_failed")?;
    let mut check = String::new();
    file.write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .and_then(|_| file.rewind())
        .and_then(|_| file.read_to_string(&mut check))
        .map_err(|_| "verify_failed")?;
    if check != text {
        return Err("verify_failed".into());
    }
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
pub(crate) async fn life_settings(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    action: String,
    value: Option<String>,
) -> Result<Value, String> {
    let command = match action.as_str() {
        "daily" => {
            let mut action: Value =
                serde_json::from_str(value.as_deref().unwrap_or("{}")).map_err(|_| "invalid_query")?;
            if matches!(action["op"].as_str(), Some("tick" | "pulse")) {
                let idle = desktop::user_idle_seconds();
                action["idle"] = json!(idle >= 60);
                if action["op"] == "pulse" {
                    action["idleSeconds"] = json!(idle);
                    action["lastContact"] = json!(state
                        .last_physics
                        .lock()
                        .unwrap()
                        .as_ref()
                        .filter(|p| p.at.elapsed().as_secs() <= 7200)
                        .map(|p| json!({"summary":p.summary,"ageSeconds":p.at.elapsed().as_secs()})));
                    #[cfg(target_os = "windows")]
                    {
                        action["windowSwitchAgeSeconds"] = json!(desktop::window_switch_age());
                    }
                }
            }
            json!({"op":"daily","session":"desktop","action":action})
        }
        "unfinished" => json!({"op":"unfinished","session":"desktop","dismiss":value}),
        "workspace" => {
            let v: Value =
                serde_json::from_str(value.as_deref().unwrap_or("{}")).map_err(|_| "invalid_query")?;
            json!({"op":"workspace","query":v["query"].as_str().unwrap_or(""),"item":v["item"],"offset":v["offset"].as_u64().unwrap_or(0)})
        }
        "sharing" => {
            json!({"op":"autonomy","session":"desktop","sharing":value.as_deref()==Some("true")})
        }
        "versions" => json!({"op":"memory","action":"versions","id":value}),
        "personas" => json!({"op":"persona_history"}),
        "snapshot" => json!({"op":"snapshot"}),
        "list" => json!({"op":"snapshots"}),
        "preview" => json!({"op":"preview_snapshot","name":value}),
        "restore" => json!({"op":"restore_snapshot","name":value}),
        _ => return Err("unknown_action".into()),
    };
    let client = {
        let active = state.core.lock().unwrap();
        if let Some(expected) = command["action"]["profile"].as_str() {
            if expected != state.info.lock().unwrap().profile {
                return Err("profile_changed".into());
            }
        }
        active.clone().ok_or_else(|| "offline".to_owned())?
    };
    let current = client.clone();
    let export = if command["action"]["op"] == "tasks" {
        command["action"]["export"]
            .as_str()
            .map(|id| (id.to_owned(), command["action"]["csv"] == true))
    } else {
        None
    };
    let sync = action == "daily"
        && matches!(
            command["action"]["op"].as_str(),
            Some("schedule" | "decline" | "tick" | "bedtime")
        );
    let reply = tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(command)
    })
    .await
    .map_err(|_| "worker".to_owned())??;
    if !state
        .core
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|v| Arc::ptr_eq(v, &current))
    {
        return Err("profile_changed".into());
    }
    if let Some((id, csv)) = export {
        let active = state.core.lock().unwrap();
        if !active.as_ref().is_some_and(|v| Arc::ptr_eq(v, &current)) {
            return Err("profile_changed".into());
        }
        let task = reply["tasks"]
            .as_array()
            .and_then(|list| list.iter().find(|p| p["id"] == id))
            .ok_or("unknown_task")?;
        let text = task_document(task, csv)?;
        return save_task_document(
            &app.path()
                .document_dir()
                .map_err(|_| "documents_unavailable")?,
            &text,
            csv,
        );
    }
    if sync {
        if let Some(sleeping) = reply["sleeping"].as_bool() {
            let mut info = state.info.lock().unwrap();
            if info.sleeping != sleeping {
                info.sleeping = sleeping;
                let _ = app.emit("pet-state", json!({"sleeping":sleeping}));
                let _ = app.emit("scheduled-rest", sleeping);
            }
        }
    }
    Ok(reply)
}

#[tauri::command]
pub(crate) async fn set_autonomy(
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
    Ok(res)
}

#[tauri::command]
pub(crate) async fn reflection_inbox(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    profile: String,
    ack: Option<String>,
    discard: Option<String>,
) -> Result<Value, String> {
    let client = {
        let current = state.core.lock().unwrap();
        let info = state.info.lock().unwrap();
        if profile != info.profile || info.sleeping {
            return Ok(Value::Null);
        }
        current.clone().ok_or_else(|| "offline".to_owned())?
    };
    let result = tauri::async_runtime::spawn_blocking(move || {
        let Ok(mut core) = client.try_lock() else {
            return Ok(Value::Null);
        };
        let reply = core.call(json!({"op":"inbox","ack":ack,"discard":discard}));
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
pub(crate) async fn search_history(
    filter: Value,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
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
pub(crate) async fn get_chat_history(state: tauri::State<'_, AppState>) -> Result<Value, String> {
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
pub(crate) async fn clear_history(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    profile: String,
    revision: i64,
    backup: bool,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    if profile != state.info.lock().unwrap().profile {
        return Err("profile_changed".into());
    }
    let res = tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"clear","session":"desktop","revision":revision,"backup":backup}))
    })
    .await
    .map_err(|_| "worker".to_owned())??;
    let _ = app.emit("chat-updated", json!({ "cleared": true }));
    Ok(res)
}
