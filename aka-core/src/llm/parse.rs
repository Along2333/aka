//! Chat Completions response validation, DSML fallback tool-call parsing,
//! and reply sanitization.

use crate::model::ToolCall;
use serde_json::Value;

const INVALID: &str = "invalid_model_response";
const MAX_REPLY: usize = 32 * 1024;

pub(crate) fn validate_choice(choice: &Value, allow_tools: bool) -> Result<(), &'static str> {
    if !choice.is_object() {
        return Err(INVALID);
    }
    match &choice["finish_reason"] {
        Value::Null => Ok(()),
        Value::String(s) if s == "stop" => Ok(()),
        Value::String(s) if allow_tools && (s == "tool_calls" || s == "function_call") => Ok(()),
        _ => Err("incomplete_model_response"),
    }
}

fn find_dsml_tag(
    s: &str,
    from: usize,
    closing: bool,
    tag_names: &[&str],
) -> Option<(usize, usize, String)> {
    let mut pos = from;
    while pos < s.len() {
        let rel = s[pos..].find('<')?;
        let start = pos + rel;
        let rest = &s[start + 1..];
        let Some(gt_rel) = rest.find('>') else {
            return None;
        };
        let end = start + 1 + gt_rel + 1;
        let inner = &rest[..gt_rel];
        let trimmed = inner.trim_start();
        let (is_close, after_slash) = if let Some(t) = trimmed.strip_prefix('/') {
            (true, t)
        } else {
            (false, trimmed)
        };
        if is_close == closing {
            // Normalize fullwidth vertical bar `｜` (U+FF5C) and ASCII `|` + spaces around `DSML`.
            let after_bars = after_slash
                .trim_start_matches(|c: char| c.is_whitespace() || c == '|' || c == '｜');
            if let Some(after_dsml) = after_bars.strip_prefix("DSML") {
                let after_dsml_bars = after_dsml
                    .trim_start_matches(|c: char| c.is_whitespace() || c == '|' || c == '｜');
                for &name in tag_names {
                    if let Some(tail) = after_dsml_bars.strip_prefix(name) {
                        if tail.is_empty()
                            || tail.starts_with(|c: char| c.is_whitespace() || c == '/')
                        {
                            return Some((start, end, tail.trim().to_owned()));
                        }
                    }
                }
            }
        }
        pos = start + 1;
    }
    None
}

fn extract_xml_attr(attrs: &str, key: &str) -> Option<String> {
    let mut pos = 0;
    while pos < attrs.len() {
        let rest = &attrs[pos..];
        let rel = rest.find(key)?;
        let kstart = pos + rel;
        let before_ok = kstart == 0
            || attrs[..kstart]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
        let after_key = attrs[kstart + key.len()..].trim_start();
        if before_ok {
            if let Some(after_eq) = after_key.strip_prefix('=') {
                let after_eq = after_eq.trim_start();
                if let Some(quote) = after_eq.chars().next().filter(|&c| c == '"' || c == '\'') {
                    let val_part = &after_eq[quote.len_utf8()..];
                    if let Some(end_q) = val_part.find(quote) {
                        return Some(val_part[..end_q].to_owned());
                    }
                }
            }
        }
        pos = kstart + key.len();
    }
    None
}

pub(crate) fn parse_dsml_calls(raw: &str) -> (String, Vec<ToolCall>) {
    if !raw.contains("DSML") {
        return (raw.to_owned(), Vec::new());
    }
    let mut calls = Vec::new();
    let mut clean = String::with_capacity(raw.len());
    let mut cursor = 0;

    while cursor < raw.len() {
        let Some((blk_start, blk_body_start, _)) =
            find_dsml_tag(raw, cursor, false, &["calls", "function_calls"])
        else {
            clean.push_str(&raw[cursor..]);
            break;
        };
        clean.push_str(&raw[cursor..blk_start]);
        let (blk_body_end, next_cursor) =
            match find_dsml_tag(raw, blk_body_start, true, &["calls", "function_calls"]) {
                Some((s, e, _)) => (s, e),
                None => (raw.len(), raw.len()),
            };
        let block = &raw[blk_body_start..blk_body_end];
        let mut inv_pos = 0;
        while let Some((_, inv_body_start, inv_attrs)) =
            find_dsml_tag(block, inv_pos, false, &["invoke"])
        {
            let (inv_body_end, inv_next) =
                match find_dsml_tag(block, inv_body_start, true, &["invoke"]) {
                    Some((s, e, _)) => (s, e),
                    None => (block.len(), block.len()),
                };
            if let Some(tool_name) = extract_xml_attr(&inv_attrs, "name").filter(|n| !n.is_empty())
            {
                let inv_body = &block[inv_body_start..inv_body_end];
                let mut args = serde_json::Map::new();
                let mut p_pos = 0;
                while let Some((_, p_body_start, p_attrs)) =
                    find_dsml_tag(inv_body, p_pos, false, &["parameter"])
                {
                    let (p_body_end, p_next) =
                        match find_dsml_tag(inv_body, p_body_start, true, &["parameter"]) {
                            Some((s, e, _)) => (s, e),
                            None => (inv_body.len(), inv_body.len()),
                        };
                    if let Some(p_name) =
                        extract_xml_attr(&p_attrs, "name").filter(|n| !n.is_empty())
                    {
                        let val_str = &inv_body[p_body_start..p_body_end];
                        let is_string = extract_xml_attr(&p_attrs, "string")
                            .map(|v| v.eq_ignore_ascii_case("true"));
                        let value = match is_string {
                            Some(true) => Value::String(val_str.to_owned()),
                            Some(false) | None => serde_json::from_str::<Value>(val_str.trim())
                                .unwrap_or_else(|_| Value::String(val_str.to_owned())),
                        };
                        args.insert(p_name, value);
                    }
                    p_pos = p_next;
                }
                let id = format!("dsml_call_{}", calls.len());
                calls.push(ToolCall {
                    id,
                    name: tool_name,
                    arguments: Value::Object(args),
                });
            }
            inv_pos = inv_next;
        }
        cursor = next_cursor;
    }

    (clean.trim().to_owned(), calls)
}

pub(crate) fn strip_dsml_blocks(raw: &str) -> String {
    if !raw.contains("DSML") {
        return raw.to_owned();
    }
    let (mut out, _) = parse_dsml_calls(raw);
    // Also strip any stray unclosed DSML invoke/parameter tags if leaked outside a calls wrapper.
    if let Some((start, _, _)) = find_dsml_tag(
        &out,
        0,
        false,
        &["calls", "function_calls", "invoke", "parameter"],
    ) {
        out.truncate(start);
    }
    out
}

pub(crate) fn sanitize_reply(raw: &str) -> String {
    let mut s = raw.to_owned();
    loop {
        let lower = s.to_ascii_lowercase();
        let Some(start) = lower.find("<think>") else {
            break;
        };
        if let Some(end_rel) = lower[start + 7..].find("</think>") {
            s.replace_range(start..start + 7 + end_rel + 8, "");
        } else {
            s.truncate(start);
            break;
        }
    }
    strip_dsml_blocks(&s).trim().to_owned()
}

pub(crate) fn check(reply: String) -> Result<String, &'static str> {
    let reply = sanitize_reply(&reply);
    if reply.trim().is_empty() {
        return Err(INVALID);
    }
    if reply.len() > MAX_REPLY {
        return Err("model_response_too_large");
    }
    Ok(reply)
}
