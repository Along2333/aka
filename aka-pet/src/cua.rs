//! Cross-platform Computer Use (CUA) actions, terminal-window input guardrails,
//! window enumeration/focus/capture, and zoomed screen region capture.
//! - Windows: native Win32 User32 & Kernel32 (`SendInput`, `EnumWindows`, `QueryFullProcessImageNameW`).
//! - macOS: CoreGraphics JXA (`osascript -l JavaScript`) + `System Events`.
//! - Linux: `xdotool` + `/proc/<pid>/exe`.
use serde_json::{json, Value};

const TERMINAL_BINARIES: &[&str] = &[
    "cmd",
    "powershell",
    "powershell_ise",
    "pwsh",
    "windowsterminal",
    "wt",
    "conhost",
    "openconsole",
    "wsl",
    "bash",
    "sh",
    "zsh",
    "fish",
    "mintty",
    "putty",
    "terminal",
    "iterm",
    "iterm2",
    "warp",
    "ghostty",
    "hyper",
    "tabby",
    "alacritty",
    "kitty",
    "wezterm",
    "wezterm-gui",
    "gnome-terminal-server",
    "kgx",
    "ptyxis",
    "konsole",
    "xterm",
    "uxterm",
    "foot",
    "tilix",
    "terminator",
    "xfce4-terminal",
    "yakuake",
    "guake",
    "lxterminal",
    "mate-terminal",
];

pub fn is_terminal_binary(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let file_name = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    let lower = file_name.to_ascii_lowercase();
    let stem = lower
        .strip_suffix(".exe")
        .or_else(|| lower.strip_suffix(".app"))
        .unwrap_or(&lower);
    TERMINAL_BINARIES.contains(&stem) || stem.starts_with("gnome-terminal-")
}

/// Detects key combos that launch a system Run / command launcher box (e.g. `Win+R`, `Meta+R`, `Super+R`).
pub fn opens_run_box(combo: &str) -> bool {
    let mut has_meta = false;
    let mut has_r = false;
    for part in combo.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "win" | "meta" | "super" | "cmd" | "command" => has_meta = true,
            "r" => has_r = true,
            _ => return false,
        }
    }
    has_meta && has_r
}

pub fn foreground_is_terminal() -> bool {
    platform::foreground_process_name().is_some_and(|name| is_terminal_binary(&name))
}

