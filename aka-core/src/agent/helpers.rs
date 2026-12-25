use super::*;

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

pub(super) fn truncate_chars(s: &str, max_chars: usize) -> String {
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

pub(super) async fn run_terminal_command(command: &str, cwd: Option<&str>, timeout_secs: u64) -> Value {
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

pub(crate) async fn run_web_fetch(raw_url: &str) -> Value {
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

const GLOSSARY: &str = "workspace/partner/game-glossary.md";

pub(super) fn glossary(store: &mut Store, context: &mut Context, args: &Value) -> crate::Reply {
    let (_, previous) = store.get_document(GLOSSARY)?;
    let mut body = previous.unwrap_or_default();
    match args["action"].as_str() {
        Some("search") => {
            let q = args["query"].as_str().unwrap_or("").trim().to_lowercase();
            let offset = args["offset"].as_u64().unwrap_or(0) as usize;
            let mut rows = body.lines().enumerate()
                .filter(|(_, line)| context.visibility.line(line) && !line.trim().is_empty() && line.to_lowercase().contains(&q))
                .skip(offset);
            let matches: Vec<_> = rows.by_ref().take(10)
                .map(|(i, line)| json!({"line":i+1,"text":truncate_chars(line, 550)}))
                .collect();
            let next = rows.next().map(|_| offset + matches.len());
            Ok(json!({"ok":true,"path":GLOSSARY,"matches":matches,"nextOffset":next}))
        }
        Some("append") => {
            if context.data.as_ref().is_some_and(|d| d.get("selectedHistory").is_some()) {
                return Err("archive_selection_read_only");
            }
            let field = |key: &str, limit: usize| {
                let value = args[key].as_str().unwrap_or("").trim();
                if value.is_empty() || value.chars().count() > limit
                    || value.contains('|') || value.chars().any(char::is_control) {
                    return Err("invalid_glossary_field");
                }
                Ok(value)
            };
            let term = field("term", 64)?;
            let meaning = field("meaning", 300)?;
            let source = args.get("source").map(|_| field("source", 160)).transpose()?;
            let key = term.to_lowercase();
            for (i, line) in body.lines().enumerate() {
                if line.split_once('|').is_some_and(|(word, _)| word.trim().to_lowercase() == key) {
                    return Ok(json!({"ok":true,"added":false,"line":i+1,"existing":line}));
                }
            }
            if body.is_empty() {
                body.push_str("# 游戏术语词典\n");
            }
            if !body.ends_with('\n') { body.push('\n'); }
            if !body.lines().any(|s| s == "## 新增词条") {
                body.push_str("\n## 新增词条\n");
            }
            let line = body.lines().count() + 1;
            body.push_str(&format!("{term}|{meaning}"));
            if let Some(source) = source { body.push_str(&format!("（{source}）")); }
            body.push('\n');
            let saved = store.write(context.revision, vec![crate::store::Document {
                key: GLOSSARY.into(), text: body,
            }])?;
            context.revision = saved["revision"].as_i64().unwrap();
            Ok(json!({"ok":true,"added":true,"path":GLOSSARY,"term":term,"line":line}))
        }
        _ => Err("invalid_glossary_action"),
    }
}
