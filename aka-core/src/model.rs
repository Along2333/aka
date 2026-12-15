//! Chat Completions transport. Only visible assistant text reaches the host and dialogue history.
use crate::{
    dialogue::{History, Source},
    model_text,
};
use reqwest::{header::CONTENT_TYPE, Client, Url};
use serde_json::{json, Value};
use std::{env, net::IpAddr, time::Duration};

const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_REPLY: usize = 64 * 1024;
const INVALID: &str = "invalid_model_response";

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug)]
pub enum ModelTurn {
    Reply(String),
    ToolCalls {
        assistant_message: Value,
        calls: Vec<ToolCall>,
    },
}

pub struct Model {
    client: Client,
    url: Url,
    name: String,
    key: Option<String>,
    prompt: String,
}

fn setting(name: &str) -> Option<String> {
    env::var(name).ok().filter(|s| !s.trim().is_empty())
}

fn endpoint(raw: &str) -> Result<Url, &'static str> {
    let url = Url::parse(raw).map_err(|_| "invalid_model_url")?;
    let host = url.host_str().ok_or("invalid_model_url")?;
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !(url.scheme() == "https" || url.scheme() == "http" && local)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err("invalid_model_url");
    }
    Ok(url)
}

fn input(source: Source, text: &str) -> Value {
    match source {
        Source::Reflection => json!({"role":"user","content":model_text::THINK}),
        Source::User => json!({"role":"user","content":text}),
        Source::Desktop => {
            json!({"role":"user","name":"desktop_event","content":json!({"observation":text}).to_string()})
        }
    }
}

fn transport(error: reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "model_timeout"
    } else {
        "model_unavailable"
    }
}

