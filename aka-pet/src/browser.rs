//! Built-in WebView2 surfing browser and loopback HTTP tool bridge for aka-core.
//!
//! Opens a persistent, visible Tauri `WebviewWindow` ("browser") sharing Aka's WebView2
//! profile directory so cookies and logins persist. Executes DOM snapshot, click, type,
//! scroll, and navigation scripts at host privilege level via `CoreWebView2::ExecuteScript`.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindow as Window, WebviewWindowBuilder};
#[cfg(target_os = "windows")]
use webview2_com::{CoTaskMemPWSTR, ExecuteScriptCompletedHandler};

const BROWSER_TITLE: &str = "Aka Browser";
const EXEC_TIMEOUT: Duration = Duration::from_secs(12);
const NAV_WAIT_MAX: Duration = Duration::from_secs(7);
const ASK_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_TABS: usize = 6;

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static PENDING_ASK: OnceLock<Mutex<Option<(String, mpsc::Sender<Value>)>>> = OnceLock::new();
static BROWSER_ENABLED: AtomicBool = AtomicBool::new(false);
static SCREEN_VIEW_ENABLED: AtomicBool = AtomicBool::new(false);
static CUA_ENABLED: AtomicBool = AtomicBool::new(false);
static TERMINAL_ENABLED: AtomicBool = AtomicBool::new(false);
static BROWSER_VISIBLE: AtomicBool = AtomicBool::new(false);
static TAB_SEQ: AtomicU64 = AtomicU64::new(1);
static TABS_STATE: OnceLock<Mutex<TabsState>> = OnceLock::new();

#[derive(Default)]
struct TabsState {
    tabs: Vec<TabInfo>,
    active: Option<String>,
}

#[derive(Clone)]
struct TabInfo {
    id: String,
    label: String,
}

fn tabs_state() -> &'static Mutex<TabsState> {
    TABS_STATE.get_or_init(|| Mutex::new(TabsState::default()))
}

pub fn set_tool_permissions(browser: bool, screen_view: bool, cua: bool, terminal: bool) {
    BROWSER_ENABLED.store(browser, Ordering::Relaxed);
    SCREEN_VIEW_ENABLED.store(screen_view, Ordering::Relaxed);
    CUA_ENABLED.store(cua, Ordering::Relaxed);
    TERMINAL_ENABLED.store(terminal, Ordering::Relaxed);
}

pub fn is_browser_enabled() -> bool {
    BROWSER_ENABLED.load(Ordering::Relaxed)
}

pub fn is_screen_view_enabled() -> bool {
    SCREEN_VIEW_ENABLED.load(Ordering::Relaxed)
}

pub fn is_cua_enabled() -> bool {
    CUA_ENABLED.load(Ordering::Relaxed)
}

pub fn is_terminal_enabled() -> bool {
    TERMINAL_ENABLED.load(Ordering::Relaxed)
}

pub fn is_browser_visible() -> bool {
    BROWSER_VISIBLE.load(Ordering::Relaxed)
}

fn raise_browser_window(app: &AppHandle, win: &Window) {
    let w = win.clone();
    let _ = app.run_on_main_thread(move || {
        let _ = w.unminimize();
        let _ = w.show();
        // Briefly toggle always-on-top so Windows 11 reliably raises the window above
        // foreground apps (such as full-screen/maximized video players or Settings).
        let _ = w.set_always_on_top(true);
        let _ = w.set_focus();
        let _ = w.set_always_on_top(false);
    });
}

pub fn set_browser_visible(app: &AppHandle, visible: bool) -> bool {
    BROWSER_VISIBLE.store(visible, Ordering::Relaxed);
    let (tabs_snapshot, active_id) = {
        let mut st = tabs_state().lock().unwrap();
        prune_closed_tabs(app, &mut st);
        (st.tabs.clone(), st.active.clone())
    };
    let mut touched = false;
    for t in tabs_snapshot {
        if let Some(win) = app.get_webview_window(&t.label) {
            if visible {
                if active_id.as_deref() == Some(t.id.as_str()) {
                    raise_browser_window(app, &win);
                    touched = true;
                }
            } else {
                let w = win.clone();
                let _ = app.run_on_main_thread(move || {
                    let _ = w.hide();
                });
                touched = true;
            }
        }
    }
    touched
}

pub fn attach_app(app: AppHandle) {
    let _ = APP_HANDLE.set(app);
}

fn ask_slot() -> &'static Mutex<Option<(String, mpsc::Sender<Value>)>> {
    PENDING_ASK.get_or_init(|| Mutex::new(None))
}

pub fn dismiss_question() {
    if let Some((_, tx)) = ask_slot().lock().unwrap().take() {
        let _ = tx.send(json!({"ok":false,"dismissed":true}));
    }
}

pub fn resolve_pet_ask(id: &str, answer: Value) -> bool {
    let mut guard = ask_slot().lock().unwrap();
    if let Some((pending_id, tx)) = guard.take() {
        if pending_id == id {
            let _ = tx.send(answer);
            return true;
        }
        *guard = Some((pending_id, tx));
    }
    false
}

#[derive(Clone)]
pub struct BridgeInfo {
    pub url: String,
    pub token: String,
}

