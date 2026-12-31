//! Chat, physical interaction, sticker scanning, alarms, and routine IPC commands.

use crate::{browser, desktop, desktop::spatial_snapshot, request, takeover, AppState, PhysicsMemory};
use serde_json::{json, Value};
use std::{fs, path::Path, time::Instant};
use tauri::{AppHandle, Emitter, Manager};

pub(crate) fn spatial_context_line(app: &AppHandle, state: &AppState) -> String {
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
    let info = state.info.lock().unwrap().clone();
    if info.sleeping {
        parts.push("正在休息，可以保持睡姿轻声回答".to_owned());
    } else if let Some([profile, act]) = &state.settings.lock().unwrap().stable_activity {
        if *profile == info.profile {
            parts.push(format!("当前姿态 {act}，可边做边聊"));
        }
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
pub(crate) fn report_touch(state: tauri::State<'_, AppState>, zone: String, count: u32) {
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
pub(crate) async fn report_physics(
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
        summary: format!(
            "被抛起，高度 {max_altitude} px，峰速 {peak_speed:.0} px/s，碰壁 {} 次",
            wall_hits.len()
        ),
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
pub(crate) async fn pause_chat(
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
        let epoch = takeover::begin();
        let pending = core.port.start(json!({"op":"pause","session":"desktop"}))?;
        let _ = app.emit("chat-running", json!({"epoch":epoch,"busy":false}));
        browser::dismiss_question();
        pending
    };
    tauri::async_runtime::spawn_blocking(move || pending.finish(|_| {}))
        .await
        .map_err(|_| "worker".to_owned())?
}

#[tauri::command]
pub(crate) async fn chat(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    text: String,
    images: Option<Vec<String>>,
    resume_id: Option<String>,
    with_receipts: Option<bool>,
) -> Result<Value, String> {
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
        if let Some(id) = resume_id {
            cmd["resumeId"] = json!(id);
        }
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
        } else {
            None
        };
        let pending = core.port.start(cmd)?;
        if let Some(epoch) = epoch {
            browser::dismiss_question();
            let _ = app.emit("chat-running", json!({"epoch":epoch,"busy":true}));
        }
        (pending, epoch)
    };
    let reply = tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let result = pending.finish(|_| {})?;
        if let Some(reply) = result["reply"].as_str() {
            if with_receipts == Some(true) && result["taskReceipts"].is_array() {
                return Ok(json!({"reply":reply,"taskReceipts":result["taskReceipts"]}));
            }
            return Ok(json!(reply));
        }
        if let Some(summary) = result["saved"]["summary"].as_str() {
            return Ok(json!(format!("✓ {summary}")));
        }
        Ok(json!("…"))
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

pub(crate) fn b64_encode(bytes: &[u8]) -> String {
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

pub(crate) fn scan_user_stickers(dir: &Path) -> Vec<Value> {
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
            .filter(|s| {
                !s.is_empty() && s.chars().count() <= 24 && !s.contains(['[', ']', '\r', '\n'])
            })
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
pub(crate) fn answer_pet_ask(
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
pub(crate) async fn poll_alarms(
    state: tauri::State<'_, AppState>,
    profile: String,
    ack: Option<String>,
) -> Result<Value, String> {
    let client = {
        let current = state.core.lock().unwrap();
        if state.info.lock().unwrap().profile != profile {
            return Err("profile_changed".into());
        }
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
pub(crate) fn list_user_stickers(state: tauri::State<'_, AppState>) -> Vec<Value> {
    scan_user_stickers(&state.root.join("stickers"))
}

#[tauri::command]
pub(crate) async fn get_routine(
    state: tauri::State<'_, AppState>,
    day: String,
    offset: u32,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"routine","session":"desktop","day":day,"offset":offset}))
    })
    .await
    .map_err(|_| "join_error".to_owned())?
}

#[tauri::command]
pub(crate) async fn record_walk(
    state: tauri::State<'_, AppState>,
    started: i64,
    ended: i64,
    running: bool,
) -> Result<Value, String> {
    let client = state
        .core
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "offline".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut core = client.lock().map_err(|_| "core_busy".to_owned())?;
        core.call(json!({"op":"walk","session":"desktop","started":started,"ended":ended,"running":running}))
    })
    .await
    .map_err(|_| "join_error".to_owned())?
}