impl Model {
    pub fn from_env() -> Result<Self, &'static str> {
        let url = endpoint(&setting("AKA_MODEL_URL").ok_or("model_not_configured")?)?;
        let name = setting("AKA_MODEL").ok_or("model_not_configured")?;
        let key = setting("AKA_API_KEY");
        let prompt = setting("AKA_SYSTEM_PROMPT").unwrap_or_else(|| model_text::DEFAULT.into());
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .no_proxy()
            .build()
            .map_err(|_| "model_unavailable")?;
        Ok(Self {
            client,
            url,
            name,
            key,
            prompt,
        })
    }

    pub async fn generate(
        &self,
        history: &History,
        context: &crate::mind::Context,
        source: Source,
        text: &str,
        images: &[String],
        extra_messages: &[Value],
        tools: Option<&[Value]>,
        stream: bool,
        emit: impl FnMut(&str) -> Result<(), &'static str>,
    ) -> Result<ModelTurn, &'static str> {
        let has_tools = tools.is_some_and(|t| !t.is_empty());
        let mut prompt = self.prompt.clone();
        if has_tools {
            prompt.push_str(model_text::AGENT);
        }
        if context.data.is_some() {
            prompt.push('\n');
            prompt.push_str(model_text::CONTEXT);
            if matches!(source, Source::User) {
                prompt.push_str(model_text::LOOKUP);
            }
        }
        if !matches!(source, Source::Reflection)
            && context
                .data
                .as_ref()
                .is_none_or(|v| v.get("selectedHistory").is_none())
        {
            prompt.push_str(model_text::JOURNAL);
        }
        let mut messages = vec![json!({"role":"system","content":prompt})];
        if let Some(data) = &context.data {
            messages
                .push(json!({"role":"user","name":"memory_context","content":data.to_string()}));
        }
        for turn in &history.turns {
            if turn
                .references
                .iter()
                .any(|id| !context.visibility.active.contains(id))
                || turn
                    .memory_id
                    .as_ref()
                    .is_some_and(|id| !context.visibility.active.contains(id))
                || !context.visibility.allows(&turn.text)
                || !context.visibility.allows(&turn.reply)
            {
                continue;
            }
            if !matches!(turn.source, Source::Reflection) {
                messages.push(input(turn.source, &turn.text));
            }
            messages.push(json!({"role":"assistant","content":turn.reply}));
        }
        let text = if matches!(source, Source::User) {
            let (observation, user) = crate::notes::split_input(text);
            if let Some(line) = observation {
                messages.push(input(Source::Desktop, line))
            }
            user
        } else {
            text
        };
        if matches!(source, Source::User) && !images.is_empty() {
            let mut parts = vec![json!({"type": "text", "text": text})];
            for url in images {
                parts.push(json!({"type": "image_url", "image_url": { "url": url }}));
            }
            messages.push(json!({"role": "user", "content": parts}));
        } else {
            messages.push(input(source, text));
        }
        messages.extend(extra_messages.iter().cloned());

        let effective_stream = stream && !has_tools;
        let mut payload = json!({
            "model": self.name,
            "messages": messages,
            "stream": effective_stream
        });
        if let Some(tool_list) = tools.filter(|t| !t.is_empty()) {
            payload["tools"] = json!(tool_list);
            payload["tool_choice"] = json!("auto");
        }

        let mut request = self.client.post(self.url.clone()).json(&payload);
        if let Some(key) = &self.key {
            request = request.bearer_auth(key);
        }
        let mut response = request.send().await.map_err(transport)?;

        // Graceful fallback if the provider rejects OpenAI `tools` with HTTP 400.
        if response.status().as_u16() == 400 && has_tools && extra_messages.is_empty() {
            payload.as_object_mut().map(|o| {
                o.remove("tools");
                o.remove("tool_choice");
                o.insert("stream".into(), json!(stream));
            });
            let mut retry = self.client.post(self.url.clone()).json(&payload);
            if let Some(key) = &self.key {
                retry = retry.bearer_auth(key);
            }
            response = retry.send().await.map_err(transport)?;
            return match response.status().as_u16() {
                200..=299 => Self::read_reply(response, stream, false, emit).await,
                401 | 403 => Err("model_auth_failed"),
                429 => Err("model_rate_limited"),
                500..=599 => Err("model_unavailable"),
                _ => Err("model_request_rejected"),
            };
        }

        match response.status().as_u16() {
            200..=299 => (),
            401 | 403 => return Err("model_auth_failed"),
            429 => return Err("model_rate_limited"),
            500..=599 => return Err("model_unavailable"),
            _ => return Err("model_request_rejected"),
        }
        Self::read_reply(response, stream, has_tools, emit).await
    }

    async fn read_reply(
        mut response: reqwest::Response,
        stream: bool,
        allow_tools: bool,
        mut emit: impl FnMut(&str) -> Result<(), &'static str>,
    ) -> Result<ModelTurn, &'static str> {
        let sse = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .eq_ignore_ascii_case("text/event-stream")
            });
        let mut bytes = Vec::new();
        let mut cursor = 0;
        let mut data = String::new();
        let mut output = String::new();
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            if bytes.len() + chunk.len() > MAX_BODY {
                return Err("model_response_too_large");
            }
            let start = bytes.len();
            bytes.extend_from_slice(&chunk);
            if !sse {
                continue;
            }
            for end in start..bytes.len() {
                if bytes[end] != b'\n' {
                    continue;
                }
                let line = std::str::from_utf8(&bytes[cursor..end])
                    .map_err(|_| INVALID)?
                    .trim_end_matches('\r');
                cursor = end + 1;
                if let Some(value) = line.strip_prefix("data:") {
                    data.push_str(value.trim_start());
                    data.push('\n');
                } else if line.is_empty() && !data.is_empty() {
                    if data.trim() == "[DONE]" {
                        return check(output).map(ModelTurn::Reply);
                    }
                    let event: Value = serde_json::from_str(&data).map_err(|_| INVALID)?;
                    data.clear();
                    if event.get("error").is_some() {
                        return Err("model_stream_error");
                    }
                    if event["choices"].as_array().is_some_and(Vec::is_empty) {
                        continue;
                    }
                    let choice = &event["choices"][0];
                    validate_choice(choice, false)?;
                    let delta = &choice["delta"];
                    if !delta.is_object()
                        || !delta["tool_calls"].is_null()
                        || !(delta["content"].is_null() || delta["content"].is_string())
                        || !(delta["role"].is_null() || delta["role"] == "assistant")
                    {
                        return Err(INVALID);
                    }
                    if let Some(part) = delta["content"].as_str().filter(|s| !s.is_empty()) {
                        if output.len() + part.len() > MAX_REPLY {
                            return Err("model_response_too_large");
                        }
                        output.push_str(part);
                        if stream {
                            emit(part)?;
                        }
                    }
                }
            }
        }
        if sse {
            return Err("incomplete_model_response");
        }
        let body: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        let choice = &body["choices"][0];
        validate_choice(choice, allow_tools)?;
        let message = &choice["message"];
        if message["role"] != "assistant" {
            return Err(INVALID);
        }
        if let Some(raw_calls) = message["tool_calls"].as_array().filter(|a| !a.is_empty()) {
            if !allow_tools {
                return Err(INVALID);
            }
            let mut calls = Vec::with_capacity(raw_calls.len());
            for (idx, tc) in raw_calls.iter().enumerate() {
                let id = tc["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("call_{idx}"));
                let name = tc["function"]["name"]
                    .as_str()
                    .ok_or(INVALID)?
                    .to_owned();
                let raw_args = &tc["function"]["arguments"];
                let arguments = match raw_args {
                    Value::String(s) if s.trim().is_empty() => json!({}),
                    Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                    Value::Object(_) => raw_args.clone(),
                    _ => json!({}),
                };
                calls.push(ToolCall {
                    id,
                    name,
                    arguments,
                });
            }
            let assistant_message = json!({
                "role": "assistant",
                "content": message["content"].as_str().unwrap_or(""),
                "tool_calls": raw_calls
            });
            return Ok(ModelTurn::ToolCalls {
                assistant_message,
                calls,
            });
        }
        if !message["tool_calls"].is_null() && !allow_tools {
            return Err(INVALID);
        }
        let reply = check(message["content"].as_str().ok_or(INVALID)?.to_owned())?;
        if stream {
            emit(&reply)?;
        }
        Ok(ModelTurn::Reply(reply))
    }
}