const SNAPSHOT_JS: &str = r#"(function(){
  try {
    const clean = s => (s || '').replace(/\s+/g, ' ').trim();
    const visible = el => {
      if (!el || !el.getBoundingClientRect) return false;
      const st = getComputedStyle(el);
      if (st.display === 'none' || st.visibility === 'hidden' || Number(st.opacity) === 0) return false;
      const r = el.getBoundingClientRect();
      return r.width > 1 && r.height > 1 && r.bottom >= -40 && r.top <= innerHeight + 120;
    };
    let idx = 0;
    const elements = [];
    const seen = new Set();
    const candidates = document.querySelectorAll(
      'a[href], button, input:not([type="hidden"]), textarea, select, [role="button"], [role="link"], [role="textbox"], [role="searchbox"], [role="tab"], [contenteditable="true"]'
    );
    for (const el of candidates) {
      if (elements.length >= 60) break;
      if (seen.has(el) || !visible(el)) continue;
      seen.add(el);
      idx++;
      const ref = 'e' + idx;
      el.setAttribute('data-aka-ref', ref);
      const tag = el.tagName.toLowerCase();
      const role = el.getAttribute('role') || '';
      const type = tag === 'input' ? (el.getAttribute('type') || 'text') : '';
      const label = clean(
        el.getAttribute('aria-label') ||
        el.getAttribute('placeholder') ||
        el.getAttribute('title') ||
        el.innerText ||
        el.value ||
        ''
      ).slice(0, 80);
      const href = tag === 'a' ? (el.getAttribute('href') || '').slice(0, 120) : '';
      if (!label && !href && tag !== 'input' && tag !== 'textarea' && tag !== 'select') continue;
      const item = { ref, tag };
      if (role) item.role = role;
      if (type) item.type = type;
      if (label) item.label = label;
      if (href) item.href = href;
      if ((tag === 'input' || tag === 'textarea') && typeof el.value === 'string' && el.value) {
        item.value = el.value.slice(0, 80);
      }
      elements.push(item);
    }
    const rawText = (document.body && document.body.innerText) ? document.body.innerText : '';
    const lines = rawText.split(/\r?\n/).map(clean).filter(Boolean);
    const text = lines.join('\n').slice(0, 3600);
    return {
      ok: true,
      url: location.href,
      title: document.title || '',
      article: (() => {
        const posts = document.querySelectorAll('article,[role="article"]');
        if (posts.length !== 1 || posts[0].closest('[contenteditable="true"]')) return '';
        const excerpts = [...posts[0].querySelectorAll('p')].filter(p => p.getClientRects().length &&
          !p.closest('form,aside,nav,[contenteditable="true"],[hidden],[aria-hidden="true"]'));
        return excerpts.slice(0,6).map(p => clean(p.innerText)).join(' ').slice(0,300);
      })(),
      readyState: document.readyState,
      scrollY: Math.round(window.scrollY || 0),
      scrollHeight: Math.round((document.documentElement && document.documentElement.scrollHeight) || 0),
      viewportHeight: Math.round(window.innerHeight || 0),
      text,
      elements,
      untrusted_web_content: true
    };
  } catch (err) {
    return { ok: false, error: String(err) };
  }
})()"#;

fn make_token(port: u16) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut hasher = Sha256::new();
    hasher.update(format!("aka-bridge:{}:{}:{now}", std::process::id(), port));
    hasher
        .finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn start_bridge(profile_dir: PathBuf) -> Result<BridgeInfo, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("bridge_bind_failed: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("bridge_addr_failed: {e}"))?
        .port();
    let token = make_token(port);
    let url = format!("http://127.0.0.1:{port}/tool");

    let expected_token = token.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let profile_c = profile_dir.clone();
            let token_c = expected_token.clone();
            thread::spawn(move || {
                handle_connection(stream, &profile_c, &token_c);
            });
        }
    });

    Ok(BridgeInfo { url, token })
}

fn write_http(mut stream: TcpStream, status: &str, body: &Value) {
    let payload = body.to_string();
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn handle_connection(
    stream: TcpStream,
    profile_dir: &PathBuf,
    expected_token: &str,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(stream);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 || parts[0] != "POST" || parts[1] != "/tool" {
        write_http(
            reader.into_inner(),
            "404 Not Found",
            &json!({"ok": false, "error": "not_found"}),
        );
        return;
    }

    let mut content_length: usize = 0;
    let mut auth_ok = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            } else if key == "authorization" {
                if let Some(tok) = val.strip_prefix("Bearer ") {
                    auth_ok = tok.trim() == expected_token;
                }
            }
        }
    }

    if !auth_ok {
        write_http(
            reader.into_inner(),
            "401 Unauthorized",
            &json!({"ok": false, "error": "unauthorized"}),
        );
        return;
    }
    if content_length == 0 || content_length > 256 * 1024 {
        write_http(
            reader.into_inner(),
            "400 Bad Request",
            &json!({"ok": false, "error": "invalid_body_length"}),
        );
        return;
    }

    let mut body = vec![0u8; content_length];
    if reader.read_exact(&mut body).is_err() {
        write_http(
            reader.into_inner(),
            "400 Bad Request",
            &json!({"ok": false, "error": "incomplete_body"}),
        );
        return;
    }

    let req: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            write_http(
                reader.into_inner(),
                "400 Bad Request",
                &json!({"ok": false, "error": "invalid_json"}),
            );
            return;
        }
    };

    let tool = req["tool"].as_str().unwrap_or("");
    let args = &req["args"];
    let epoch = req["epoch"].as_u64().unwrap_or(0);
    crate::takeover::enter(epoch);
    let result = match APP_HANDLE.get() {
        Some(_) if epoch != 0 && !crate::takeover::current(epoch) =>
            json!({"ok":false,"error":"user_takeover"}),
        Some(app) => dispatch_browser_tool(app, profile_dir, tool, args),
        None => json!({"ok": false, "error": "app_not_ready"}),
    };
    write_http(reader.into_inner(), "200 OK", &result);
}