pub fn parse_vk(token: &str) -> Option<u16> {
    let t = token.trim().to_ascii_lowercase();
    match t.as_str() {
        "ctrl" | "control" => Some(0x11),
        "alt" | "menu" => Some(0x12),
        "shift" => Some(0x10),
        "win" | "meta" | "super" | "cmd" | "command" => Some(0x5B),
        "enter" | "return" => Some(0x0D),
        "esc" | "escape" => Some(0x1B),
        "tab" => Some(0x09),
        "space" | " " => Some(0x20),
        "backspace" | "bs" => Some(0x08),
        "delete" | "del" => Some(0x2E),
        "insert" | "ins" => Some(0x2D),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" | "pgup" => Some(0x21),
        "pagedown" | "pgdn" => Some(0x22),
        "left" | "arrowleft" => Some(0x25),
        "up" | "arrowup" => Some(0x26),
        "right" | "arrowright" => Some(0x27),
        "down" | "arrowdown" => Some(0x28),
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),
        _ if t.len() == 1 => {
            let b = t.as_bytes()[0];
            if b.is_ascii_lowercase() {
                Some((b - b'a' + b'A') as u16)
            } else if b.is_ascii_digit() {
                Some(b as u16)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn zoom_screen(x: i32, y: i32, width: i32, height: i32) -> Value {
    let w = width.clamp(80, 1920);
    let h = height.clamp(80, 1200);
    match crate::capture::capture_rect_png_data_url(x.max(0), y.max(0), w, h, 1024) {
        Ok((out_w, out_h, data_url)) => json!({
            "ok": true,
            "region": { "x": x.max(0), "y": y.max(0), "width": w, "height": h },
            "width": out_w,
            "height": out_h,
            "image_data_url": data_url
        }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::parse_vk;
    use serde_json::{json, Value};
    use std::{ffi::c_void, mem, thread, time::Duration};

    const INPUT_MOUSE: u32 = 0;
    const INPUT_KEYBOARD: u32 = 1;

    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
    const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
    const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
    const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
    const MOUSEEVENTF_WHEEL: u32 = 0x0800;

    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const KEYEVENTF_UNICODE: u32 = 0x0004;

    pub fn foreground_bounds() -> Option<[i32;4]> {
        let mut r = Rect { left:0, top:0, right:0, bottom:0 };
        (unsafe { GetWindowRect(GetForegroundWindow(), &mut r) } != 0)
            .then_some([r.left, r.top, r.right, r.bottom])
    }
    const SW_RESTORE: i32 = 9;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseInput {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeybdInput {
        w_vk: u16,
        w_scan: u16,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct HardwareInput {
        u_msg: u32,
        w_param_l: u16,
        w_param_h: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    union InputUnion {
        mi: MouseInput,
        ki: KeybdInput,
        hi: HardwareInput,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Input {
        r#type: u32,
        u: InputUnion,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetCursorPos(x: i32, y: i32) -> i32;
        fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
        fn EnumWindows(
            cb: extern "system" fn(*mut c_void, isize) -> i32,
            lparam: isize,
        ) -> i32;
        fn IsWindowVisible(hwnd: *mut c_void) -> i32;
        fn IsIconic(hwnd: *mut c_void) -> i32;
        fn GetWindowTextLengthW(hwnd: *mut c_void) -> i32;
        fn GetWindowTextW(hwnd: *mut c_void, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowRect(hwnd: *mut c_void, lp_rect: *mut Rect) -> i32;
        fn GetForegroundWindow() -> *mut c_void;
        fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
        fn ShowWindow(hwnd: *mut c_void, n_cmd_show: i32) -> i32;
        fn GetWindowThreadProcessId(hwnd: *mut c_void, lpdw_process_id: *mut u32) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            h_process: *mut c_void,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    pub fn foreground_process_name() -> Option<String> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return None;
            }
            let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if hproc.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut size);
            CloseHandle(hproc);
            if ok == 0 || size == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        }
    }

    fn send_inputs(inputs: &[Input]) {
        if inputs.is_empty() {
            return;
        }
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                mem::size_of::<Input>() as i32,
            );
        }
        crate::takeover::acknowledge_input();
    }

    fn mouse_event(flags: u32, mouse_data: u32) -> Input {
        Input {
            r#type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx: 0,
                    dy: 0,
                    mouse_data,
                    dw_flags: flags,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        }
    }

    fn key_vk(vk: u16, up: bool) -> Input {
        Input {
            r#type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: vk,
                    w_scan: 0,
                    dw_flags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        }
    }

    fn key_unicode(code_unit: u16, up: bool) -> Input {
        Input {
            r#type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: 0,
                    w_scan: code_unit,
                    dw_flags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        }
    }

    pub fn move_cursor(x: i32, y: i32) -> Value {
        unsafe {
            SetCursorPos(x, y);
            crate::takeover::acknowledge_input();
        }
        json!({ "ok": true, "x": x, "y": y })
    }

    pub fn click(x: i32, y: i32, button: &str, double: bool) -> Value {
        unsafe {
            SetCursorPos(x, y);
            crate::takeover::acknowledge_input();
        }
        thread::sleep(Duration::from_millis(25));
        let (down, up) = match button {
            "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        };
        if crate::takeover::stopped() { return json!({"ok":false,"error":"user_takeover"}); }
        send_inputs(&[mouse_event(down, 0), mouse_event(up, 0)]);
        if double {
            thread::sleep(Duration::from_millis(55));
            if crate::takeover::stopped() { return json!({"ok":false,"error":"user_takeover"}); }
            send_inputs(&[mouse_event(down, 0), mouse_event(up, 0)]);
        }
        json!({ "ok": true, "x": x, "y": y, "button": button, "double": double })
    }

    pub fn drag(from_x: i32, from_y: i32, to_x: i32, to_y: i32) -> Value {
        unsafe {
            SetCursorPos(from_x, from_y);
            crate::takeover::acknowledge_input();
        }
        thread::sleep(Duration::from_millis(30));
        if crate::takeover::stopped() { return json!({"ok":false,"error":"user_takeover"}); }
        send_inputs(&[mouse_event(MOUSEEVENTF_LEFTDOWN, 0)]);
        let steps = 12;
        for i in 1..=steps {
            if crate::takeover::stopped() {
                send_inputs(&[mouse_event(MOUSEEVENTF_LEFTUP, 0)]);
                return json!({"ok":false,"error":"user_takeover"});
            }
            let t = i as f64 / steps as f64;
            let cx = (from_x as f64 + (to_x - from_x) as f64 * t).round() as i32;
            let cy = (from_y as f64 + (to_y - from_y) as f64 * t).round() as i32;
            unsafe {
                SetCursorPos(cx, cy);
                crate::takeover::acknowledge_input();
            }
            thread::sleep(Duration::from_millis(14));
        }
        send_inputs(&[mouse_event(MOUSEEVENTF_LEFTUP, 0)]);
        json!({ "ok": true, "from": [from_x, from_y], "to": [to_x, to_y] })
    }

    pub fn scroll(x: Option<i32>, y: Option<i32>, delta: i32) -> Value {
        if let (Some(px), Some(py)) = (x, y) {
            unsafe {
                SetCursorPos(px, py);
                crate::takeover::acknowledge_input();
            }
            thread::sleep(Duration::from_millis(20));
        }
        let clamped = delta.clamp(-2400, 2400);
        if crate::takeover::stopped() { return json!({"ok":false,"error":"user_takeover"}); }
        send_inputs(&[mouse_event(MOUSEEVENTF_WHEEL, clamped as u32)]);
        json!({ "ok": true, "delta": clamped })
    }

    pub fn type_text(text: &str) -> Value {
        if text.is_empty() || text.chars().count() > 2000 {
            return json!({ "ok": false, "error": "invalid_text_length" });
        }
        let mut batch = Vec::with_capacity(text.len() * 2);
        for ch in text.chars() {
            if ch == '\n' {
                batch.push(key_vk(0x0D, false));
                batch.push(key_vk(0x0D, true));
                continue;
            }
            if ch == '\r' {
                continue;
            }
            let mut units = [0u16; 2];
            for unit in ch.encode_utf16(&mut units) {
                batch.push(key_unicode(*unit, false));
                batch.push(key_unicode(*unit, true));
            }
        }
        for chunk in batch.chunks(32) {
            if crate::takeover::stopped() { return json!({"ok":false,"error":"user_takeover"}); }
            send_inputs(chunk);
            thread::sleep(Duration::from_millis(6));
        }
        json!({ "ok": true, "typedChars": text.chars().count() })
    }

    pub fn press_key_combo(combo: &str) -> Value {
        let parts: Vec<&str> = combo
            .split('+')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() || parts.len() > 4 {
            return json!({ "ok": false, "error": "invalid_key_combo" });
        }
        let mut vks = Vec::with_capacity(parts.len());
        for p in &parts {
            match parse_vk(p) {
                Some(vk) => vks.push(vk),
                None => return json!({ "ok": false, "error": format!("unknown_key: {p}") }),
            }
        }
        let mut seq = Vec::with_capacity(vks.len() * 2);
        for &vk in &vks {
            seq.push(key_vk(vk, false));
        }
        for &vk in vks.iter().rev() {
            seq.push(key_vk(vk, true));
        }
        if crate::takeover::stopped() { return json!({"ok":false,"error":"user_takeover"}); }
        send_inputs(&seq);
        json!({ "ok": true, "key": combo })
    }

    struct WindowEntry {
        hwnd: usize,
        title: String,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        minimized: bool,
        foreground: bool,
    }

    struct EnumCtx {
        fg: usize,
        list: Vec<WindowEntry>,
    }

    extern "system" fn enum_windows_proc(hwnd: *mut c_void, lparam: isize) -> i32 {
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return 1;
            }
            let mut buf = vec![0u16; (len as usize) + 1];
            let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if copied <= 0 {
                return 1;
            }
            let title = String::from_utf16_lossy(&buf[..copied as usize])
                .trim()
                .to_owned();
            if title.is_empty() {
                return 1;
            }
            let mut rect = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return 1;
            }
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width < 40 || height < 40 {
                return 1;
            }
            let ctx = &mut *(lparam as *mut EnumCtx);
            if ctx.list.len() < 40 {
                ctx.list.push(WindowEntry {
                    hwnd: hwnd as usize,
                    title,
                    x: rect.left,
                    y: rect.top,
                    width,
                    height,
                    minimized: IsIconic(hwnd) != 0,
                    foreground: (hwnd as usize) == ctx.fg,
                });
            }
        }
        1
    }

    fn enumerate_windows() -> Vec<WindowEntry> {
        let mut ctx = EnumCtx {
            fg: unsafe { GetForegroundWindow() as usize },
            list: Vec::new(),
        };
        unsafe {
            EnumWindows(enum_windows_proc, (&mut ctx as *mut EnumCtx) as isize);
        }
        ctx.list
    }

    pub fn list_windows() -> Value {
        let items: Vec<Value> = enumerate_windows()
            .into_iter()
            .map(|w| {
                json!({
                    "title": w.title,
                    "x": w.x,
                    "y": w.y,
                    "width": w.width,
                    "height": w.height,
                    "minimized": w.minimized,
                    "foreground": w.foreground,
                })
            })
            .collect();
        json!({ "ok": true, "windows": items })
    }

    pub fn focus_window(query: &str) -> Value {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return json!({ "ok": false, "error": "missing_title" });
        }
        let windows = enumerate_windows();
        let found = windows
            .into_iter()
            .find(|w| w.title.to_ascii_lowercase().contains(&q));
        match found {
            Some(w) => {
                unsafe {
                    let hwnd = w.hwnd as *mut c_void;
                    if w.minimized {
                        ShowWindow(hwnd, SW_RESTORE);
                    }
                    SetForegroundWindow(hwnd);
                }
                thread::sleep(Duration::from_millis(120));
                json!({ "ok": true, "focused": w.title, "x": w.x, "y": w.y, "width": w.width, "height": w.height })
            }
            None => json!({ "ok": false, "error": "window_not_found" }),
        }
    }

    pub fn capture_window(query: &str, bring_front: bool) -> Value {
        let q = query.trim().to_ascii_lowercase();
        let windows = enumerate_windows();
        let found = if q.is_empty() {
            windows.into_iter().find(|w| w.foreground && !w.minimized)
        } else {
            windows
                .into_iter()
                .find(|w| w.title.to_ascii_lowercase().contains(&q))
        };
        let Some(win) = found else {
            return json!({
                "ok": false,
                "error": "window_not_found",
                "hint": "Call cua_windows first to see available window titles."
            });
        };
        let mut x = win.x;
        let mut y = win.y;
        let mut width = win.width;
        let mut height = win.height;
        if bring_front || win.minimized {
            unsafe {
                let hwnd = win.hwnd as *mut c_void;
                if win.minimized {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
            thread::sleep(Duration::from_millis(160));
            let mut r = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe {
                if GetWindowRect(win.hwnd as *mut c_void, &mut r) != 0 {
                    let rw = r.right - r.left;
                    let rh = r.bottom - r.top;
                    if rw >= 40 && rh >= 40 {
                        x = r.left;
                        y = r.top;
                        width = rw;
                        height = rh;
                    }
                }
            }
        }
        match crate::capture::capture_rect_png_data_url(x, y, width, height, 1920) {
            Ok((img_w, img_h, data_url)) => json!({
                "ok": true,
                "title": win.title,
                "window_rect": { "x": x, "y": y, "width": width, "height": height },
                "width": img_w,
                "height": img_h,
                "image_data_url": data_url
            }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use serde_json::{json, Value};
    use std::{process::Command, thread, time::Duration};

    fn run_jxa(script: &str) -> Result<String, String> {
        let out = Command::new("osascript")
            .args(["-l", "JavaScript", "-e", script])
            .output()
            .map_err(|e| format!("osascript_failed: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    pub fn foreground_process_name() -> Option<String> {
        let out = Command::new("osascript")
            .args([
                "-e",
                r#"tell application "System Events" to get name of first application process whose frontmost is true"#,
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!s.is_empty()).then_some(s)
    }

    pub fn move_cursor(x: i32, y: i32) -> Value {
        let js = format!(
            "ObjC.import('CoreGraphics'); $.CGWarpMouseCursorPosition($.CGPointMake({x}, {y})); 'ok';"
        );
        match run_jxa(&js) {
            Ok(_) => json!({ "ok": true, "x": x, "y": y }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    pub fn click(x: i32, y: i32, button: &str, double: bool) -> Value {
        let (down_ev, up_ev, btn_num) = match button {
            "right" => ("$.kCGEventRightMouseDown", "$.kCGEventRightMouseUp", 1),
            "middle" => ("$.kCGEventOtherMouseDown", "$.kCGEventOtherMouseUp", 2),
            _ => ("$.kCGEventLeftMouseDown", "$.kCGEventLeftMouseUp", 0),
        };
        let clicks = if double { 2 } else { 1 };
        let js = format!(
            r#"ObjC.import('CoreGraphics');
            const pt = $.CGPointMake({x}, {y});
            for (let i = 1; i <= {clicks}; i++) {{
                const d = $.CGEventCreateMouseEvent(null, {down_ev}, pt, {btn_num});
                $.CGEventSetIntegerValueField(d, $.kCGMouseEventClickState, i);
                $.CGEventPost($.kCGHIDEventTap, d);
                const u = $.CGEventCreateMouseEvent(null, {up_ev}, pt, {btn_num});
                $.CGEventSetIntegerValueField(u, $.kCGMouseEventClickState, i);
                $.CGEventPost($.kCGHIDEventTap, u);
            }}
            'ok';"#
        );
        match run_jxa(&js) {
            Ok(_) => json!({ "ok": true, "x": x, "y": y, "button": button, "double": double }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    pub fn drag(from_x: i32, from_y: i32, to_x: i32, to_y: i32) -> Value {
        let js = format!(
            r#"ObjC.import('CoreGraphics');
            const p0 = $.CGPointMake({from_x}, {from_y});
            const p1 = $.CGPointMake({to_x}, {to_y});
            $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent(null, $.kCGEventLeftMouseDown, p0, 0));
            for (let i = 1; i <= 10; i++) {{
                const t = i / 10;
                const pm = $.CGPointMake(Math.round({from_x} + ({to_x} - {from_x}) * t), Math.round({from_y} + ({to_y} - {from_y}) * t));
                $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent(null, $.kCGEventLeftMouseDragged, pm, 0));
            }}
            $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent(null, $.kCGEventLeftMouseUp, p1, 0));
            'ok';"#
        );
        match run_jxa(&js) {
            Ok(_) => json!({ "ok": true, "from": [from_x, from_y], "to": [to_x, to_y] }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    pub fn scroll(x: Option<i32>, y: Option<i32>, delta: i32) -> Value {
        if let (Some(px), Some(py)) = (x, y) {
            let _ = move_cursor(px, py);
        }
        let lines = (delta / 40).clamp(-60, 60);
        let js = format!(
            "ObjC.import('CoreGraphics'); const ev = $.CGEventCreateScrollWheelEvent(null, $.kCGScrollEventUnitLine, 1, {lines}); $.CGEventPost($.kCGHIDEventTap, ev); 'ok';"
        );
        match run_jxa(&js) {
            Ok(_) => json!({ "ok": true, "delta": delta }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    pub fn type_text(text: &str) -> Value {
        if text.is_empty() || text.chars().count() > 2000 {
            return json!({ "ok": false, "error": "invalid_text_length" });
        }
        let escaped = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
        let js = format!("Application('System Events').keystroke({escaped}); 'ok';");
        match run_jxa(&js) {
            Ok(_) => json!({ "ok": true, "typedChars": text.chars().count() }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    pub fn press_key_combo(combo: &str) -> Value {
        let parts: Vec<&str> = combo
            .split('+')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() || parts.len() > 4 {
            return json!({ "ok": false, "error": "invalid_key_combo" });
        }
        let mut mods = Vec::new();
        let mut main_key: Option<String> = None;
        for p in parts {
            let l = p.to_ascii_lowercase();
            match l.as_str() {
                "ctrl" | "control" => mods.push("'control down'"),
                "alt" | "option" | "menu" => mods.push("'option down'"),
                "shift" => mods.push("'shift down'"),
                "win" | "meta" | "super" | "cmd" | "command" => mods.push("'command down'"),
                _ => main_key = Some(l),
            }
        }
        let Some(k) = main_key else {
            return json!({ "ok": false, "error": "missing_primary_key" });
        };
        let mod_str = format!("{{ using: [{}] }}", mods.join(", "));
        let action = match k.as_str() {
            "enter" | "return" => format!("se.keyCode(36, {mod_str})"),
            "esc" | "escape" => format!("se.keyCode(53, {mod_str})"),
            "tab" => format!("se.keyCode(48, {mod_str})"),
            "space" => format!("se.keyCode(49, {mod_str})"),
            "backspace" | "bs" => format!("se.keyCode(51, {mod_str})"),
            "delete" | "del" => format!("se.keyCode(117, {mod_str})"),
            "left" | "arrowleft" => format!("se.keyCode(123, {mod_str})"),
            "right" | "arrowright" => format!("se.keyCode(124, {mod_str})"),
            "down" | "arrowdown" => format!("se.keyCode(125, {mod_str})"),
            "up" | "arrowup" => format!("se.keyCode(126, {mod_str})"),
            _ => {
                let q = serde_json::to_string(&k).unwrap_or_else(|_| "\"\"".into());
                format!("se.keystroke({q}, {mod_str})")
            }
        };
        let js = format!("const se = Application('System Events'); {action}; 'ok';");
        match run_jxa(&js) {
            Ok(_) => json!({ "ok": true, "key": combo }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    pub fn list_windows() -> Value {
        let js = r#"
            const se = Application('System Events');
            const procs = se.applicationProcesses.whose({ visible: true })();
            const out = [];
            for (const p of procs) {
                const appName = p.name();
                const fg = p.frontmost();
                let wins = [];
                try { wins = p.windows(); } catch (e) {}
                for (const w of wins) {
                    if (out.length >= 40) break;
                    try {
                        const title = (w.name() || appName).trim();
                        const pos = w.position();
                        const sz = w.size();
                        if (sz[0] >= 40 && sz[1] >= 40) {
                            out.push({
                                title: title.includes(appName) ? title : (appName + ' - ' + title),
                                app: appName,
                                x: pos[0],
                                y: pos[1],
                                width: sz[0],
                                height: sz[1],
                                minimized: false,
                                foreground: fg
                            });
                        }
                    } catch (e) {}
                }
            }
            JSON.stringify(out);
        "#;
        match run_jxa(js).and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()))
        {
            Ok(arr) => json!({ "ok": true, "windows": arr }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }

    pub fn focus_window(query: &str) -> Value {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return json!({ "ok": false, "error": "missing_title" });
        }
        let list = list_windows();
        let Some(found) = list["windows"].as_array().and_then(|arr| {
            arr.iter().find(|w| {
                w["title"]
                    .as_str()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&q)
            })
        }) else {
            return json!({ "ok": false, "error": "window_not_found" });
        };
        if let Some(app_name) = found["app"].as_str() {
            let app_json = serde_json::to_string(app_name).unwrap_or_else(|_| "\"\"".into());
            let _ = run_jxa(&format!("Application({app_json}).activate(); 'ok';"));
            thread::sleep(Duration::from_millis(140));
        }
        json!({
            "ok": true,
            "focused": found["title"],
            "x": found["x"],
            "y": found["y"],
            "width": found["width"],
            "height": found["height"]
        })
    }

    pub fn capture_window(query: &str, bring_front: bool) -> Value {
        let q = query.trim().to_ascii_lowercase();
        let list = list_windows();
        let found = list["windows"].as_array().and_then(|arr| {
            if q.is_empty() {
                arr.iter()
                    .find(|w| w["foreground"].as_bool() == Some(true))
                    .cloned()
            } else {
                arr.iter()
                    .find(|w| {
                        w["title"]
                            .as_str()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&q)
                    })
                    .cloned()
            }
        });
        let Some(win) = found else {
            return json!({ "ok": false, "error": "window_not_found" });
        };
        if bring_front {
            if let Some(app_name) = win["app"].as_str() {
                let app_json = serde_json::to_string(app_name).unwrap_or_else(|_| "\"\"".into());
                let _ = run_jxa(&format!("Application({app_json}).activate(); 'ok';"));
                thread::sleep(Duration::from_millis(160));
            }
        }
        let x = win["x"].as_i64().unwrap_or(0) as i32;
        let y = win["y"].as_i64().unwrap_or(0) as i32;
        let width = win["width"].as_i64().unwrap_or(800) as i32;
        let height = win["height"].as_i64().unwrap_or(600) as i32;
        match crate::capture::capture_rect_png_data_url(x, y, width, height, 1920) {
            Ok((img_w, img_h, data_url)) => json!({
                "ok": true,
                "title": win["title"],
                "window_rect": { "x": x, "y": y, "width": width, "height": height },
                "width": img_w,
                "height": img_h,
                "image_data_url": data_url
            }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use serde_json::{json, Value};
    use std::{fs, process::Command, thread, time::Duration};

    pub fn foreground_process_name() -> Option<String> {
        let out = Command::new("xdotool")
            .args(["getactivewindow", "getwindowpid"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let pid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if pid.is_empty() {
            return None;
        }
        if let Ok(exe) = fs::read_link(format!("/proc/{pid}/exe")) {
            return Some(exe.to_string_lossy().into_owned());
        }
        fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .map(|s| s.trim().to_owned())
    }

    pub fn move_cursor(x: i32, y: i32) -> Value {
        let ok = Command::new("xdotool")
            .args(["mousemove", &x.to_string(), &y.to_string()])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            json!({ "ok": true, "x": x, "y": y })
        } else {
            json!({ "ok": false, "error": "xdotool_mousemove_failed" })
        }
    }

    pub fn click(x: i32, y: i32, button: &str, double: bool) -> Value {
        let btn = match button {
            "right" => "3",
            "middle" => "2",
            _ => "1",
        };
        let repeat = if double { "2" } else { "1" };
        let ok = Command::new("xdotool")
            .args([
                "mousemove",
                &x.to_string(),
                &y.to_string(),
                "click",
                "--repeat",
                repeat,
                btn,
            ])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            json!({ "ok": true, "x": x, "y": y, "button": button, "double": double })
        } else {
            json!({ "ok": false, "error": "xdotool_click_failed" })
        }
    }

    pub fn drag(from_x: i32, from_y: i32, to_x: i32, to_y: i32) -> Value {
        let ok = Command::new("xdotool")
            .args([
                "mousemove",
                &from_x.to_string(),
                &from_y.to_string(),
                "mousedown",
                "1",
                "mousemove",
                &to_x.to_string(),
                &to_y.to_string(),
                "mouseup",
                "1",
            ])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            json!({ "ok": true, "from": [from_x, from_y], "to": [to_x, to_y] })
        } else {
            json!({ "ok": false, "error": "xdotool_drag_failed" })
        }
    }

    pub fn scroll(x: Option<i32>, y: Option<i32>, delta: i32) -> Value {
        if let (Some(px), Some(py)) = (x, y) {
            let _ = move_cursor(px, py);
        }
        let btn = if delta >= 0 { "4" } else { "5" };
        let steps = ((delta.abs() / 120).clamp(1, 20)).to_string();
        let ok = Command::new("xdotool")
            .args(["click", "--repeat", &steps, btn])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            json!({ "ok": true, "delta": delta })
        } else {
            json!({ "ok": false, "error": "xdotool_scroll_failed" })
        }
    }

    pub fn type_text(text: &str) -> Value {
        if text.is_empty() || text.chars().count() > 2000 {
            return json!({ "ok": false, "error": "invalid_text_length" });
        }
        let ok = Command::new("xdotool")
            .args(["type", "--clearmodifiers", "--delay", "12", "--", text])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            json!({ "ok": true, "typedChars": text.chars().count() })
        } else {
            json!({ "ok": false, "error": "xdotool_type_failed" })
        }
    }

    pub fn press_key_combo(combo: &str) -> Value {
        let mapped: Vec<String> = combo
            .split('+')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| match p.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => "ctrl".into(),
                "alt" | "menu" => "alt".into(),
                "shift" => "shift".into(),
                "win" | "meta" | "super" => "super".into(),
                "enter" | "return" => "Return".into(),
                "esc" | "escape" => "Escape".into(),
                "tab" => "Tab".into(),
                "space" => "space".into(),
                "backspace" | "bs" => "BackSpace".into(),
                "delete" | "del" => "Delete".into(),
                "left" | "arrowleft" => "Left".into(),
                "right" | "arrowright" => "Right".into(),
                "up" | "arrowup" => "Up".into(),
                "down" | "arrowdown" => "Down".into(),
                "pageup" | "pgup" => "Page_Up".into(),
                "pagedown" | "pgdn" => "Page_Down".into(),
                "home" => "Home".into(),
                "end" => "End".into(),
                other => other.to_owned(),
            })
            .collect();
        if mapped.is_empty() {
            return json!({ "ok": false, "error": "invalid_key_combo" });
        }
        let seq = mapped.join("+");
        let ok = Command::new("xdotool")
            .args(["key", "--clearmodifiers", &seq])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            json!({ "ok": true, "key": combo })
        } else {
            json!({ "ok": false, "error": "xdotool_key_failed" })
        }
    }

    pub fn list_windows() -> Value {
        let active_id = Command::new("xdotool")
            .arg("getactivewindow")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default();
        let Ok(search) = Command::new("xdotool")
            .args(["search", "--onlyvisible", "--name", "."])
            .output()
        else {
            return json!({ "ok": true, "windows": [] });
        };
        let mut items = Vec::new();
        for wid in String::from_utf8_lossy(&search.stdout).lines().take(40) {
            let wid = wid.trim();
            if wid.is_empty() {
                continue;
            }
            let title = Command::new("xdotool")
                .args(["getwindowname", wid])
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let geom = Command::new("xdotool")
                .args(["getwindowgeometry", "--shell", wid])
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let mut x = 0i32;
            let mut y = 0i32;
            let mut w = 0i32;
            let mut h = 0i32;
            for line in geom.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    match k.trim() {
                        "X" => x = v.trim().parse().unwrap_or(0),
                        "Y" => y = v.trim().parse().unwrap_or(0),
                        "WIDTH" => w = v.trim().parse().unwrap_or(0),
                        "HEIGHT" => h = v.trim().parse().unwrap_or(0),
                        _ => {}
                    }
                }
            }
            if w >= 40 && h >= 40 {
                items.push(json!({
                    "id": wid,
                    "title": title,
                    "x": x,
                    "y": y,
                    "width": w,
                    "height": h,
                    "minimized": false,
                    "foreground": wid == active_id,
                }));
            }
        }
        json!({ "ok": true, "windows": items })
    }

    pub fn focus_window(query: &str) -> Value {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return json!({ "ok": false, "error": "missing_title" });
        }
        let list = list_windows();
        let Some(found) = list["windows"].as_array().and_then(|arr| {
            arr.iter().find(|w| {
                w["title"]
                    .as_str()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&q)
            })
        }) else {
            return json!({ "ok": false, "error": "window_not_found" });
        };
        if let Some(wid) = found["id"].as_str() {
            let _ = Command::new("xdotool").args(["windowactivate", wid]).status();
            thread::sleep(Duration::from_millis(120));
        }
        json!({
            "ok": true,
            "focused": found["title"],
            "x": found["x"],
            "y": found["y"],
            "width": found["width"],
            "height": found["height"]
        })
    }

    pub fn capture_window(query: &str, bring_front: bool) -> Value {
        let q = query.trim().to_ascii_lowercase();
        let list = list_windows();
        let found = list["windows"].as_array().and_then(|arr| {
            if q.is_empty() {
                arr.iter()
                    .find(|w| w["foreground"].as_bool() == Some(true))
                    .cloned()
            } else {
                arr.iter()
                    .find(|w| {
                        w["title"]
                            .as_str()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&q)
                    })
                    .cloned()
            }
        });
        let Some(win) = found else {
            return json!({ "ok": false, "error": "window_not_found" });
        };
        if bring_front {
            if let Some(wid) = win["id"].as_str() {
                let _ = Command::new("xdotool").args(["windowactivate", wid]).status();
                thread::sleep(Duration::from_millis(160));
            }
        }
        let x = win["x"].as_i64().unwrap_or(0) as i32;
        let y = win["y"].as_i64().unwrap_or(0) as i32;
        let width = win["width"].as_i64().unwrap_or(800) as i32;
        let height = win["height"].as_i64().unwrap_or(600) as i32;
        match crate::capture::capture_rect_png_data_url(x, y, width, height, 1920) {
            Ok((img_w, img_h, data_url)) => json!({
                "ok": true,
                "title": win["title"],
                "window_rect": { "x": x, "y": y, "width": width, "height": height },
                "width": img_w,
                "height": img_h,
                "image_data_url": data_url
            }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    }
}

#[cfg(windows)]
pub use platform::foreground_bounds;
pub use platform::{
    capture_window, click, drag, focus_window, list_windows, move_cursor, press_key_combo, scroll,
    type_text,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_vk_handles_modifiers_letters_digits_and_function_keys() {
        assert_eq!(parse_vk("Ctrl"), Some(0x11));
        assert_eq!(parse_vk("alt"), Some(0x12));
        assert_eq!(parse_vk("c"), Some(b'C' as u16));
        assert_eq!(parse_vk("5"), Some(b'5' as u16));
        assert_eq!(parse_vk("F4"), Some(0x73));
        assert_eq!(parse_vk("Enter"), Some(0x0D));
        assert_eq!(parse_vk("unknown_key"), None);
    }

    #[test]
    fn terminal_guardrail_recognizes_shells_and_run_box() {
        assert!(is_terminal_binary("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"));
        assert!(is_terminal_binary("C:\\Program Files\\PowerShell\\7\\pwsh.exe"));
        assert!(is_terminal_binary("WindowsTerminal.exe"));
        assert!(is_terminal_binary("/usr/bin/alacritty"));
        assert!(is_terminal_binary("iTerm2.app"));
        assert!(is_terminal_binary("gnome-terminal-server"));
        assert!(!is_terminal_binary("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"));
        assert!(!is_terminal_binary("Aka.exe"));

        assert!(opens_run_box("Win+R"));
        assert!(opens_run_box("meta + r"));
        assert!(opens_run_box("Super+R"));
        assert!(!opens_run_box("Ctrl+R"));
        assert!(!opens_run_box("Win+Shift+R"));
        assert!(!opens_run_box("Enter"));
    }
}
