//! Agent tool definitions, safety checks, and execution dispatch for aka-core.
//!
//! Built-in tools (`get_time`, `web_fetch`, `memory_search`, `memory_remember`, `memory_plan`)
//! run directly inside aka-core. Browser tools (`browser_*`) are forwarded to aka-pet's
//! loopback WebView2 bridge when `AKA_TOOL_BRIDGE_URL` is configured.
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

pub const MAX_AGENT_STEPS: usize = 8;
const MAX_FETCH_BYTES: usize = 512 * 1024;
const MAX_TOOL_OUTPUT_CHARS: usize = 8000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ToolPermissions {
    pub browser: bool,
    pub screen_view: bool,
    pub cua: bool,
    pub terminal: bool,
    pub phone: bool,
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
            phone: flag("AKA_ALLOW_PHONE"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PhoneMcpConfig {
    pub url: String,
    pub token: String,
}

impl PhoneMcpConfig {
    pub fn from_env() -> Self {
        Self {
            url: env::var("AKA_PHONE_MCP_URL")
                .ok()
                .map(|s| s.trim().to_owned())
                .unwrap_or_default(),
            token: env::var("AKA_PHONE_MCP_TOKEN")
                .ok()
                .map(|s| s.trim().to_owned())
                .unwrap_or_default(),
        }
    }
}

#[derive(Clone)]
pub struct ToolBridge {
    client: Client,
    url: String,
    token: String,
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
        Some(Self { client, url, token })
    }

    pub async fn call(&self, tool: &str, args: &Value) -> Result<Value, String> {
        let resp = self
            .client
            .post(&self.url)
            .bearer_auth(&self.token)
            .json(&json!({ "tool": tool, "args": args }))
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
            "phone" => {
                if authorized.phone {
                    mounted.phone = true;
                    newly_mounted.push("phone");
                } else {
                    denied.push("phone".into());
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

pub fn tool_definitions(
    has_bridge: bool,
    is_background: bool,
    authorized: ToolPermissions,
    mounted: ToolPermissions,
) -> Vec<Value> {
    let perms = ToolPermissions {
        browser: authorized.browser && mounted.browser,
        screen_view: authorized.screen_view && mounted.screen_view,
        cua: !is_background && authorized.cua && mounted.cua,
        terminal: !is_background && authorized.terminal && mounted.terminal,
        phone: !is_background && authorized.phone && mounted.phone,
    };
    let mut tools = vec![
        json!({
            "type": "function",
            "function": {
                "name": "get_time",
                "description": "Get the current local date, time, weekday, and UTC offset.",
                "parameters": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_search",
                "description": "Search saved memories, partner details, notes, logs, and history archive.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Keywords to search for." },
                        "scope": {
                            "type": "string",
                            "enum": ["all", "partner", "log", "handoffs", "archive", "notes", "events", "desktop"],
                            "description": "Optional search scope (default: all)."
                        }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_remember",
                "description": "Save a concise durable fact, preference, or shared moment to long-term memory.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "One concise sentence to remember (max 600 chars)." }
                    },
                    "required": ["text"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_plan",
                "description": "Save an ongoing personal intention or reminder to follow up on later.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "Concise intention or reminder (max 160 chars)." }
                    },
                    "required": ["text"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_plan_list",
                "description": "List saved intentions/plans with their IDs and statuses (active, paused, done, dropped).",
                "parameters": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_plan_update",
                "description": "Update an existing active or paused intention/plan by ID (e.g. mark it done, paused, active, or dropped).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "Intention ID, e.g. 'i1'." },
                        "status": {
                            "type": "string",
                            "enum": ["active", "paused", "done", "dropped"],
                            "description": "New status for the plan."
                        },
                        "note": { "type": "string", "description": "Optional brief progress or completion note." }
                    },
                    "required": ["id", "status"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "alarm_set",
                "description": "Set a timed alarm reminder that will proactively pop up a bubble when due. Provide either after_seconds (relative delay) or at (local time like '22:30' or RFC3339).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "label": { "type": "string", "description": "Short reminder text to show when the alarm fires." },
                        "after_seconds": { "type": "integer", "description": "Seconds from now (e.g. 600 for 10 minutes)." },
                        "at": { "type": "string", "description": "Target local time like '22:30' or RFC3339 timestamp." }
                    },
                    "required": ["label"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "alarm_list",
                "description": "List all active pending alarm reminders.",
                "parameters": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "alarm_cancel",
                "description": "Cancel a pending alarm reminder by its ID (e.g. 'a1').",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "Alarm ID to cancel." }
                    },
                    "required": ["id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "boundary_set",
                "description": "Record or correct a user boundary with optional date range and time window (e.g. do not proactively disturb on weekday evenings during exam week). Use supersedes when correcting an earlier boundary.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "topic": { "type": "string" },
                        "rule": { "type": "string" },
                        "scope": { "type": "string", "enum": ["proactive", "all", "topic"] },
                        "valid_from": { "type": "string", "description": "Optional YYYY-MM-DD or RFC3339 start." },
                        "valid_until": { "type": "string", "description": "Optional YYYY-MM-DD or RFC3339 end." },
                        "time_from": { "type": "string", "description": "Optional HH:MM local window start." },
                        "time_until": { "type": "string", "description": "Optional HH:MM local window end." },
                        "source_quote": { "type": "string" },
                        "supersedes": { "type": "string", "description": "ID of earlier boundary being corrected." }
                    },
                    "required": ["topic", "rule"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "frontier_forget",
                "description": "Permanently forget and tombstone a boundary, lesson, project, interest, trait, diary entry, seed, or discovery by ID so it never resurrects.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" }
                    },
                    "required": ["id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "self_affect_update",
                "description": "Update your transient emotional state (valence -1..1, arousal 0..1, energy 0..1, mood_label, current_focus). Does not alter long-term attachment.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "valence": { "type": "number" },
                        "arousal": { "type": "number" },
                        "energy": { "type": "number" },
                        "mood_label": { "type": "string" },
                        "current_focus": { "type": "string" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "self_model_update",
                "description": "Evolve your continuous self-model: record an independent aesthetic taste, personal opinion, interest progression, self-narrative, relationship stance, or a first-person private diary entry.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "self_narrative": { "type": "string" },
                        "relationship_stance": { "type": "string" },
                        "aesthetic_topic": { "type": "string" },
                        "aesthetic_statement": { "type": "string" },
                        "opinion_topic": { "type": "string" },
                        "opinion_statement": { "type": "string" },
                        "origin_experience": { "type": "string" },
                        "interest_topic": { "type": "string" },
                        "interest_phase": { "type": "string", "enum": ["spark", "exploring", "deep", "resting", "dropped"] },
                        "interest_note": { "type": "string" },
                        "diary_text": { "type": "string" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "lesson_record",
                "description": "Record a new situational experiential lesson learned from interaction (starts as candidate unless explicitly confirmed by user).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "situation": { "type": "string" },
                        "insight": { "type": "string" },
                        "certainty": { "type": "string", "enum": ["candidate", "supported"] },
                        "evidence": { "type": "string" },
                        "supersedes": { "type": "string" }
                    },
                    "required": ["situation", "insight"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "lesson_revise",
                "description": "Semantically revise an experiential lesson when new support or counterexamples appear: narrow its scope on a single counterexample, or retract it on sustained counterexamples.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string" },
                        "certainty": { "type": "string", "enum": ["candidate", "supported", "narrowed", "retracted"] },
                        "narrowed_situation": { "type": "string" },
                        "revised_insight": { "type": "string" },
                        "counterexample": { "type": "string" },
                        "evidence": { "type": "string" }
                    },
                    "required": ["id", "certainty"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "project_update",
                "description": "Create, advance, pause, complete, or abandon a long-horizon personal project (works even when all external tools are turned off).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "Existing project ID to update; omit to create a new project." },
                        "title": { "type": "string" },
                        "motivation": { "type": "string" },
                        "status": { "type": "string", "enum": ["active", "paused", "done", "abandoned"] },
                        "progress_note": { "type": "string" },
                        "next_step": { "type": "string" }
                    },
                    "required": ["status"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "curiosity_seed",
                "description": "Plant a curiosity seed from conversation or record a discovery after exploring a topic.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["add_seed", "add_discovery"] },
                        "topic": { "type": "string" },
                        "origin": { "type": "string" },
                        "seed_id": { "type": "string" },
                        "title": { "type": "string" },
                        "summary": { "type": "string" },
                        "source_url": { "type": "string" }
                    },
                    "required": ["action"]
                }
            }
        }),
    ];

    if has_bridge && !is_background {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "pet_ask",
                "description": "Show a bubble with 1 to 4 clickable option buttons for the user to make a concrete choice, and wait for their selection. Only use when the user genuinely needs to pick between distinct options.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "question": { "type": "string", "description": "Short question shown above the option buttons." },
                        "options": {
                            "type": "array",
                            "items": { "type": "string" },
                            "minItems": 1,
                            "maxItems": 4,
                            "description": "1 to 4 concise button labels."
                        }
                    },
                    "required": ["question", "options"]
                }
            }
        }));
    }

    let mut unmounted: Vec<&str> = Vec::new();
    if authorized.browser && !perms.browser {
        unmounted.push("browser");
    }
    if has_bridge && authorized.screen_view && !perms.screen_view {
        unmounted.push("screen");
    }
    if !is_background && has_bridge && authorized.cua && !perms.cua {
        unmounted.push("cua");
    }
    if !is_background && authorized.terminal && !perms.terminal {
        unmounted.push("terminal");
    }
    if !is_background && authorized.phone && !perms.phone {
        unmounted.push("phone");
    }
    if !unmounted.is_empty() {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "tools_mount",
                "description": "Load authorized external tool groups on demand for this turn only when needed: 'browser' (web browsing/fetch), 'screen' (camera screenshot & window capture), 'cua' (desktop mouse/keyboard control), 'terminal' (controlled shell command execution), 'phone' (control the user's Android phone via Zafiro MCP). Keeps casual chat lightweight.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "groups": {
                            "type": "array",
                            "items": { "type": "string", "enum": unmounted },
                            "minItems": 1
                        }
                    },
                    "required": ["groups"]
                }
            }
        }));
    }

    if perms.browser {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "web_fetch",
                "description": "Fetch a public HTTP/HTTPS web page directly and extract its readable text without opening a window. Good for quickly reading articles, docs, or search pages.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Full http:// or https:// URL to fetch." }
                    },
                    "required": ["url"]
                }
            }
        }));
    }

    if has_bridge && perms.browser {
        tools.extend([
            json!({
                "type": "function",
                "function": {
                    "name": "browser_open",
                    "description": "Open or navigate Aka's built-in visible browser window to a URL (e.g. a website or search engine like https://www.bing.com/search?q=...) and return the page title, URL, readable text, and numbered interactive elements [e1], [e2], ...",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "url": { "type": "string", "description": "Full http:// or https:// URL to open." }
                        },
                        "required": ["url"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_snapshot",
                    "description": "Inspect the current page in Aka's built-in browser window: returns title, URL, scroll position, readable text, and interactive elements with refs like [e1], [e2].",
                    "parameters": {
                        "type": "object",
                        "properties": {},
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_click",
                    "description": "Click an interactive element in Aka's built-in browser window by its ref (e.g. 'e3') from the latest snapshot, or by visible text.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "ref": { "type": "string", "description": "Element ref from snapshot, e.g. 'e3'." },
                            "text": { "type": "string", "description": "Fallback visible text of the link or button to click." }
                        }
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_type",
                    "description": "Type text into an input, textarea, or search box in Aka's built-in browser window, optionally pressing Enter to submit.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "ref": { "type": "string", "description": "Element ref from snapshot, e.g. 'e2'." },
                            "text": { "type": "string", "description": "Text to enter." },
                            "submit": { "type": "boolean", "description": "Whether to press Enter / submit after typing (default false)." }
                        },
                        "required": ["ref", "text"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_press_key",
                    "description": "Press a keyboard key (such as Enter, Escape, Tab, ArrowDown, ArrowUp, PageDown, PageUp, Space, Backspace) in Aka's built-in browser window.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "key": { "type": "string", "description": "Key name, e.g. 'Enter', 'Escape', 'Tab', 'ArrowDown', 'PageDown'." }
                        },
                        "required": ["key"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_scroll",
                    "description": "Scroll the current page in Aka's built-in browser window and return an updated snapshot.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "direction": {
                                "type": "string",
                                "enum": ["down", "up", "top", "bottom"],
                                "description": "Scroll direction."
                            },
                            "amount": {
                                "type": "integer",
                                "description": "Optional scroll distance in pixels (default 520)."
                            }
                        },
                        "required": ["direction"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_back",
                    "description": "Go back to the previous page in Aka's built-in browser window.",
                    "parameters": {
                        "type": "object",
                        "properties": {},
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_tabs",
                    "description": "Manage multiple tabs in Aka's built-in browser: list open tabs, open a new tab with a URL, switch to a tab by ID, or close a tab.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "action": { "type": "string", "enum": ["list", "new", "switch", "close"] },
                            "id": { "type": "string", "description": "Tab ID (e.g. 't1') for switch/close." },
                            "url": { "type": "string", "description": "URL to open when action is 'new'." }
                        },
                        "required": ["action"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_show_window",
                    "description": "Show or hide (tuck away to background) Aka's built-in browser window without losing open tabs or logins. Browser starts hidden in the background by default; set visible=true when the user wants to see the page or sign in, and visible=false to tuck it away.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "visible": { "type": "boolean", "description": "true to show and focus the browser window; false to hide it into the background." }
                        },
                        "required": ["visible"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_close",
                    "description": "Close Aka's built-in browser window when finished surfing.",
                    "parameters": {
                        "type": "object",
                        "properties": {},
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "browser_screenshot",
                    "description": "Capture a screenshot of Aka's built-in browser window so you can visually inspect images, charts, layout, or content not shown in text snapshots.",
                    "parameters": {
                        "type": "object",
                        "properties": {},
                        "additionalProperties": false
                    }
                }
            }),
        ]);
    }

    if has_bridge && perms.screen_view {
        tools.extend([
            json!({
                "type": "function",
                "function": {
                    "name": "pet_look_screen",
                    "description": "Take a photo of the user's primary desktop screen to see what they are looking at or locate on-screen elements. Pass an optional focus query for precise recognition or click coordinates.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "focus": { "type": "string", "description": "Optional: what to inspect or which UI element's clickable screen (x, y) coordinates to locate." }
                        }
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "pet_capture_window",
                    "description": "Use the camera tool to capture a specific desktop window by title substring (or the current foreground window if title is omitted). Returns the window's exact screen rect and visual analysis with clickable screen (x, y) coordinates for CUA.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "description": "Optional title substring of the target window (call cua_windows first if unsure). Omit for current foreground window." },
                            "bring_front": { "type": "boolean", "description": "Bring the target window to the front before capturing (default true)." },
                            "focus": { "type": "string", "description": "Optional: what to read or which button/element's exact desktop (x, y) coordinates to locate for clicking." }
                        }
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_zoom",
                    "description": "Capture a zoomed-in screenshot of a specific screen rectangle (x, y, width, height in screen pixels) to read small text or locate exact button coordinates.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "x": { "type": "integer" },
                            "y": { "type": "integer" },
                            "width": { "type": "integer" },
                            "height": { "type": "integer" },
                            "focus": { "type": "string", "description": "Optional: what to read or locate inside this zoomed region." }
                        },
                        "required": ["x", "y", "width", "height"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_windows",
                    "description": "List currently visible top-level desktop windows with their titles, positions, sizes, and which one is in the foreground.",
                    "parameters": {
                        "type": "object",
                        "properties": {},
                        "additionalProperties": false
                    }
                }
            }),
        ]);
    }

    if has_bridge && perms.cua {
        tools.extend([
            json!({
                "type": "function",
                "function": {
                    "name": "cua_focus",
                    "description": "Bring a desktop window to the foreground by matching a substring of its title.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "description": "Title substring of the window to focus." }
                        },
                        "required": ["title"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_click",
                    "description": "Click the mouse at screen pixel coordinates (x, y). Only use when the user asked you to operate their computer.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "x": { "type": "integer" },
                            "y": { "type": "integer" },
                            "button": { "type": "string", "enum": ["left", "right", "middle"], "description": "Mouse button (default left)." },
                            "double": { "type": "boolean", "description": "Double click if true." }
                        },
                        "required": ["x", "y"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_move",
                    "description": "Move the mouse cursor to screen coordinates (x, y).",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "x": { "type": "integer" },
                            "y": { "type": "integer" }
                        },
                        "required": ["x", "y"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_drag",
                    "description": "Drag the mouse with left button held from (from_x, from_y) to (to_x, to_y).",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "from_x": { "type": "integer" },
                            "from_y": { "type": "integer" },
                            "to_x": { "type": "integer" },
                            "to_y": { "type": "integer" }
                        },
                        "required": ["from_x", "from_y", "to_x", "to_y"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_scroll",
                    "description": "Scroll the mouse wheel (positive delta scrolls up, negative scrolls down; e.g. -360). Optionally move to (x, y) first.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "x": { "type": "integer" },
                            "y": { "type": "integer" },
                            "delta": { "type": "integer" }
                        },
                        "required": ["delta"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_type",
                    "description": "Type Unicode text (supports Chinese, English, symbols) into the currently focused desktop application.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "text": { "type": "string" }
                        },
                        "required": ["text"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_key",
                    "description": "Press a key or shortcut combo in the focused desktop app (e.g. 'Enter', 'Escape', 'Ctrl+C', 'Ctrl+V', 'Alt+Tab', 'F5').",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "key": { "type": "string" }
                        },
                        "required": ["key"]
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "cua_wait",
                    "description": "Pause for 100 to 5000 milliseconds while waiting for a desktop app or animation to settle.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "ms": { "type": "integer" }
                        },
                        "required": ["ms"]
                    }
                }
            }),
        ]);
    }

    if !is_background && perms.terminal {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "cua_terminal",
                "description": "Run a non-interactive shell command on the user's machine with a strict timeout (1-30s) and bounded output when terminal permission is enabled.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": {
                            "type": "string",
                            "description": "Non-interactive shell command to execute."
                        },
                        "cwd": {
                            "type": "string",
                            "description": "Optional working directory path."
                        },
                        "timeout_secs": {
                            "type": "integer",
                            "description": "Timeout in seconds (1 to 30, default 15)."
                        }
                    },
                    "required": ["command"]
                }
            }
        }));
    }

    if !is_background && perms.phone {
        tools.extend([
            json!({
                "type": "function",
                "function": {
                    "name": "phone_list_tools",
                    "description": "List all tools currently exposed by the user's Android phone (Zafiro MCP server), including their names, descriptions, and argument schemas. Call this first when controlling the phone.",
                    "parameters": {
                        "type": "object",
                        "properties": {},
                        "additionalProperties": false
                    }
                }
            }),
            json!({
                "type": "function",
                "function": {
                    "name": "phone_call",
                    "description": "Invoke a tool exposed by the user's Android phone (Zafiro MCP server). Pass the exact tool name from phone_list_tools and its JSON arguments object. If the phone tool returns a screenshot, optional 'focus' guides vision analysis.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string", "description": "Exact MCP tool name from phone_list_tools." },
                            "arguments": { "type": "object", "description": "JSON arguments object for the phone tool." },
                            "focus": { "type": "string", "description": "Optional visual focus if the tool returns a phone screenshot." }
                        },
                        "required": ["name"]
                    }
                }
            }),
        ]);
    }

    tools
}