fn emit_status(app: &AppHandle, text: &str) {
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("agent-status", text);
    }
}

fn emit_act(app: &AppHandle, act: &str) {
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("agent-act", act);
    }
}

fn emit_browser_state(app: &AppHandle, open: bool, act: Option<&str>) {
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.emit("browser-state", json!({ "open": open, "act": act }));
    }
}

fn classify_site_act(host: &str) -> &'static str {
    let h = host.to_ascii_lowercase();
    if h.contains("bilibili")
        || h.contains("youtube")
        || h.contains("youtu.be")
        || h.contains("douyin")
        || h.contains("tiktok")
        || h.contains("twitch")
    {
        "watch-video"
    } else if h.contains("zhihu")
        || h.contains("weibo")
        || h.contains("reddit")
        || h.contains("xiaohongshu")
        || h.contains("tieba")
        || h.contains("x.com")
        || h.contains("twitter")
        || h.contains("miyoushe")
        || h.contains("hoyolab")
        || h.contains("nga")
        || h.contains("taptap")
        || h.contains("douban")
        || h.contains("v2ex")
        || h.contains("hupu")
        || h.contains("bbs")
        || h.contains("forum")
    {
        "browse-forum"
    } else {
        "browse-read"
    }
}

#[cfg(target_os = "windows")]
fn eval_json(win: &Window, script: &str) -> Result<Value, String> {
    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    let owned = script.to_owned();
    win.with_webview(move |view| unsafe {
        let webview = match view.controller().CoreWebView2() {
            Ok(w) => w,
            Err(e) => {
                let _ = tx.send(Err(format!("webview_unavailable: {e}")));
                return;
            }
        };
        let js_w = CoTaskMemPWSTR::from(owned.as_str());
        let tx_cb = tx.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, result| {
            let out = match hr {
                Ok(()) => Ok(result),
                Err(e) => Err(format!("exec_script_failed: {e}")),
            };
            let _ = tx_cb.send(out);
            Ok(())
        }));
        if let Err(e) = webview.ExecuteScript(*js_w.as_ref().as_pcwstr(), &handler) {
            let _ = tx.send(Err(format!("exec_script_invoke_failed: {e}")));
        }
    })
    .map_err(|e| format!("with_webview_failed: {e}"))?;

    let raw = rx
        .recv_timeout(EXEC_TIMEOUT)
        .map_err(|_| "exec_script_timeout".to_owned())??;
    serde_json::from_str::<Value>(&raw).map_err(|e| format!("exec_script_parse_failed: {e}"))
}

#[cfg(not(target_os = "windows"))]
fn eval_json(win: &Window, script: &str) -> Result<Value, String> {
    static EVAL_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = EVAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let marker = format!("__AKA_EVAL_{seq}__:");
    let wrapped = format!(
        r#"(function(){{
            const __prev = document.title;
            try {{
                const __res = (function(){{ return ({script}); }})();
                document.title = {marker_json} + JSON.stringify(__res === undefined ? null : __res);
                setTimeout(function(){{ if (document.title.startsWith({marker_json})) document.title = __prev; }}, 450);
            }} catch (__err) {{
                document.title = {marker_json} + JSON.stringify({{ ok: false, error: String(__err) }});
                setTimeout(function(){{ if (document.title.startsWith({marker_json})) document.title = __prev; }}, 450);
            }}
        }})()"#,
        script = script,
        marker_json = serde_json::to_string(&marker).unwrap_or_else(|_| "\"__AKA_EVAL__:\"".into()),
    );
    win.eval(&wrapped).map_err(|e| format!("eval_failed: {e}"))?;
    let deadline = Instant::now() + Duration::from_millis(2500);
    while Instant::now() < deadline {
        if let Ok(title) = win.title() {
            if let Some(payload) = title.strip_prefix(&marker) {
                if let Ok(val) = serde_json::from_str::<Value>(payload) {
                    return Ok(val);
                }
            }
        }
        thread::sleep(Duration::from_millis(35));
    }
    let url = win.url().map(|u| u.to_string()).unwrap_or_default();
    let title = win.title().unwrap_or_default();
    Ok(json!({ "ok": true, "url": url, "title": title, "readyState": "complete" }))
}

fn wait_ready(win: &Window) {
    let deadline = Instant::now() + NAV_WAIT_MAX;
    while Instant::now() < deadline {
        if let Ok(v) = eval_json(win, "document.readyState") {
            if v.as_str() == Some("complete") {
                break;
            }
        }
        thread::sleep(Duration::from_millis(220));
    }
    thread::sleep(Duration::from_millis(420));
}

fn prune_closed_tabs(app: &AppHandle, st: &mut TabsState) {
    st.tabs.retain(|t| app.get_webview_window(&t.label).is_some());
    if let Some(act) = &st.active {
        if !st.tabs.iter().any(|t| &t.id == act) {
            st.active = st.tabs.last().map(|t| t.id.clone());
        }
    } else {
        st.active = st.tabs.last().map(|t| t.id.clone());
    }
}

