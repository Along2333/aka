//! Window-scoped Windows UI Automation. The script is fixed, requests arrive on stdin.
use serde_json::{json, Value};

pub fn confirmation(a: &Value) -> Result<Option<String>, &'static str> {
    let field = |name: &str, limit: usize| {
        a[name].as_str().filter(|s| !s.trim().is_empty() && s.chars().count() <= limit
            && !s.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')))
            .ok_or("invalid_control_argument")
    };
    let title = field("title", 160)?;
    let verb = match a["operation"].as_str() {
        Some("inspect") => return Ok(None),
        Some("set") => "填写",
        Some("select") => "选择",
        Some("toggle") => "切换",
        Some("expand") => "展开",
        Some("collapse") => "收起",
        Some("invoke") => "点击",
        _ => return Err("invalid_operation"),
    };
    let target = field("target", 20)?;
    if target.len() != 20 || !target.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("inspect_again");
    }
    let label = field("label", 96)?;
    let content = if a["operation"] == "set" {
        format!("，内容为「{}」", field("value", 500)?)
    } else { String::new() };
    Ok(Some(format!("允许在「{title}」中{verb}「{label}」{content}吗？")))
}

#[cfg(not(windows))]
pub fn run(_: &Value) -> Value {
    json!({"ok":false,"error":"unsupported_platform"})
}

#[cfg(windows)]
pub fn run(a: &Value) -> Value {
    let result = execute(a, || crate::takeover::stopped() || !crate::browser::is_cua_enabled()
        || !crate::browser::is_screen_view_enabled());
    result.unwrap_or_else(|reason| json!({"ok":false,"error":reason,"verified":false,"inspectAgain":true}))
}

#[cfg(windows)]
fn execute(a: &Value, stopped: impl Fn() -> bool) -> Result<Value, &'static str> {
    use std::io::{Read, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    confirmation(a)?;
    if stopped() { return Err("user_takeover"); }
    let system = std::env::var_os("SystemRoot").ok_or("missing_system_root")?;
    let exe = std::path::PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut child = Command::new(exe)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Sta", "-Command", include_str!("controls.ps1")])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_| "automation_unavailable")?;
    let mut out = child.stdout.take().unwrap().take(65536);
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        out.read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(12);
    let result = (|| {
        child.stdin.take().unwrap().write_all(a.to_string().as_bytes()).map_err(|_| "automation_pipe")?;
        loop {
            if stopped() { return Err("user_takeover"); }
            if let Some(status) = child.try_wait().map_err(|_| "automation_wait")? {
                return if status.success() { Ok(()) } else { Err("automation_failed") };
            }
            if Instant::now() >= deadline { return Err("automation_timeout"); }
            std::thread::sleep(Duration::from_millis(35));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let bytes = reader.join().map_err(|_| "automation_reader")?.map_err(|_| "automation_pipe")?;
    result?;
    serde_json::from_slice(&bytes).map_err(|_| "automation_invalid_reply")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_consent_is_scoped_and_never_hides_text() {
        let mut a = json!({"operation":"set","label":"Draft","title":"Sample","value":"abc"});
        assert!(confirmation(&a).is_err());
        a["target"] = json!("00112233445566778899");
        let question = confirmation(&a).unwrap().unwrap();
        assert!(question.contains("Sample") && question.contains("Draft") && question.contains("abc"));
        a["value"] = json!("ok\nother");
        assert!(confirmation(&a).is_err());
        a["operation"] = json!("inspect");
        assert_eq!(confirmation(&a), Ok(None));
    }

    #[cfg(windows)]
    #[test]
    fn missing_window_is_not_an_action() {
        let result = execute(&json!({"operation":"inspect","title":"Nonexistent-7190f4c8-d572"}), || false).unwrap();
        assert_eq!(result["error"], "window_missing_or_ambiguous");
        assert_eq!(result["ok"], false);
    }
}