pub fn validate_phone_mcp_url(raw: &str) -> Result<Url, &'static str> {
    let url = Url::parse(raw.trim()).map_err(|_| "invalid_phone_mcp_url")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("unsupported_url_scheme");
    }
    let host = url.host_str().ok_or("invalid_phone_mcp_url")?;
    if url.scheme() == "http" {
        let lower = host.to_ascii_lowercase();
        let allowed_local = lower == "localhost"
            || lower.ends_with(".local")
            || lower
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| match ip {
                    IpAddr::V4(v4) => {
                        v4.is_loopback() || v4.is_private() || v4.is_link_local()
                    }
                    IpAddr::V6(v6) => v6.is_loopback(),
                });
        if !allowed_local {
            return Err("phone_mcp_must_be_https_or_lan");
        }
    }
    Ok(url)
}

pub fn parse_mcp_rpc_body(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("mcp_empty_response".into());
    }
    if trimmed.starts_with('{') {
        return serde_json::from_str::<Value>(trimmed)
            .map_err(|e| format!("mcp_invalid_json: {e}"));
    }
    // Parse Streamable HTTP SSE (`event: message\ndata: {...}\n\n`).
    let mut last_json: Option<Value> = None;
    let mut buf = String::new();
    for line in trimmed.lines() {
        let l = line.trim_end_matches('\r');
        if let Some(rest) = l.strip_prefix("data:") {
            if !buf.is_empty() {
                buf.push('\n');
            }
            buf.push_str(rest.trim_start());
        } else if l.is_empty() && !buf.is_empty() {
            if let Ok(v) = serde_json::from_str::<Value>(&buf) {
                last_json = Some(v);
            }
            buf.clear();
        }
    }
    if !buf.is_empty() {
        if let Ok(v) = serde_json::from_str::<Value>(&buf) {
            last_json = Some(v);
        }
    }
    last_json.ok_or_else(|| "mcp_invalid_sse_response".to_owned())
}