fn create_new_tab(app: &AppHandle, profile_dir: &PathBuf, url: Url) -> Result<(String, Window), String> {
    {
        let mut st = tabs_state().lock().unwrap();
        prune_closed_tabs(app, &mut st);
        if st.tabs.len() >= MAX_TABS {
            return Err("max_tabs_reached".into());
        }
    }
    let seq = TAB_SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!("t{seq}");
    let label = format!("browser-{id}");
    let title = format!("{BROWSER_TITLE} [{id}]");
    let show_now = is_browser_visible();
    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(&title)
        .inner_size(1080.0, 720.0)
        .resizable(true)
        .visible(show_now)
        .focused(show_now)
        .data_directory(profile_dir.clone())
        .build()
        .map_err(|e| format!("create_browser_failed: {e}"))?;
    if show_now {
        raise_browser_window(app, &win);
    }
    {
        let mut st = tabs_state().lock().unwrap();
        st.tabs.push(TabInfo {
            id: id.clone(),
            label,
        });
        st.active = Some(id.clone());
    }
    Ok((id, win))
}

fn ensure_browser_window(app: &AppHandle, profile_dir: &PathBuf, url: Url) -> Result<Window, String> {
    let existing_label = {
        let mut st = tabs_state().lock().unwrap();
        prune_closed_tabs(app, &mut st);
        st.active
            .as_ref()
            .and_then(|aid| st.tabs.iter().find(|t| &t.id == aid))
            .map(|t| t.label.clone())
    };
    if let Some(label) = existing_label {
        if let Some(win) = app.get_webview_window(&label) {
            if is_browser_visible() {
                raise_browser_window(app, &win);
            }
            win.navigate(url).map_err(|e| format!("navigate_failed: {e}"))?;
            return Ok(win);
        }
    }
    create_new_tab(app, profile_dir, url).map(|(_, w)| w)
}

fn get_open_browser(app: &AppHandle) -> Result<Window, Value> {
    let label = {
        let mut st = tabs_state().lock().unwrap();
        prune_closed_tabs(app, &mut st);
        st.active
            .as_ref()
            .and_then(|aid| st.tabs.iter().find(|t| &t.id == aid))
            .map(|t| t.label.clone())
    };
    label
        .and_then(|l| app.get_webview_window(&l))
        .ok_or_else(|| json!({"ok": false, "error": "browser_not_open", "hint": "Call browser_open(url) first."}))
}

