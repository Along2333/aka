//! Agent tool definitions, safety checks, and execution dispatch for aka-core.
//!
//! Built-in tools (`get_time`, `web_fetch`, `memory_search`, `memory_remember`, `memory_plan`)
//! run directly inside aka-core. Browser tools (`browser_*`) are forwarded to aka-pet's
//! loopback WebView2 bridge when `AKA_TOOL_BRIDGE_URL` is configured.
mod execute;
mod helpers;
mod schema;

pub use execute::execute_tool;
pub use helpers::*;
pub use schema::tool_definitions;
use crate::{
    alarms::AlarmStore,
    frontier::{Certainty, FrontierState, TimeWindow},
    intentions::Status as PlanStatus,
    mind::{Action, Context, Mind},
    store::Store,
};
use reqwest::{Client, Url};
use serde_json::{json, Value};
use std::{env, net::IpAddr, time::Duration};

pub const MAX_AGENT_STEPS: usize = 20;
pub const FOCUS_STEPS: usize = 12;
const MAX_FETCH_BYTES: usize = 512 * 1024;
pub const MAX_TOOL_OUTPUT_CHARS: usize = 8000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ToolPermissions {
    pub browser: bool,
    pub screen_view: bool,
    pub cua: bool,
    pub terminal: bool,
}

impl ToolPermissions {
    pub fn from_env() -> Self {
        let flag = |name: &str| {
            env::var(name)
                .ok()
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        };
        Self {
            browser: flag("AKA_ALLOW_BROWSER"),
            screen_view: flag("AKA_ALLOW_SCREEN_VIEW"),
            cua: flag("AKA_ALLOW_CUA"),
            terminal: flag("AKA_ALLOW_TERMINAL"),
        }
    }
}

#[derive(Clone)]
pub struct ToolBridge {
    client: Client,
    url: String,
    token: String,
    pub epoch: u64,
}

impl ToolBridge {
    pub fn from_env() -> Option<Self> {
        let url = env::var("AKA_TOOL_BRIDGE_URL")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())?;
        let token = env::var("AKA_TOOL_BRIDGE_TOKEN")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())?;
        let parsed = Url::parse(&url).ok()?;
        let host = parsed.host_str()?;
        let local = host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        if parsed.scheme() != "http" || !local {
            return None;
        }
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(125))
            .no_proxy()
            .build()
            .ok()?;
        Some(Self { client, url, token, epoch: 0 })
    }

    pub async fn call(&self, tool: &str, args: &Value) -> Result<Value, String> {
        let resp = self
            .client
            .post(&self.url)
            .bearer_auth(&self.token)
            .json(&json!({ "tool": tool, "args": args, "epoch": self.epoch }))
            .send()
            .await
            .map_err(|e| format!("bridge_error: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("bridge_http_{}", resp.status().as_u16()));
        }
        resp.json::<Value>()
            .await
            .map_err(|e| format!("bridge_invalid_json: {e}"))
    }
}

pub fn enabled() -> bool {
    env::var("AKA_AGENT_TOOLS")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        || env::var("AKA_TOOL_BRIDGE_URL")
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
}

