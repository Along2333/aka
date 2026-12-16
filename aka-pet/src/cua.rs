//! Native Windows Computer Use (CUA) actions via Win32 User32 (`SendInput`, `EnumWindows`,
//! `SetForegroundWindow`) plus zoomed screen region capture.
use serde_json::{json, Value};
use std::{
    ffi::c_void,
    mem,
    thread,
    time::Duration,
};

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

const SW_RESTORE: i32 = 9;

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
    }
    json!({ "ok": true, "x": x, "y": y })
}

pub fn click(x: i32, y: i32, button: &str, double: bool) -> Value {
    unsafe {
        SetCursorPos(x, y);
    }
    thread::sleep(Duration::from_millis(25));
    let (down, up) = match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };
    send_inputs(&[mouse_event(down, 0), mouse_event(up, 0)]);
    if double {
        thread::sleep(Duration::from_millis(55));
        send_inputs(&[mouse_event(down, 0), mouse_event(up, 0)]);
    }
    json!({ "ok": true, "x": x, "y": y, "button": button, "double": double })
}

pub fn drag(from_x: i32, from_y: i32, to_x: i32, to_y: i32) -> Value {
    unsafe {
        SetCursorPos(from_x, from_y);
    }
    thread::sleep(Duration::from_millis(30));
    send_inputs(&[mouse_event(MOUSEEVENTF_LEFTDOWN, 0)]);
    let steps = 12;
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let cx = (from_x as f64 + (to_x - from_x) as f64 * t).round() as i32;
        let cy = (from_y as f64 + (to_y - from_y) as f64 * t).round() as i32;
        unsafe {
            SetCursorPos(cx, cy);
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
        }
        thread::sleep(Duration::from_millis(20));
    }
    // Positive delta scrolls up, negative scrolls down (120 per wheel detent)
    let clamped = delta.clamp(-2400, 2400);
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
        send_inputs(chunk);
        thread::sleep(Duration::from_millis(6));
    }
    json!({ "ok": true, "typedChars": text.chars().count() })
}

pub fn parse_vk(token: &str) -> Option<u16> {
    let t = token.trim().to_ascii_lowercase();
    match t.as_str() {
        "ctrl" | "control" => Some(0x11),
        "alt" | "menu" => Some(0x12),
        "shift" => Some(0x10),
        "win" | "meta" | "super" => Some(0x5B),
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

pub fn press_key_combo(combo: &str) -> Value {
    let parts: Vec<&str> = combo.split('+').map(str::trim).filter(|s| !s.is_empty()).collect();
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
        let title = String::from_utf16_lossy(&buf[..copied as usize]).trim().to_owned();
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
}