fn dispatch_browser_tool(app: &AppHandle, profile_dir: &PathBuf, tool: &str, args: &Value) -> Value {
    if (tool.starts_with("browser_") || tool == "douyin_transcribe") && !is_browser_enabled() {
        return json!({
            "ok": false,
            "error": "browser_tool_disabled",
            "hint": "Browser surfing is turned off in Tools settings."
        });
    }
    if matches!(
        tool,
        "pet_look_screen" | "pet_capture_window" | "cua_zoom" | "cua_windows"
    ) && !is_screen_view_enabled()
    {
        return json!({
            "ok": false,
            "error": "screen_view_disabled",
            "hint": "Screen visual perception is turned off in Tools settings."
        });
    }
    match tool {
        "douyin_transcribe" => {
            let raw = args["url"].as_str().unwrap_or("").trim();
            emit_status(app, "正在提取并识别抖音视频语音…");
            let cfg = crate::current_asr_config(app);
            crate::douyin::transcribe_douyin_link(raw, &cfg)
        }
        "pet_notify" => {
            if let Some(status) = args["status"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                emit_status(app, status);
            }
            if let Some(act) = args["act"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                emit_act(app, act);
            }
            json!({ "ok": true })
        }
        "pet_ask" => {
            let question = args["question"].as_str().unwrap_or("").trim();
            let options: Vec<String> = args["options"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
                        .take(4)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            if question.is_empty() || options.is_empty() {
                return json!({"ok": false, "error": "invalid_ask_arguments"});
            }
            let ask_id = format!(
                "ask-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis()
            );
            let (tx, rx) = mpsc::channel::<Value>();
            {
                let mut guard = ask_slot().lock().unwrap();
                if let Some((_, old_tx)) = guard.take() {
                    let _ = old_tx.send(json!({"ok": true, "dismissed": true}));
                }
                if crate::takeover::superseded() {
                    return json!({"ok":false,"dismissed":true});
                }
                *guard = Some((ask_id.clone(), tx));
            }
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.emit(
                    "pet-ask",
                    json!({ "id": ask_id, "question": question, "options": options }),
                );
            } else {
                *ask_slot().lock().unwrap() = None;
                return json!({"ok": false, "error": "pet_window_unavailable"});
            }
            match rx.recv_timeout(ASK_TIMEOUT) {
                Ok(ans) => {
                    #[cfg(target_os="windows")]
                    if ans["index"].is_number() { crate::takeover::acknowledge_input(); }
                    ans
                },
                Err(_) => {
                    let mut guard = ask_slot().lock().unwrap();
                    if guard.as_ref().is_some_and(|(id, _)| id == &ask_id) {
                        *guard = None;
                    }
                    json!({"ok": true, "dismissed": true, "timeout": true})
                }
            }
        }
        "browser_open" => {
            let raw_url = args["url"].as_str().unwrap_or("").trim();
            let parsed = match Url::parse(raw_url) {
                Ok(u) if matches!(u.scheme(), "http" | "https") => u,
                _ => return json!({"ok": false, "error": "invalid_url"}),
            };
            let host = parsed.host_str().unwrap_or("网页").to_owned();
            let site_act = classify_site_act(&host);
            emit_status(app, &format!("正在打开 {host}…"));
            emit_act(app, site_act);
            match ensure_browser_window(app, profile_dir, parsed) {
                Ok(win) => {
                    emit_browser_state(app, true, Some(site_act));
                    wait_ready(&win);
                    eval_json(&win, SNAPSHOT_JS)
                        .unwrap_or_else(|e| json!({"ok": false, "error": e}))
                }
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        "browser_snapshot" => {
            emit_status(app, "正在查看页面…");
            emit_act(app, "browse-read");
            match get_open_browser(app) {
                Ok(win) => {
                    let mut snapshot = eval_json(&win, SNAPSHOT_JS)
                        .unwrap_or_else(|e| json!({"ok": false, "error": e}));
                    if let Some(fields) = snapshot.as_object_mut() {
                        fields.remove("noPage");
                    }
                    snapshot
                }
                Err(v) if v["error"] == "browser_not_open" =>
                    json!({"ok":false,"error":"browser_not_open","noPage":true}),
                Err(v) => v,
            }
        }
        "browser_click" => {
            emit_status(app, "正在点击页面元素…");
            emit_act(app, "gentle-tap");
            let win = match get_open_browser(app) {
                Ok(w) => w,
                Err(v) => return v,
            };
            let ref_id = args["ref"].as_str().unwrap_or("").trim();
            let text = args["text"].as_str().unwrap_or("").trim();
            if ref_id.is_empty() && text.is_empty() {
                return json!({"ok": false, "error": "missing_ref_or_text"});
            }
            let js = format!(
                r#"(function(){{
                  const refId = {ref_json};
                  const wantText = {text_json};
                  let el = refId ? document.querySelector('[data-aka-ref="' + refId.replace(/"/g, '') + '"]') : null;
                  if (!el && wantText) {{
                    const q = wantText.toLowerCase();
                    for (const c of document.querySelectorAll('a,button,[role="button"],[role="link"],input[type="submit"],[role="tab"]')) {{
                      const t = (c.innerText || c.getAttribute('aria-label') || c.value || '').trim().toLowerCase();
                      if (t && (t === q || t.includes(q))) {{ el = c; break; }}
                    }}
                  }}
                  if (!el) return {{ ok: false, error: 'element_not_found' }};
                  el.scrollIntoView({{ block: 'center', inline: 'nearest' }});
                  if (el.tagName === 'A' && el.getAttribute('target') === '_blank') {{
                    el.removeAttribute('target');
                  }}
                  el.click();
                  return {{ ok: true, clicked: (el.innerText || el.getAttribute('aria-label') || el.tagName).trim().slice(0, 80) }};
                }})()"#,
                ref_json = json!(ref_id),
                text_json = json!(text),
            );
            match eval_json(&win, &js) {
                Ok(click_res) if click_res["ok"] == true => {
                    thread::sleep(Duration::from_millis(650));
                    wait_ready(&win);
                    let mut snap = eval_json(&win, SNAPSHOT_JS)
                        .unwrap_or_else(|e| json!({"ok": false, "error": e}));
                    snap["clicked"] = click_res["clicked"].clone();
                    snap
                }
                Ok(err_res) => err_res,
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        "browser_type" => {
            emit_status(app, "正在输入内容…");
            emit_act(app, "type-comment");
            let win = match get_open_browser(app) {
                Ok(w) => w,
                Err(v) => return v,
            };
            let ref_id = args["ref"].as_str().unwrap_or("").trim();
            let text = args["text"].as_str().unwrap_or("");
            let submit = args["submit"].as_bool().unwrap_or(false);
            if ref_id.is_empty() {
                return json!({"ok": false, "error": "missing_ref"});
            }
            let js = format!(
                r#"(function(){{
                  const refId = {ref_json};
                  const text = {text_json};
                  const submit = {submit_json};
                  const el = document.querySelector('[data-aka-ref="' + refId.replace(/"/g, '') + '"]');
                  if (!el) return {{ ok: false, error: 'element_not_found' }};
                  el.scrollIntoView({{ block: 'center', inline: 'nearest' }});
                  el.focus();
                  if (el.isContentEditable) {{
                    el.textContent = text;
                  }} else {{
                    const proto = el.tagName === 'TEXTAREA'
                      ? HTMLTextAreaElement.prototype
                      : HTMLInputElement.prototype;
                    const desc = Object.getOwnPropertyDescriptor(proto, 'value');
                    if (desc && desc.set) desc.set.call(el, text);
                    else el.value = text;
                  }}
                  el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                  el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                  if (submit) {{
                    const ev = {{ key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true, cancelable: true }};
                    el.dispatchEvent(new KeyboardEvent('keydown', ev));
                    el.dispatchEvent(new KeyboardEvent('keypress', ev));
                    el.dispatchEvent(new KeyboardEvent('keyup', ev));
                    if (el.form) {{
                      if (typeof el.form.requestSubmit === 'function') el.form.requestSubmit();
                      else el.form.submit();
                    }}
                  }}
                  return {{ ok: true }};
                }})()"#,
                ref_json = json!(ref_id),
                text_json = json!(text),
                submit_json = json!(submit),
            );
            match eval_json(&win, &js) {
                Ok(res) if res["ok"] == true => {
                    if submit {
                        thread::sleep(Duration::from_millis(750));
                        wait_ready(&win);
                    } else {
                        thread::sleep(Duration::from_millis(180));
                    }
                    eval_json(&win, SNAPSHOT_JS)
                        .unwrap_or_else(|e| json!({"ok": false, "error": e}))
                }
                Ok(err_res) => err_res,
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        "browser_press_key" => {
            let key = args["key"].as_str().unwrap_or("").trim();
            if key.is_empty() || key.len() > 24 {
                return json!({"ok": false, "error": "invalid_key"});
            }
            emit_status(app, &format!("正在按键 {key}…"));
            emit_act(app, "gentle-tap");
            let win = match get_open_browser(app) {
                Ok(w) => w,
                Err(v) => return v,
            };
            let js = format!(
                r#"(function(){{
                  const key = {key_json};
                  const target = document.activeElement || document.body;
                  const ev = {{ key, code: key, bubbles: true, cancelable: true }};
                  target.dispatchEvent(new KeyboardEvent('keydown', ev));
                  target.dispatchEvent(new KeyboardEvent('keypress', ev));
                  target.dispatchEvent(new KeyboardEvent('keyup', ev));
                  if (key === 'PageDown' || key === 'Space' || key === ' ') window.scrollBy(0, Math.round(innerHeight * 0.8));
                  else if (key === 'PageUp') window.scrollBy(0, -Math.round(innerHeight * 0.8));
                  else if (key === 'ArrowDown') window.scrollBy(0, 140);
                  else if (key === 'ArrowUp') window.scrollBy(0, -140);
                  else if (key === 'Enter' && target.form) {{
                    if (typeof target.form.requestSubmit === 'function') target.form.requestSubmit();
                    else target.form.submit();
                  }}
                  return {{ ok: true, key }};
                }})()"#,
                key_json = json!(key),
            );
            let _ = eval_json(&win, &js);
            thread::sleep(Duration::from_millis(350));
            wait_ready(&win);
            eval_json(&win, SNAPSHOT_JS).unwrap_or_else(|e| json!({"ok": false, "error": e}))
        }
        "browser_scroll" => {
            emit_status(app, "正在滚动页面…");
            emit_act(app, "scroll-phone");
            let win = match get_open_browser(app) {
                Ok(w) => w,
                Err(v) => return v,
            };
            let dir = args["direction"].as_str().unwrap_or("down");
            let amount = args["amount"].as_i64().unwrap_or(520).clamp(100, 3000);
            let js = match dir {
                "up" => format!("(function(){{ window.scrollBy(0, -{amount}); return true; }})()"),
                "top" => "(function(){ window.scrollTo(0, 0); return true; })()".into(),
                "bottom" => "(function(){ window.scrollTo(0, document.documentElement.scrollHeight); return true; })()".into(),
                _ => format!("(function(){{ window.scrollBy(0, {amount}); return true; }})()"),
            };
            let _ = eval_json(&win, &js);
            thread::sleep(Duration::from_millis(250));
            eval_json(&win, SNAPSHOT_JS).unwrap_or_else(|e| json!({"ok": false, "error": e}))
        }
        "browser_back" => {
            emit_status(app, "正在返回上一页…");
            let win = match get_open_browser(app) {
                Ok(w) => w,
                Err(v) => return v,
            };
            let _ = eval_json(&win, "(function(){ window.history.back(); return true; })()");
            thread::sleep(Duration::from_millis(650));
            wait_ready(&win);
            eval_json(&win, SNAPSHOT_JS).unwrap_or_else(|e| json!({"ok": false, "error": e}))
        }
        "browser_close" => {
            let (label, has_more) = {
                let mut st = tabs_state().lock().unwrap();
                prune_closed_tabs(app, &mut st);
                let removed_label = st
                    .active
                    .as_ref()
                    .and_then(|aid| st.tabs.iter().position(|t| &t.id == aid))
                    .map(|idx| {
                        let removed = st.tabs.remove(idx);
                        st.active = st.tabs.last().map(|t| t.id.clone());
                        removed.label
                    });
                (removed_label, !st.tabs.is_empty())
            };
            if let Some(l) = label {
                if let Some(win) = app.get_webview_window(&l) {
                    let _ = win.close();
                }
            }
            if !has_more {
                emit_browser_state(app, false, None);
            }
            json!({"ok": true, "closed": true})
        }
        "browser_tabs" => {
            let action = args["action"].as_str().unwrap_or("list");
            match action {
                "new" => {
                    let raw_url = args["url"].as_str().unwrap_or("https://www.bing.com").trim();
                    let parsed = match Url::parse(raw_url) {
                        Ok(u) if matches!(u.scheme(), "http" | "https") => u,
                        _ => return json!({"ok": false, "error": "invalid_url"}),
                    };
                    let host = parsed.host_str().unwrap_or("新标签").to_owned();
                    let site_act = classify_site_act(&host);
                    emit_status(app, &format!("正在新标签打开 {host}…"));
                    emit_act(app, site_act);
                    match create_new_tab(app, profile_dir, parsed) {
                        Ok((id, win)) => {
                            emit_browser_state(app, true, Some(site_act));
                            wait_ready(&win);
                            let mut snap = eval_json(&win, SNAPSHOT_JS)
                                .unwrap_or_else(|e| json!({"ok": false, "error": e}));
                            snap["tabId"] = json!(id);
                            snap
                        }
                        Err(e) => json!({"ok": false, "error": e}),
                    }
                }
                "switch" => {
                    let target_id = args["id"].as_str().unwrap_or("").trim();
                    let found_label = {
                        let mut st = tabs_state().lock().unwrap();
                        prune_closed_tabs(app, &mut st);
                        let found = st
                            .tabs
                            .iter()
                            .find(|t| t.id == target_id)
                            .map(|t| (t.id.clone(), t.label.clone()));
                        if let Some((id, label)) = found {
                            st.active = Some(id);
                            Some(label)
                        } else {
                            None
                        }
                    };
                    match found_label.and_then(|l| app.get_webview_window(&l)) {
                        Some(win) => {
                            if is_browser_visible() {
                                let _ = win.show();
                                let _ = win.unminimize();
                                let _ = win.set_focus();
                            }
                            let mut snap = eval_json(&win, SNAPSHOT_JS)
                                .unwrap_or_else(|e| json!({"ok": false, "error": e}));
                            snap["tabId"] = json!(target_id);
                            snap
                        }
                        None => json!({"ok": false, "error": "tab_not_found"}),
                    }
                }
                "close" => {
                    let target_id = args["id"].as_str().unwrap_or("").trim();
                    let (removed_label, has_more) = {
                        let mut st = tabs_state().lock().unwrap();
                        prune_closed_tabs(app, &mut st);
                        let idx = if target_id.is_empty() {
                            st.active
                                .as_ref()
                                .and_then(|aid| st.tabs.iter().position(|t| &t.id == aid))
                        } else {
                            st.tabs.iter().position(|t| t.id == target_id)
                        };
                        let removed_label = idx.map(|i| {
                            let removed = st.tabs.remove(i);
                            if st.active.as_deref() == Some(removed.id.as_str()) {
                                st.active = st.tabs.last().map(|t| t.id.clone());
                            }
                            removed.label
                        });
                        (removed_label, !st.tabs.is_empty())
                    };
                    if let Some(l) = removed_label {
                        if let Some(win) = app.get_webview_window(&l) {
                            let _ = win.close();
                        }
                        if !has_more {
                            emit_browser_state(app, false, None);
                        }
                        json!({"ok": true, "closed": true})
                    } else {
                        json!({"ok": false, "error": "tab_not_found"})
                    }
                }
                _ => {
                    let (tabs_snapshot, active_id) = {
                        let mut st = tabs_state().lock().unwrap();
                        prune_closed_tabs(app, &mut st);
                        (st.tabs.clone(), st.active.clone())
                    };
                    let mut list = Vec::with_capacity(tabs_snapshot.len());
                    for t in tabs_snapshot {
                        let meta = app
                            .get_webview_window(&t.label)
                            .and_then(|w| eval_json(&w, "({ url: location.href, title: document.title || '' })").ok())
                            .unwrap_or_else(|| json!({}));
                        list.push(json!({
                            "id": t.id,
                            "active": active_id.as_deref() == Some(t.id.as_str()),
                            "url": meta["url"],
                            "title": meta["title"],
                        }));
                    }
                    json!({ "ok": true, "tabs": list })
                }
            }
        }
        "browser_show_window" => {
            let visible = args["visible"].as_bool().unwrap_or(true);
            let applied = set_browser_visible(app, visible);
            emit_status(
                app,
                if visible {
                    "已展开内置浏览器"
                } else {
                    "已将内置浏览器收到后台"
                },
            );
            if visible && !applied {
                json!({
                    "ok": false,
                    "error": "no_open_browser_tab",
                    "visible": true,
                    "hasOpenTab": false,
                    "hint": "Window visibility is now enabled, but no browser tab is open yet (previous tabs close when the app restarts). Call browser_open(url) now and the window will appear on the user's desktop."
                })
            } else {
                json!({ "ok": true, "visible": visible, "hasOpenTab": applied })
            }
        }
        "browser_screenshot" => {
            emit_status(app, "正在截取网页画面…");
            emit_act(app, "take-photo");
            let win = match get_open_browser(app) {
                Ok(w) => w,
                Err(v) => return v,
            };
            if !is_browser_visible() {
                return json!({
                    "ok": false,
                    "error": "browser_hidden",
                    "hint": "The browser window is tucked away in the background. Use browser_snapshot for DOM/text, or call browser_show_window(visible=true) only if the user wants it shown."
                });
            }
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
            thread::sleep(Duration::from_millis(160));
            let (pos, size) = match (win.outer_position(), win.outer_size()) {
                (Ok(p), Ok(s)) => (p, s),
                _ => return json!({"ok": false, "error": "browser_bounds_unavailable"}),
            };
            let meta = eval_json(&win, "({ url: location.href, title: document.title || '' })")
                .unwrap_or_else(|_| json!({}));
            match crate::capture::capture_rect_png_data_url(
                pos.x,
                pos.y,
                size.width as i32,
                size.height as i32,
                1100,
            ) {
                Ok((w, h, data_url)) => json!({
                    "ok": true,
                    "url": meta["url"],
                    "title": meta["title"],
                    "width": w,
                    "height": h,
                    "image_data_url": data_url
                }),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        "pet_look_screen" => {
            emit_status(app, "正在举机拍照看屏幕…");
            emit_act(app, "take-photo");
            match crate::capture::capture_primary_screen(1920) {
                Ok((w, h, data_url)) => json!({
                    "ok": true,
                    "window_rect": { "x": 0, "y": 0, "width": w, "height": h },
                    "width": w,
                    "height": h,
                    "image_data_url": data_url
                }),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        "pet_capture_window" => {
            let title = args["title"].as_str().unwrap_or("").trim();
            let bring_front = args["bring_front"].as_bool().unwrap_or(true);
            emit_status(
                app,
                if title.is_empty() {
                    "正在举机拍摄当前窗口…"
                } else {
                    "正在举机拍摄目标窗口…"
                },
            );
            emit_act(app, "take-photo");
            crate::cua::capture_window(title, bring_front)
        }
        "cua_controls" => {
            if !is_screen_view_enabled() || !is_cua_enabled() || crate::takeover::stopped() {
                return json!({"ok":false,"error":"desktop_permissions_or_takeover"});
            }
            match crate::controls::confirmation(args) {
                Err(error) => return json!({"ok":false,"error":error,"instruction":"Inspect again and supply the exact target and label."}),
                Ok(Some(question)) => {
                    let answer = dispatch_browser_tool(app, profile_dir, "pet_ask",
                        &json!({"question":question,"options":["取消","允许本次操作"]}));
                    if answer["index"] != 1 || answer["choice"] != "允许本次操作" {
                        return json!({"ok":false,"error":"user_takeover"});
                    }
                }
                Ok(None) => {}
            }
            emit_status(app, "正在核对窗口控件…");
            crate::controls::run(args)
        }
        "cua_windows" => {
            emit_status(app, "正在查看打开的窗口…");
            emit_act(app, "peek-screen");
            crate::cua::list_windows()
        }
        "cua_zoom" => {
            emit_status(app, "正在放大查看屏幕局部…");
            emit_act(app, "take-photo");
            let x = args["x"].as_i64().unwrap_or(0) as i32;
            let y = args["y"].as_i64().unwrap_or(0) as i32;
            let w = args["width"].as_i64().unwrap_or(480) as i32;
            let h = args["height"].as_i64().unwrap_or(320) as i32;
            crate::cua::zoom_screen(x, y, w, h)
        }
        "cua_wait" => {
            let ms = args["ms"].as_u64().unwrap_or(500).clamp(100, 5000);
            emit_status(app, "等待界面响应…");
            thread::sleep(Duration::from_millis(ms));
            json!({ "ok": true, "waitedMs": ms })
        }
        cua_act
            if matches!(
                cua_act,
                "cua_click"
                    | "cua_move"
                    | "cua_drag"
                    | "cua_scroll"
                    | "cua_type"
                    | "cua_key"
                    | "cua_focus"
            ) =>
        {
            if crate::takeover::stopped() {
                return json!({"ok":false,"error":"user_takeover"});
            }
            if !is_cua_enabled() {
                return json!({
                    "ok": false,
                    "error": "cua_disabled",
                    "hint": "Desktop mouse/keyboard control is turned off in Settings."
                });
            }
            let act = match cua_act {
                "cua_type" => "type-comment",
                "cua_scroll" => "scroll-phone",
                _ => "gentle-tap",
            };
            emit_act(app, act);
            match cua_act {
                "cua_click" => {
                    let x = args["x"].as_i64().unwrap_or(0) as i32;
                    let y = args["y"].as_i64().unwrap_or(0) as i32;
                    let button = args["button"].as_str().unwrap_or("left");
                    let double = args["double"].as_bool().unwrap_or(false);
                    emit_status(app, &format!("正在点击 ({x}, {y})…"));
                    crate::cua::click(x, y, button, double)
                }
                "cua_move" => {
                    let x = args["x"].as_i64().unwrap_or(0) as i32;
                    let y = args["y"].as_i64().unwrap_or(0) as i32;
                    crate::cua::move_cursor(x, y)
                }
                "cua_drag" => {
                    let fx = args["from_x"].as_i64().unwrap_or(0) as i32;
                    let fy = args["from_y"].as_i64().unwrap_or(0) as i32;
                    let tx = args["to_x"].as_i64().unwrap_or(0) as i32;
                    let ty = args["to_y"].as_i64().unwrap_or(0) as i32;
                    emit_status(app, "正在拖拽鼠标…");
                    crate::cua::drag(fx, fy, tx, ty)
                }
                "cua_scroll" => {
                    let x = args["x"].as_i64().map(|v| v as i32);
                    let y = args["y"].as_i64().map(|v| v as i32);
                    let delta = args["delta"].as_i64().unwrap_or(-360) as i32;
                    emit_status(app, "正在滚动屏幕…");
                    crate::cua::scroll(x, y, delta)
                }
                "cua_type" => {
                    if !is_terminal_enabled() && crate::cua::foreground_is_terminal() {
                        return json!({
                            "ok": false,
                            "error": "terminal_disabled",
                            "hint": "Typing into a terminal window is blocked while Terminal permission is off in Settings -> Tool Library."
                        });
                    }
                    let text = args["text"].as_str().unwrap_or("");
                    emit_status(app, "正在键盘输入…");
                    crate::cua::type_text(text)
                }
                "cua_key" => {
                    let key = args["key"].as_str().unwrap_or("");
                    if !is_terminal_enabled()
                        && (crate::cua::opens_run_box(key) || crate::cua::foreground_is_terminal())
                    {
                        return json!({
                            "ok": false,
                            "error": "terminal_disabled",
                            "hint": "Pressing keys in a terminal window or opening Win+R is blocked while Terminal permission is off in Settings -> Tool Library."
                        });
                    }
                    emit_status(app, &format!("正在按键 {key}…"));
                    crate::cua::press_key_combo(key)
                }
                "cua_focus" => {
                    let title = args["title"].as_str().unwrap_or("");
                    emit_status(app, &format!("正在切换窗口 {title}…"));
                    crate::cua::focus_window(title)
                }
                _ => json!({"ok": false, "error": "unknown_cua_tool"}),
            }
        }
        _ => json!({"ok": false, "error": "unknown_browser_tool"}),
    }
}
