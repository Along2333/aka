use super::*;

pub(super) fn reflection_decision(reply:&str)->(Result<Decision,serde_json::Error>,Option<u64>){
    let mut raw=serde_json::from_str::<Value>(reply).unwrap_or_default();
    let minutes=raw.as_object_mut().and_then(|o|o.remove("resumeAfterMinutes"))
        .and_then(|v|v.as_u64()).filter(|n|(1..=1440).contains(n));
    (serde_json::from_value(raw),minutes)
}

pub(super) fn is_traceable_tool(name: &str) -> bool {
    matches!(
        name,
        "web_fetch"
            | "douyin_transcribe"
            | "browser_open"
            | "browser_snapshot"
            | "browser_screenshot"
            | "browser_click"
            | "pet_look_screen"
            | "pet_capture_window"
            | "cua_terminal"
            | "cua_focus"
    )
}

pub(super) fn compact_snippet(raw: &str, max_chars: usize) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

pub(super) fn summarize_tool_trace(name: &str, args: &Value, output: &str) -> Option<(String, String)> {
    if !is_traceable_tool(name) {
        return None;
    }
    let meta: Value = serde_json::from_str(output).unwrap_or_else(|_| json!({}));
    if meta["ok"].as_bool() == Some(false) {
        let err = meta["error"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("failed");
        let target = args["url"]
            .as_str()
            .or_else(|| args["name"].as_str())
            .or_else(|| args["title"].as_str())
            .or_else(|| args["command"].as_str())
            .unwrap_or("");
        let summary = if target.is_empty() {
            format!("failed ({err})")
        } else {
            format!("{} -> failed ({err})", compact_snippet(target, 70))
        };
        return Some((name.to_owned(), summary));
    }

    let title = meta["title"]
        .as_str()
        .or_else(|| meta["window_title"].as_str())
        .or_else(|| args["title"].as_str())
        .map(|s| compact_snippet(s, 60))
        .filter(|s| !s.is_empty());
    let url = meta["url"]
        .as_str()
        .or_else(|| args["url"].as_str())
        .map(|s| compact_snippet(s, 70))
        .filter(|s| !s.is_empty());
    let visual = meta["visual_analysis"]
        .as_str()
        .map(|s| compact_snippet(s, 95))
        .filter(|s| !s.is_empty());

    let summary = match name {
        "cua_terminal" => {
            let cmd = args["command"].as_str().unwrap_or("").trim();
            compact_snippet(cmd, 110)
        }
        "pet_look_screen" | "pet_capture_window" => match (title, visual) {
            (Some(t), Some(v)) => format!("{t} | {v}"),
            (None, Some(v)) => v,
            (Some(t), None) => t,
            (None, None) => "captured".into(),
        },
        _ => {
            let snippet = visual.or_else(|| {
                meta["excerpt"]
                    .as_str()
                    .or_else(|| meta["text"].as_str())
                    .or_else(|| meta["content"].as_str())
                    .or_else(|| meta["output"].as_str())
                    .map(|s| compact_snippet(s, 85))
                    .filter(|s| !s.is_empty())
            });
            match (title, url, snippet) {
                (Some(t), Some(u), _) => format!("{t} ({u})"),
                (Some(t), None, Some(s)) => format!("{t} | {s}"),
                (Some(t), None, None) => t,
                (None, Some(u), Some(s)) => format!("{u} | {s}"),
                (None, Some(u), None) => u,
                (None, None, Some(s)) => s,
                (None, None, None) => return None,
            }
        }
    };
    if summary.trim().is_empty() {
        return None;
    }
    Some((name.to_owned(), summary))
}

pub(super) fn public_share_source(item: &Value, view: &crate::journal::Visibility, at: &str) -> Reply {
    let url=item["url"].as_str().filter(|u|crate::reading::address(u).is_ok() && view.allows(u)).ok_or("check_sources")?;
    let key=item["key"].as_str().filter(|k|k.starts_with("read:")).ok_or("check_sources")?;
    let excerpt=item["article"].as_str().filter(|s|!s.trim().is_empty() && view.allows(s)).ok_or("no_article")?;
    Ok(json!({"kind":"page","key":key,"speaker":"external","url":url,
        "excerpt":excerpt,"untrusted":true,"time":at}))
}

pub(super) fn public_share_matches(source: &Value, key: &str, quote: &str) -> bool {
    source["kind"]=="page" && source["key"]==key && !quote.trim().is_empty()
        && source["excerpt"].as_str().is_some_and(|s|s.contains(quote))
}

pub(super) fn tag_untrusted_web_text(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("[untrusted-web]") {
        return trimmed.chars().take(max_chars).collect();
    }
    const PREFIX: &str = "[untrusted-web] ";
    let budget = max_chars.saturating_sub(PREFIX.chars().count());
    format!("{PREFIX}{}", trimmed.chars().take(budget).collect::<String>())
}

pub(super) fn tag_untrusted_web_args(tool_name: &str, args: &mut Value) {
    let Some(obj) = args.as_object_mut() else {
        return;
    };
    match tool_name {
        "project_update" => {
            if let Some(p) = obj.get("progress_note").and_then(Value::as_str) {
                if !p.trim().is_empty() {
                    obj.insert("progress_note".into(), json!(tag_untrusted_web_text(p, 500)));
                }
            }
            if let Some(steps) = obj.get_mut("steps").and_then(Value::as_array_mut) {
                for step in steps {
                    if let Some(note) = step.get("note").and_then(Value::as_str).map(str::to_owned) {
                        if !note.trim().is_empty() {
                            step["note"] = json!(tag_untrusted_web_text(&note, 200));
                        }
                    }
                }
            }
        }
        "curiosity_seed" => {
            if let Some(summary) = obj.get("summary").and_then(Value::as_str) {
                if !summary.trim().is_empty() {
                    obj.insert("summary".into(), json!(tag_untrusted_web_text(summary, 500)));
                }
            }
        }
        _ => {}
    }
}

pub(super) fn flush_recent_actions(
    store: &mut Store,
    traces: &[(String, String)],
    now: chrono::DateTime<chrono::FixedOffset>,
) {
    if traces.is_empty() {
        return;
    }
    if let Ok((rev, mut st)) = FrontierState::load(store) {
        for (tool, summary) in traces {
            st.record_recent_action(tool, summary, now);
        }
        let _ = st.commit(store, rev);
    }
}