pub fn mount_tool_groups(
    args: &Value,
    authorized: ToolPermissions,
    mounted: &mut ToolPermissions,
) -> Value {
    let requested: Vec<&str> = args["groups"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut newly_mounted = Vec::new();
    let mut denied: Vec<String> = Vec::new();
    for g in requested {
        let lower = g.trim().to_ascii_lowercase();
        match lower.as_str() {
            "browser" => {
                if authorized.browser {
                    mounted.browser = true;
                    newly_mounted.push("browser");
                } else {
                    denied.push("browser".into());
                }
            }
            "screen" => {
                if authorized.screen_view {
                    mounted.screen_view = true;
                    newly_mounted.push("screen");
                } else {
                    denied.push("screen".into());
                }
            }
            "cua" => {
                if authorized.cua {
                    mounted.cua = true;
                    newly_mounted.push("cua");
                } else {
                    denied.push("cua".into());
                }
            }
            "terminal" => {
                if authorized.terminal {
                    mounted.terminal = true;
                    newly_mounted.push("terminal");
                } else {
                    denied.push("terminal".into());
                }
            }
            _ => denied.push(lower),
        }
    }
    json!({
        "ok": !newly_mounted.is_empty(),
        "mounted": newly_mounted,
        "denied": denied,
        "hint": if newly_mounted.is_empty() {
            "No requested tool group is authorized in Settings -> Tool Library."
        } else {
            "Requested tool group(s) are now active in this turn; call them directly."
        }
    })
}

pub fn background_tool(name: &str) -> bool {
    matches!(name, "daily_reflection" | "get_time" | "routine_lookup" | "history_search" | "memory_search"
        | "memory_remember" | "memory_plan_list" | "memory_plan_update"
        | "sleep_schedule" | "alarm_set" | "alarm_list" | "alarm_cancel" | "workspace_catalog"
        | "self_affect_update" | "self_model_update" | "lesson_record" | "lesson_revise"
        | "project_update" | "curiosity_seed")
}

/// Background reflection permits local inner-life tools and, only when browser permission
/// is enabled, read-only `web_fetch`. Never permits CUA, terminal, or interactive browser actions.
pub fn background_tool_allowed(name: &str, perms: ToolPermissions) -> bool {
    background_tool(name) || (perms.browser && name == "web_fetch")
}

/// Validate the declared output contract before committing a final answer.
pub fn checked_reply(args: &Value) -> Result<String, &'static str> {
    let text = args["text"].as_str().ok_or("missing_text")?;
    if text.trim().is_empty() || text.contains('\0') {
        return Err("empty_reply");
    }
    if let Some(max) = args.get("maxChars") {
        if text.chars().count() as u64 > max.as_u64().ok_or("invalid_limit")? {
            return Err("character_limit_exceeded");
        }
    }
    match args["format"].as_str() {
        Some("json") => { serde_json::from_str::<Value>(text).map_err(|_| "invalid_json")?; }
        Some("line") if text.contains(['\n','\r']) => return Err("expected_one_line"),
        Some("sentence") => {
            let mut ended = false;
            for ch in text.chars() {
                if "。！？!?".contains(ch) {
                    ended = true;
                } else if ended && !ch.is_whitespace() && !"”’」』）".contains(ch) {
                    return Err("expected_one_sentence");
                }
            }
        }
        Some("line" | "text") => (),
        _ => return Err("invalid_format"),
    }
    Ok(text.to_owned())
}