fn validate_choice(choice: &Value, allow_tools: bool) -> Result<(), &'static str> {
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

fn is_bar_char(c: char) -> bool {
    matches!(
        c,
        '|' | '\u{ff5c}' | '\u{2502}' | '\u{2503}' | '\u{2223}' | '\u{00a6}' | '\u{4e28}'
    )
}

fn is_dsml_tag_start(tail: &str) -> bool {
    let mut chars = tail.chars();
    if chars.next() != Some('<') {
        return false;
    }
    let mut seen_bar = false;
    let mut rest = String::new();
    for c in chars {
        if rest.is_empty() {
            if c.is_whitespace() || c == '/' {
                continue;
            }
            if is_bar_char(c) {
                seen_bar = true;
                continue;
            }
        }
        if !seen_bar {
            return false;
        }
        rest.push(c);
        if rest.len() >= 4 {
            break;
        }
    }
    seen_bar && rest.eq_ignore_ascii_case("dsml")
}

fn find_dsml_block_end(tail: &str) -> Option<usize> {
    // Advance past the entire DSML block (including any nested invoke/parameter tags and their bodies).
    // Find the last closing DSML tag (`</...DSML...>`).
    let mut last_close_end = None;
    let mut i = 0;
    while let Some(rel) = tail[i..].find('<') {
        let pos = i + rel;
        let slice = &tail[pos..];
        if is_dsml_tag_start(slice) {
            let is_closing = slice[1..].trim_start().starts_with('/');
            if let Some(gt) = slice.find('>') {
                if is_closing {
                    last_close_end = Some(pos + gt + 1);
                }
                i = pos + gt + 1;
                continue;
            } else {
                // Truncated/unclosed DSML tag: consume through end of string.
                return Some(tail.len());
            }
        }
        i = pos + 1;
    }
    last_close_end
}

fn sanitize_reply(raw: &str) -> String {
    let mut s = raw.to_owned();
    // 1. Strip <think>...</think> blocks (and unclosed trailing <think>)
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
    // 2. Strip leaked DeepSeek DSML tool-call markup (any single/double fullwidth or ASCII bar variant,
    // including nested parameter bodies and truncated/unclosed DSML tails).
    let mut cleaned = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while !rest.is_empty() {
        if let Some(lt) = rest.find('<') {
            cleaned.push_str(&rest[..lt]);
            let tail = &rest[lt..];
            if is_dsml_tag_start(tail) {
                if let Some(end) = find_dsml_block_end(tail) {
                    rest = &tail[end..];
                    continue;
                }
                // Unclosed DSML block without a closing tag: drop the entire trailing DSML payload.
                break;
            }
            cleaned.push('<');
            rest = &tail[1..];
        } else {
            cleaned.push_str(rest);
            break;
        }
    }
    cleaned.trim().to_owned()
}

fn check(reply: String) -> Result<String, &'static str> {
    let reply = sanitize_reply(&reply);
    if reply.trim().is_empty() {
        return Err(INVALID);
    }
    if reply.len() > MAX_REPLY {
        return Err("model_response_too_large");
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_loopback_can_use_plain_http_and_credentials_do_not_belong_in_urls() {
        for raw in [
            "http://example.invalid/chat",
            "https://key@localhost/chat",
            "https://example.invalid/chat?token=x",
            "file:///a",
        ] {
            assert!(endpoint(raw).is_err());
        }
        for raw in [
            "http://127.0.0.1:9000/chat",
            "http://[::1]/chat",
            "https://example.invalid/chat",
        ] {
            assert!(endpoint(raw).is_ok());
        }
    }

    #[test]
    fn sanitize_reply_strips_think_tags_and_leaked_dsml_markup() {
        assert_eq!(
            sanitize_reply("<think>内部思考内容</think>[joy] 你好呀！"),
            "[joy] 你好呀！"
        );
        assert_eq!(
            sanitize_reply("好的，我点一下。< | | DSML | | invoke name=\"browser_click\">"),
            "好的，我点一下。"
        );
        assert_eq!(
            sanitize_reply("<｜DSML｜invoke name=\"browser_click\">"),
            ""
        );
        assert_eq!(
            sanitize_reply("<｜｜DSML｜｜invoke name=\"browser_click\"><｜｜DSML｜｜parameter name=\"ref\">e4</｜｜DSML｜｜parameter></｜｜DSML｜｜invoke>"),
            ""
        );
        assert_eq!(
            sanitize_reply("我看看这个视频< ｜｜ DSML ｜｜ invoke name=\""),
            "我看看这个视频"
        );
    }
}