async fn call_phone_mcp(
    cfg: &PhoneMcpConfig,
    method: &str,
    params: Option<Value>,
) -> Result<Value, String> {
    let url = validate_phone_mcp_url(&cfg.url).map_err(str::to_owned)?;
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(45))
        .no_proxy()
        .build()
        .map_err(|_| "phone_http_client_failed".to_owned())?;
    let mut payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method
    });
    if let Some(p) = params {
        payload["params"] = p;
    }
    let mut req = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(&payload);
    if !cfg.token.trim().is_empty() {
        req = req.bearer_auth(cfg.token.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("phone_mcp_unreachable: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("phone_mcp_read_failed: {e}"))?;
    if !(200..=299).contains(&status) {
        let short: String = text.trim().chars().take(180).collect();
        return Err(format!("phone_mcp_http_{status}: {short}"));
    }
    let envelope = parse_mcp_rpc_body(&text)?;
    if let Some(err) = envelope.get("error").filter(|v| !v.is_null()) {
        let msg = err["message"].as_str().unwrap_or("mcp_rpc_error");
        return Err(format!("phone_mcp_error: {msg}"));
    }
    envelope
        .get("result")
        .cloned()
        .ok_or_else(|| "phone_mcp_missing_result".to_owned())
}

pub fn format_mcp_call_result(res: &Value) -> Value {
    let is_error = res["isError"].as_bool().unwrap_or(false);
    let mut texts = Vec::new();
    let mut image_data_url: Option<String> = None;
    if let Some(blocks) = res["content"].as_array() {
        for b in blocks {
            match b["type"].as_str() {
                Some("text") => {
                    if let Some(t) = b["text"].as_str().filter(|s| !s.trim().is_empty()) {
                        texts.push(t.to_owned());
                    }
                }
                Some("image") => {
                    if image_data_url.is_none() {
                        if let (Some(mime), Some(data)) =
                            (b["mimeType"].as_str(), b["data"].as_str())
                        {
                            if mime.starts_with("image/") && !data.is_empty() {
                                image_data_url = Some(format!("data:{mime};base64,{data}"));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = json!({
        "ok": !is_error,
        "output": texts.join("\n"),
    });
    if let Some(img) = image_data_url {
        out["image_data_url"] = json!(img);
    }
    out
}

pub fn validate_public_url(raw: &str, allow_loopback: bool) -> Result<Url, &'static str> {
    let url = Url::parse(raw.trim()).map_err(|_| "invalid_url")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("unsupported_url_scheme");
    }
    let host = url.host_str().ok_or("invalid_url")?;
    if !allow_loopback {
        let lower = host.to_ascii_lowercase();
        if lower == "localhost" || lower.ends_with(".local") {
            return Err("private_host_blocked");
        }
        if let Ok(ip) = lower.trim_matches(['[', ']']).parse::<IpAddr>() {
            let blocked = match ip {
                IpAddr::V4(v4) => {
                    v4.is_loopback()
                        || v4.is_private()
                        || v4.is_link_local()
                        || v4.is_unspecified()
                }
                IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
            };
            if blocked {
                return Err("private_host_blocked");
            }
        }
    }
    Ok(url)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push_str("\n...[truncated]");
    }
    out
}

pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(16384));
    let mut chars = html.chars().peekable();
    let mut skip_tag: Option<&'static str> = None;

    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                if tag.len() < 40 {
                    tag.push(tc);
                }
            }
            let lower = tag.trim().to_ascii_lowercase();
            let name = lower
                .trim_start_matches('/')
                .split(|ch: char| ch.is_whitespace() || ch == '/')
                .next()
                .unwrap_or("");
            let closing = lower.starts_with('/');
            if let Some(active) = skip_tag {
                if closing && name == active {
                    skip_tag = None;
                }
                continue;
            }
            if !closing {
                match name {
                    "script" => {
                        skip_tag = Some("script");
                        continue;
                    }
                    "style" => {
                        skip_tag = Some("style");
                        continue;
                    }
                    "noscript" => {
                        skip_tag = Some("noscript");
                        continue;
                    }
                    "svg" => {
                        skip_tag = Some("svg");
                        continue;
                    }
                    "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5"
                    | "h6" | "section" | "article" => out.push('\n'),
                    _ => {}
                }
            }
            continue;
        }
        if skip_tag.is_some() {
            continue;
        }
        out.push(c);
    }

    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");

    let mut clean = String::new();
    let mut prev_blank = false;
    for line in decoded.lines() {
        let trimmed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if trimmed.is_empty() {
            if !prev_blank && !clean.is_empty() {
                clean.push('\n');
                prev_blank = true;
            }
        } else {
            if !clean.is_empty() && !prev_blank {
                clean.push('\n');
            }
            clean.push_str(&trimmed);
            prev_blank = false;
        }
    }
    clean
}

async fn run_terminal_command(command: &str, cwd: Option<&str>, timeout_secs: u64) -> Value {
    use std::io::Read;
    use std::process::{Command as ProcessCommand, Stdio};
    use std::time::Instant;

    const MAX_CAPTURE_BYTES: usize = 32 * 1024;
    const MAX_STREAM_CHARS: usize = 4000;

    let cmd_str = command.to_owned();
    let cwd_opt = cwd.map(str::to_owned);
    let (tx, rx) = tokio::sync::oneshot::channel::<Value>();

    std::thread::spawn(move || {
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let mut c = ProcessCommand::new("powershell");
            let wrapped = format!(
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8; {cmd_str}"
            );
            c.args(["-NoProfile", "-NonInteractive", "-Command", &wrapped]);
            c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = ProcessCommand::new("sh");
            c.args(["-c", &cmd_str]);
            c
        };

        if let Some(ref dir) = cwd_opt {
            cmd.current_dir(dir);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(json!({
                    "ok": false,
                    "error": format!("spawn_failed: {e}")
                }));
                return;
            }
        };

        fn drain_capped<R: Read + Send + 'static>(
            pipe: Option<R>,
        ) -> std::thread::JoinHandle<Vec<u8>> {
            std::thread::spawn(move || {
                let mut out = Vec::new();
                if let Some(mut r) = pipe {
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = r.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        if out.len() < MAX_CAPTURE_BYTES {
                            let take = n.min(MAX_CAPTURE_BYTES - out.len());
                            out.extend_from_slice(&buf[..take]);
                        }
                    }
                }
                out
            })
        }

        let out_handle = drain_capped(child.stdout.take());
        let err_handle = drain_capped(child.stderr.take());

        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        let mut timed_out = false;
        let exit_code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        timed_out = true;
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(_) => break None,
            }
        };

        let out_bytes = out_handle.join().unwrap_or_default();
        let err_bytes = err_handle.join().unwrap_or_default();
        let stdout = truncate_chars(&String::from_utf8_lossy(&out_bytes), MAX_STREAM_CHARS);
        let stderr = truncate_chars(&String::from_utf8_lossy(&err_bytes), MAX_STREAM_CHARS);

        let _ = tx.send(json!({
            "ok": !timed_out && exit_code == Some(0),
            "timed_out": timed_out,
            "exit_code": exit_code,
            "stdout": stdout.trim_end(),
            "stderr": stderr.trim_end(),
        }));
    });

    match rx.await {
        Ok(v) => v,
        Err(_) => json!({ "ok": false, "error": "terminal_worker_cancelled" }),
    }
}