/// Keep background reflection and permission-bearing tools on their own paths.
pub fn defer_specialists(tools: &mut Vec<Value>) {
    let mut deferred = Vec::new();
    tools.retain(|schema| {
        let name = schema["function"]["name"].as_str().unwrap_or_default();
        if matches!(name, "self_model_update" | "lesson_record"
            | "lesson_revise" | "project_update" | "curiosity_seed"
            | "relationship_candidate" | "game_glossary" | "memory_plan"
            | "memory_plan_list" | "memory_plan_update" | "workspace_catalog") {
            deferred.push(name.to_owned());
            false
        } else {
            true
        }
    });
    if !deferred.is_empty() {
        tools.push(json!({"type":"function","function":{
            "name":"load_specialists",
            "description":format!("Load additional tools for these operations when needed: {}. This performs no work itself.", deferred.join(", ")),
            "parameters":{"type":"object","properties":{},"additionalProperties":false}
        }}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_to_text_strips_scripts_styles_and_normalizes_whitespace() {
        let html = "<html><head><style>body{color:red}</style><script>alert(1)</script></head><body><h1>Hello &amp; Welcome</h1><p>Line 1<br>Line 2</p></body></html>";
        let text = html_to_text(html);
        assert_eq!(text, "Hello & Welcome\nLine 1\nLine 2");
    }

    #[test]
    fn validate_public_url_blocks_schemes_and_private_hosts() {
        assert!(validate_public_url("https://example.com/path", false).is_ok());
        assert!(validate_public_url("file:///C:/Windows/win.ini", true).is_err());
        assert!(validate_public_url("javascript:alert(1)", true).is_err());
        assert!(validate_public_url("http://127.0.0.1:8080", false).is_err());
        assert!(validate_public_url("http://127.0.0.1:8080", true).is_ok());
    }

    #[test]
    fn tool_definitions_gate_external_tools_by_permissions() {
        let none = ToolPermissions::default();
        let base = tool_definitions(true, false, none, none);
        fn names(list: &[Value]) -> Vec<&str> {
            list.iter()
                .filter_map(|t| t["function"]["name"].as_str())
                .collect()
        }
        let base_names = names(&base);
        assert!(base_names.contains(&"alarm_set"));
        assert!(base_names.contains(&"pet_ask"));
        assert!(base_names.contains(&"boundary_set"));
        assert!(base_names.contains(&"self_model_update"));
        assert!(base_names.contains(&"lesson_revise"));
        assert!(base_names.contains(&"project_update"));
        assert!(!base_names.contains(&"tools_mount"));
        assert!(!base_names.contains(&"browser_open"));
        assert!(!base_names.contains(&"web_fetch"));
        assert!(!base_names.contains(&"pet_look_screen"));
        assert!(!base_names.contains(&"cua_click"));

        // Background reflection with all external tools off still has full inner-life tools, no pet_ask, no CUA
        let bg_toolfree = tool_definitions(true, true, none, none);
        let bg_names = names(&bg_toolfree);
        assert!(bg_names.contains(&"self_model_update"));
        assert!(bg_names.contains(&"project_update"));
        assert!(bg_names.contains(&"lesson_revise"));
        assert!(base_names.contains(&"game_glossary"));
        assert!(!bg_names.contains(&"game_glossary"));
        assert!(!bg_names.contains(&"pet_ask"));
        assert!(!bg_names.contains(&"cua_click"));

        // Authorized external tools stay unmounted during casual chat; only `tools_mount` is exposed
        let auth_all = ToolPermissions {
            browser: true,
            screen_view: true,
            cua: true,
            terminal: true,
        };
        let casual = tool_definitions(true, false, auth_all, none);
        let c_names = names(&casual);
        assert!(c_names.contains(&"tools_mount"));
        assert!(!c_names.contains(&"browser_open"));
        assert!(!c_names.contains(&"pet_look_screen"));
        assert!(!c_names.contains(&"cua_click"));
        assert!(!c_names.contains(&"cua_terminal"));

        // Mounting only `browser` exposes browser tools while keeping screen/cua/terminal unmounted
        let mut mounted = ToolPermissions::default();
        let res = mount_tool_groups(&json!({ "groups": ["browser"] }), auth_all, &mut mounted);
        assert_eq!(res["ok"], true);
        let b_tools = tool_definitions(true, false, auth_all, mounted);
        let b_names = names(&b_tools);
        assert!(b_names.contains(&"browser_open"));
        assert!(b_names.contains(&"web_fetch"));
        assert!(b_names.contains(&"tools_mount"));
        assert!(!b_names.contains(&"pet_look_screen"));
        assert!(!b_names.contains(&"cua_click"));
        assert!(!b_names.contains(&"cua_terminal"));

        // Attempting to mount unauthorized CUA or terminal is denied
        let auth_browser_only = ToolPermissions {
            browser: true,
            screen_view: false,
            cua: false,
            terminal: false,
        };
        let mut m2 = ToolPermissions::default();
        let denied = mount_tool_groups(
            &json!({ "groups": ["cua", "terminal"] }),
            auth_browser_only,
            &mut m2,
        );
        assert_eq!(denied["ok"], false);
        assert!(!m2.cua);
        assert!(!m2.terminal);

        // Background reflection never exposes cua or terminal even if mounted,
        // and only exposes read-only web_fetch when browser permission is enabled.
        let bg_with_all = tool_definitions(true, true, auth_all, auth_all);
        let bg_all_names = names(&bg_with_all);
        assert!(bg_all_names.contains(&"web_fetch"));
        assert!(!bg_all_names.contains(&"browser_open"));
        assert!(!bg_all_names.contains(&"tools_mount"));
        assert!(!bg_all_names.contains(&"cua_click"));
        assert!(!bg_all_names.contains(&"cua_terminal"));
        assert!(background_tool_allowed("web_fetch", auth_all));
        assert!(!background_tool_allowed("web_fetch", none));
        assert!(!background_tool_allowed("cua_click", auth_all));
        assert!(!background_tool_allowed("cua_terminal", auth_all));
        assert!(!background_tool_allowed("browser_open", auth_all));

        // Mounting all authorized groups exposes screen/cua/terminal and removes `tools_mount`
        let full = tool_definitions(true, false, auth_all, auth_all);
        let f_names = names(&full);
        assert!(f_names.contains(&"pet_look_screen"));
        assert!(f_names.contains(&"cua_click"));
        assert_eq!(f_names.contains(&"cua_controls"), cfg!(windows));
        assert!(!bg_all_names.contains(&"cua_controls"));
        assert!(f_names.contains(&"cua_terminal"));
        assert!(!f_names.contains(&"tools_mount"));
    }

    #[tokio::test]
    async fn run_terminal_command_executes_and_bounds_output() {
        let res = run_terminal_command("echo aka_terminal_ok", None, 10).await;
        assert_eq!(res["ok"], true, "terminal result: {res}");
        assert_eq!(res["timed_out"], false);
        assert!(res["stdout"]
            .as_str()
            .unwrap_or("")
            .contains("aka_terminal_ok"));
    }
}