async fn run_web_fetch(raw_url: &str) -> Value {
    let url = match validate_public_url(raw_url, false) {
        Ok(u) => u,
        Err(code) => return json!({ "ok": false, "error": code }),
    };
    let client = match Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36")
        .build()
    {
        Ok(c) => c,
        Err(_) => return json!({ "ok": false, "error": "http_client_failed" }),
    };
    let mut resp = match client.get(url.clone()).send().await {
        Ok(r) => r,
        Err(e) => return json!({ "ok": false, "error": format!("fetch_failed: {e}") }),
    };
    let status = resp.status().as_u16();
    let final_url = resp.url().to_string();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        if bytes.len() + chunk.len() > MAX_FETCH_BYTES {
            let take = MAX_FETCH_BYTES.saturating_sub(bytes.len());
            bytes.extend_from_slice(&chunk[..take]);
            break;
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = String::from_utf8_lossy(&bytes);
    let text = if content_type.contains("html") || body.trim_start().starts_with('<') {
        html_to_text(&body)
    } else {
        body.into_owned()
    };
    json!({
        "ok": (200..300).contains(&status),
        "status": status,
        "url": final_url,
        "untrusted_web_content": true,
        "text": truncate_chars(&text, MAX_TOOL_OUTPUT_CHARS)
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_tool(
    name: &str,
    args: &Value,
    bridge: Option<&ToolBridge>,
    perms: ToolPermissions,
    phone_mcp: Option<&PhoneMcpConfig>,
    mind: &mut Mind,
    store: &mut Store,
    alarms: &mut AlarmStore,
    context: &mut Context,
) -> (String, Option<String>) {
    if let Some(b) = bridge {
        let notify = match name {
            "memory_remember"
            | "memory_plan"
            | "lesson_record"
            | "lesson_revise"
            | "boundary_set"
            | "self_model_update"
            | "project_update"
            | "curiosity_seed" => Some(("记笔记中…", "jot-note")),
            "memory_search" => Some(("翻找记忆中…", "ponder")),
            _ => None,
        };
        if let Some((status, act)) = notify {
            let _ = b
                .call("pet_notify", &json!({ "status": status, "act": act }))
                .await;
        }
    }
    let result = match name {
        "get_time" => match store.local_time(chrono::Utc::now()) {
            Ok(lt) => json!({
                "ok": true,
                "localTime": lt.to_rfc3339(),
                "weekday": lt.format("%A").to_string()
            }),
            Err(e) => json!({ "ok": false, "error": e }),
        },
        "web_fetch" => {
            if !perms.browser {
                json!({ "ok": false, "error": "browser_tool_disabled" })
            } else {
                let url = args["url"].as_str().unwrap_or("");
                run_web_fetch(url).await
            }
        }
        "memory_search" => {
            let query = args["query"].as_str().unwrap_or("").trim();
            if query.is_empty() {
                json!({ "ok": false, "error": "missing_query" })
            } else {
                let scope = args["scope"].as_str().unwrap_or("all");
                let req = json!({ "op": "search", "query": query, "scope": scope });
                match serde_json::from_value(req)
                    .map_err(|_| "invalid_memory_request")
                    .and_then(|r| mind.follow_up(store, context, r))
                {
                    Ok(()) => {
                        let latest = context
                            .data
                            .as_ref()
                            .and_then(|d| d["lookups"].as_array())
                            .and_then(|a| a.last())
                            .cloned()
                            .unwrap_or_else(|| json!([]));
                        json!({ "ok": true, "results": latest })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "memory_remember" => {
            let text = args["text"].as_str().unwrap_or("").trim().to_owned();
            if text.is_empty() {
                json!({ "ok": false, "error": "empty_text" })
            } else {
                match mind.apply(
                    store,
                    Action::Remember {
                        text,
                        supersedes: None,
                    },
                    None,
                ) {
                    Ok(saved) => {
                        if let Ok(rev) = store.revision() {
                            context.revision = rev;
                        }
                        json!({ "ok": true, "saved": saved })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "memory_plan" => {
            let text = args["text"].as_str().unwrap_or("").trim().to_owned();
            if text.is_empty() {
                json!({ "ok": false, "error": "empty_text" })
            } else {
                match mind.apply(
                    store,
                    Action::Plan {
                        text,
                        kind: Default::default(),
                    },
                    None,
                ) {
                    Ok(saved) => {
                        if let Ok(rev) = store.revision() {
                            context.revision = rev;
                        }
                        json!({ "ok": true, "saved": saved })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "memory_plan_list" => match mind.apply(store, Action::Plans {}, None) {
            Ok(plans) => json!({ "ok": true, "plans": plans }),
            Err(e) => json!({ "ok": false, "error": e }),
        },
        "memory_plan_update" => {
            let id = args["id"].as_str().unwrap_or("").trim().to_owned();
            let status = match args["status"].as_str().unwrap_or("") {
                "active" => Some(PlanStatus::Active),
                "paused" => Some(PlanStatus::Paused),
                "done" => Some(PlanStatus::Done),
                "dropped" => Some(PlanStatus::Dropped),
                _ => None,
            };
            let note = args["note"]
                .as_str()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            match (id.is_empty(), status) {
                (false, Some(st)) => match mind.apply(
                    store,
                    Action::Update {
                        id,
                        status: st,
                        note,
                    },
                    None,
                ) {
                    Ok(updated) => {
                        if let Ok(rev) = store.revision() {
                            context.revision = rev;
                        }
                        json!({ "ok": true, "updated": updated })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                _ => json!({ "ok": false, "error": "invalid_plan_update" }),
            }
        }
        "alarm_set" => {
            let label = args["label"].as_str().unwrap_or("");
            let after_seconds = args["after_seconds"].as_i64();
            let at = args["at"].as_str();
            match store.local_time(chrono::Utc::now()) {
                Ok(now_local) => match alarms.set(label, after_seconds, at, now_local) {
                    Ok(alarm) => json!({ "ok": true, "alarm": alarm }),
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "alarm_list" => json!({ "ok": true, "alarms": alarms.list() }),
        "alarm_cancel" => {
            let id = args["id"].as_str().unwrap_or("").trim();
            if id.is_empty() {
                json!({ "ok": false, "error": "missing_alarm_id" })
            } else {
                match alarms.cancel(id) {
                    Ok(removed) => json!({ "ok": true, "cancelled": removed }),
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
        }
        "boundary_set" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    let tw = match (args["time_from"].as_str(), args["time_until"].as_str()) {
                        (Some(f), Some(u)) if !f.trim().is_empty() && !u.trim().is_empty() => {
                            Some(TimeWindow {
                                from: f.trim().to_owned(),
                                until: u.trim().to_owned(),
                            })
                        }
                        _ => None,
                    };
                    match st.upsert_boundary(
                        args["topic"].as_str().unwrap_or(""),
                        args["rule"].as_str().unwrap_or(""),
                        args["scope"].as_str().unwrap_or("proactive"),
                        args["valid_from"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                        args["valid_until"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                        tw,
                        args["source_quote"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                        args["supersedes"].as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()),
                        now,
                    ) {
                        Ok(b) => match st.commit(store, rev) {
                            Ok(new_rev) => {
                                context.revision = new_rev;
                                json!({ "ok": true, "boundary": b, "revision": new_rev })
                            }
                            Err(e) => json!({ "ok": false, "error": e }),
                        },
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "frontier_forget" => {
            let id = args["id"].as_str().unwrap_or("").trim();
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    let removed = st.forget_item(id);
                    match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "forgotten": removed, "id": id, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "self_affect_update" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    st.update_affect(
                        args["valence"].as_f64().map(|v| v as f32),
                        args["arousal"].as_f64().map(|v| v as f32),
                        args["energy"].as_f64().map(|v| v as f32),
                        args["mood_label"].as_str().map(str::to_owned),
                        args["current_focus"].as_str().map(str::to_owned),
                        now,
                    );
                    match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "affect": st.affect, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "self_model_update" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    let mut updated = Vec::new();
                    if let Some(n) = args["self_narrative"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        st.self_model.self_narrative = n.to_owned();
                        updated.push("self_narrative");
                    }
                    if let Some(r) = args["relationship_stance"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        st.self_model.relationship_stance = r.to_owned();
                        updated.push("relationship_stance");
                    }
                    let origin = args["origin_experience"].as_str().unwrap_or("");
                    if let (Some(t), Some(s)) = (args["aesthetic_topic"].as_str(), args["aesthetic_statement"].as_str()) {
                        if st.upsert_self_trait("aesthetic", t, s, origin, now).is_ok() {
                            updated.push("aesthetic");
                        }
                    }
                    if let (Some(t), Some(s)) = (args["opinion_topic"].as_str(), args["opinion_statement"].as_str()) {
                        if st.upsert_self_trait("opinion", t, s, origin, now).is_ok() {
                            updated.push("opinion");
                        }
                    }
                    if let Some(it) = args["interest_topic"].as_str().filter(|s| !s.trim().is_empty()) {
                        let phase = args["interest_phase"].as_str().unwrap_or("spark");
                        let note = args["interest_note"].as_str().unwrap_or("");
                        if st.upsert_interest(it, phase, note, (!origin.trim().is_empty()).then(|| origin.to_owned()), now).is_ok() {
                            updated.push("interest");
                        }
                    }
                    if let Some(dt) = args["diary_text"].as_str().filter(|s| !s.trim().is_empty()) {
                        if st.add_diary(dt, None, now).is_ok() {
                            updated.push("diary");
                        }
                    }
                    match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "updated": updated, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "lesson_record" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            let cert = match args["certainty"].as_str().unwrap_or("candidate") {
                "supported" => Certainty::Supported,
                _ => Certainty::Candidate,
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => match st.record_lesson(
                    args["situation"].as_str().unwrap_or(""),
                    args["insight"].as_str().unwrap_or(""),
                    cert,
                    args["evidence"].as_str().map(str::to_owned),
                    args["supersedes"].as_str().map(str::to_owned),
                    now,
                ) {
                    Ok(lesson) => match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "lesson": lesson, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "lesson_revise" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            let cert = match args["certainty"].as_str().unwrap_or("narrowed") {
                "candidate" => Certainty::Candidate,
                "supported" => Certainty::Supported,
                "retracted" => Certainty::Retracted,
                _ => Certainty::Narrowed,
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => match st.revise_lesson(
                    args["id"].as_str().unwrap_or(""),
                    cert,
                    args["narrowed_situation"].as_str().map(str::to_owned),
                    args["revised_insight"].as_str().map(str::to_owned),
                    args["counterexample"].as_str().map(str::to_owned),
                    args["evidence"].as_str().map(str::to_owned),
                    now,
                ) {
                    Ok(lesson) => match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "lesson": lesson, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "project_update" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            match FrontierState::load(store) {
                Ok((rev, mut st)) => match st.upsert_project(
                    args["id"].as_str(),
                    args["title"].as_str().unwrap_or(""),
                    args["motivation"].as_str().unwrap_or(""),
                    args["status"].as_str().unwrap_or("active"),
                    args["progress_note"].as_str().map(str::to_owned),
                    args["next_step"].as_str().map(str::to_owned),
                    now,
                ) {
                    Ok(project) => match st.commit(store, rev) {
                        Ok(new_rev) => {
                            context.revision = new_rev;
                            json!({ "ok": true, "project": project, "revision": new_rev })
                        }
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "curiosity_seed" => {
            let now = match store.local_time(chrono::Utc::now()) {
                Ok(t) => t,
                Err(e) => return (json!({"ok": false, "error": e}).to_string(), None),
            };
            let act = args["action"].as_str().unwrap_or("add_seed");
            match FrontierState::load(store) {
                Ok((rev, mut st)) => {
                    let res = if act == "add_discovery" {
                        st.add_discovery(
                            args["seed_id"].as_str().map(str::to_owned),
                            args["title"].as_str().unwrap_or(""),
                            args["summary"].as_str().unwrap_or(""),
                            args["source_url"].as_str().map(str::to_owned),
                            now,
                        )
                        .map(|d| json!({ "ok": true, "discovery": d }))
                    } else {
                        st.add_seed(
                            args["topic"].as_str().unwrap_or(""),
                            args["origin"].as_str().unwrap_or(""),
                            now,
                        )
                        .map(|s| json!({ "ok": true, "seed": s }))
                    };
                    match res {
                        Ok(mut payload) => match st.commit(store, rev) {
                            Ok(new_rev) => {
                                context.revision = new_rev;
                                payload["revision"] = json!(new_rev);
                                payload
                            }
                            Err(e) => json!({ "ok": false, "error": e }),
                        },
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "pet_ask" => match bridge {
            Some(b) => match b.call(name, args).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e }),
            },
            None => json!({ "ok": false, "error": "pet_bridge_unavailable" }),
        },
        "pet_look_screen" | "pet_capture_window" | "cua_zoom" | "cua_windows" => {
            if !perms.screen_view {
                json!({ "ok": false, "error": "screen_view_disabled" })
            } else {
                match bridge {
                    Some(b) => match b.call(name, args).await {
                        Ok(v) => v,
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    None => json!({ "ok": false, "error": "pet_bridge_unavailable" }),
                }
            }
        }
        "phone_list_tools" => {
            if !perms.phone {
                json!({ "ok": false, "error": "phone_disabled" })
            } else if let Some(cfg) = phone_mcp.filter(|c| !c.url.is_empty()) {
                if let Some(b) = bridge {
                    let _ = b
                        .call(
                            "pet_notify",
                            &json!({ "status": "正在连接手机查看可用工具…", "act": "scroll-phone" }),
                        )
                        .await;
                }
                match call_phone_mcp(cfg, "tools/list", None).await {
                    Ok(res) => {
                        let tools: Vec<Value> = res["tools"]
                            .as_array()
                            .map(|arr| {
                                arr.iter()
                                    .map(|t| {
                                        json!({
                                            "name": t["name"],
                                            "description": t["description"],
                                            "inputSchema": t["inputSchema"]
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        json!({ "ok": true, "count": tools.len(), "tools": tools })
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            } else {
                json!({ "ok": false, "error": "phone_mcp_not_configured" })
            }
        }
        "phone_call" => {
            if !perms.phone {
                json!({ "ok": false, "error": "phone_disabled" })
            } else if let Some(cfg) = phone_mcp.filter(|c| !c.url.is_empty()) {
                let tool_name = args["name"].as_str().unwrap_or("").trim();
                if tool_name.is_empty() {
                    json!({ "ok": false, "error": "missing_phone_tool_name" })
                } else {
                    if let Some(b) = bridge {
                        let _ = b
                            .call(
                                "pet_notify",
                                &json!({
                                    "status": format!("正在操控手机（{tool_name}）…"),
                                    "act": "scroll-phone"
                                }),
                            )
                            .await;
                    }
                    let tool_args = if args["arguments"].is_object() {
                        args["arguments"].clone()
                    } else {
                        json!({})
                    };
                    match call_phone_mcp(
                        cfg,
                        "tools/call",
                        Some(json!({ "name": tool_name, "arguments": tool_args })),
                    )
                    .await
                    {
                        Ok(res) => format_mcp_call_result(&res),
                        Err(e) => json!({ "ok": false, "error": e }),
                    }
                }
            } else {
                json!({ "ok": false, "error": "phone_mcp_not_configured" })
            }
        }
        "cua_terminal" => {
            if !perms.terminal {
                json!({ "ok": false, "error": "terminal_disabled" })
            } else {
                let command = args["command"].as_str().unwrap_or("").trim().to_owned();
                if command.is_empty() {
                    json!({ "ok": false, "error": "missing_command" })
                } else {
                    let cwd = args["cwd"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    let timeout_secs = args["timeout_secs"]
                        .as_u64()
                        .unwrap_or(15)
                        .clamp(1, 30);
                    if let Some(b) = bridge {
                        let _ = b
                            .call(
                                "pet_notify",
                                &json!({
                                    "status": "正在执行终端命令…",
                                    "act": "type-comment"
                                }),
                            )
                            .await;
                    }
                    run_terminal_command(&command, cwd.as_deref(), timeout_secs).await
                }
            }
        }
        cua_tool if cua_tool.starts_with("cua_") => {
            if !perms.cua {
                json!({ "ok": false, "error": "cua_disabled" })
            } else {
                match bridge {
                    Some(b) => match b.call(cua_tool, args).await {
                        Ok(v) => v,
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    None => json!({ "ok": false, "error": "cua_bridge_unavailable" }),
                }
            }
        }
        browser_tool if browser_tool.starts_with("browser_") => {
            if !perms.browser {
                json!({ "ok": false, "error": "browser_tool_disabled" })
            } else {
                match bridge {
                    Some(b) => {
                        if browser_tool == "browser_open" {
                            let raw = args["url"].as_str().unwrap_or("");
                            if let Err(code) = validate_public_url(raw, true) {
                                json!({ "ok": false, "error": code })
                            } else {
                                match b.call(browser_tool, args).await {
                                    Ok(v) => v,
                                    Err(e) => json!({ "ok": false, "error": e }),
                                }
                            }
                        } else {
                            match b.call(browser_tool, args).await {
                                Ok(v) => v,
                                Err(e) => json!({ "ok": false, "error": e }),
                            }
                        }
                    }
                    None => json!({ "ok": false, "error": "browser_bridge_unavailable" }),
                }
            }
        }
        _ => json!({ "ok": false, "error": "unknown_tool" }),
    };

    let mut result = result;
    let image = result
        .as_object_mut()
        .and_then(|o| o.remove("image_data_url"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|s| s.starts_with("data:image/"));

    let serialized = result.to_string();
    (truncate_chars(&serialized, MAX_TOOL_OUTPUT_CHARS), image)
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
        assert!(!bg_names.contains(&"pet_ask"));
        assert!(!bg_names.contains(&"cua_click"));

        // Authorized external tools stay unmounted during casual chat; only `tools_mount` is exposed
        let auth_all = ToolPermissions {
            browser: true,
            screen_view: true,
            cua: true,
            terminal: true,
            phone: true,
        };
        let casual = tool_definitions(true, false, auth_all, none);
        let c_names = names(&casual);
        assert!(c_names.contains(&"tools_mount"));
        assert!(!c_names.contains(&"browser_open"));
        assert!(!c_names.contains(&"pet_look_screen"));
        assert!(!c_names.contains(&"cua_click"));
        assert!(!c_names.contains(&"cua_terminal"));
        assert!(!c_names.contains(&"phone_list_tools"));

        // Mounting only `browser` exposes browser tools while keeping screen/cua/terminal/phone unmounted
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
        assert!(!b_names.contains(&"phone_list_tools"));

        // Attempting to mount unauthorized CUA, terminal, or phone is denied
        let auth_browser_only = ToolPermissions {
            browser: true,
            screen_view: false,
            cua: false,
            terminal: false,
            phone: false,
        };
        let mut m2 = ToolPermissions::default();
        let denied = mount_tool_groups(
            &json!({ "groups": ["cua", "terminal", "phone"] }),
            auth_browser_only,
            &mut m2,
        );
        assert_eq!(denied["ok"], false);
        assert!(!m2.cua);
        assert!(!m2.terminal);
        assert!(!m2.phone);

        // Background reflection never exposes cua, terminal, or phone even if mounted
        let bg_with_all = tool_definitions(true, true, auth_all, auth_all);
        let bg_all_names = names(&bg_with_all);
        assert!(!bg_all_names.contains(&"cua_click"));
        assert!(!bg_all_names.contains(&"cua_terminal"));
        assert!(!bg_all_names.contains(&"phone_list_tools"));

        // Mounting all authorized groups exposes screen/cua/terminal/phone and removes `tools_mount`
        let full = tool_definitions(true, false, auth_all, auth_all);
        let f_names = names(&full);
        assert!(f_names.contains(&"pet_look_screen"));
        assert!(f_names.contains(&"cua_click"));
        assert!(f_names.contains(&"cua_terminal"));
        assert!(f_names.contains(&"phone_list_tools"));
        assert!(f_names.contains(&"phone_call"));
        assert!(!f_names.contains(&"tools_mount"));
    }

    #[test]
    fn phone_mcp_url_and_sse_response_parsing_work() {
        assert!(validate_phone_mcp_url("http://127.0.0.1:18080/mcp").is_ok());
        assert!(validate_phone_mcp_url("http://192.168.1.42:18080/mcp").is_ok());
        assert!(validate_phone_mcp_url("https://phone.example.com/mcp").is_ok());
        assert!(validate_phone_mcp_url("http://public.example.com/mcp").is_err());
        assert!(validate_phone_mcp_url("file:///etc/passwd").is_err());

        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"isError\":false,\"content\":[{\"type\":\"text\",\"text\":\"ok\"},{\"type\":\"image\",\"mimeType\":\"image/png\",\"data\":\"iVBORw==\"}]}}\n\n";
        let env = parse_mcp_rpc_body(sse).unwrap();
        let formatted = format_mcp_call_result(&env["result"]);
        assert_eq!(formatted["ok"], true);
        assert_eq!(formatted["output"], "ok");
        assert_eq!(formatted["image_data_url"], "data:image/png;base64,iVBORw==");
    }

    #[tokio::test]
    async fn run_terminal_command_executes_and_bounds_output() {
        let res = run_terminal_command("echo aka_terminal_ok", None, 10).await;
        assert_eq!(res["ok"], true);
        assert_eq!(res["timed_out"], false);
        assert!(res["stdout"]
            .as_str()
            .unwrap_or("")
            .contains("aka_terminal_ok"));
    }
}
