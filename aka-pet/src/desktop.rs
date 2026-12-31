//! Transparent desktop window hit-test lease, drag velocity sampling, spatial zone snapshot,
//! and cross-platform user activity (idle/return + active external foreground window) sensing.
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU32, Ordering},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{PhysicalPosition, WebviewWindow as Window};
#[cfg(target_os = "windows")]
use webview2_com::{Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler};

#[cfg(target_os = "windows")]
#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct LastInputInfo {
    cb_size: u32,
    dw_time: u32,
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn GetCursorPos(pt: *mut Point) -> i32;
    fn ScreenToClient(hwnd: isize, pt: *mut Point) -> i32;
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
    fn GetForegroundWindow() -> *mut std::ffi::c_void;
    fn GetWindowTextLengthW(hwnd: *mut std::ffi::c_void) -> i32;
    fn GetWindowTextW(hwnd: *mut std::ffi::c_void, lp_string: *mut u16, n_max_count: i32) -> i32;
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn GetTickCount() -> u32;
}

struct UserActivity {
    peak_idle_secs: u64,
    last_return: Option<(u64, Instant)>,
    last_external_window: Option<(String, Instant)>,
    #[cfg(not(target_os = "windows"))]
    cached_poll: Option<(u64, Option<String>, Instant)>,
}

static USER_ACTIVITY: Mutex<UserActivity> = Mutex::new(UserActivity {
    peak_idle_secs: 0,
    last_return: None,
    last_external_window: None,
    #[cfg(not(target_os = "windows"))]
    cached_poll: None,
});

#[cfg(target_os = "windows")]
fn read_foreground_title() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return None;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize])
            .trim()
            .to_owned();
        if title.is_empty() {
            None
        } else {
            Some(title.chars().take(120).collect())
        }
    }
}

#[cfg(target_os = "macos")]
fn read_foreground_title_uncached() -> Option<String> {
    let out = std::process::Command::new("osascript")
        .args([
            "-e",
            r#"tell application "System Events"
                set fp to first application process whose frontmost is true
                set appName to name of fp
                try
                    set winName to name of front window of fp
                    if winName is not "" then return appName & " - " & winName
                end try
                return appName
            end tell"#,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!s.is_empty()).then(|| s.chars().take(120).collect())
}

#[cfg(target_os = "linux")]
fn read_foreground_title_uncached() -> Option<String> {
    let out = std::process::Command::new("xdotool")
        .args(["getactivewindow", "getwindowname"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!s.is_empty()).then(|| s.chars().take(120).collect())
}

#[cfg(not(target_os = "windows"))]
fn read_foreground_title() -> Option<String> {
    if let Ok(st) = USER_ACTIVITY.lock() {
        if let Some((_, ref title, at)) = st.cached_poll {
            if at.elapsed() < Duration::from_secs(3) {
                return title.clone();
            }
        }
    }
    let idle = user_idle_seconds_uncached();
    let title = read_foreground_title_uncached();
    if let Ok(mut st) = USER_ACTIVITY.lock() {
        st.cached_poll = Some((idle, title.clone(), Instant::now()));
    }
    title
}

fn is_self_window_title(title: &str) -> bool {
    let t = title.trim();
    t.eq_ignore_ascii_case("Aka")
        || t.eq_ignore_ascii_case("Aka")
        || t.starts_with("Aka ")
        || t.starts_with("Aka ")
}

#[cfg(target_os = "windows")]
pub fn last_input_tick() -> Option<u32> {
    let mut info = LastInputInfo { cb_size: std::mem::size_of::<LastInputInfo>() as u32, dw_time: 0 };
    (unsafe { GetLastInputInfo(&mut info) } != 0).then_some(info.dw_time)
}

#[cfg(not(target_os = "windows"))]
pub fn last_input_tick() -> Option<u32> { Some(0) }

// Only elapsed time leaves this process.
#[cfg(target_os = "windows")]
pub fn window_switch_age() -> Option<u64> {
    use std::{sync::Mutex, time::Instant};
    static LAST: Mutex<(usize, Option<Instant>)> = Mutex::new((0, None));
    let window = unsafe { GetForegroundWindow() } as usize;
    if window == 0 { return None; }
    let mut last = LAST.lock().ok()?;
    if last.0 != 0 && last.0 != window { last.1 = Some(Instant::now()); }
    last.0 = window;
    last.1.map(|t| t.elapsed().as_secs())
}

#[cfg(target_os = "windows")]
pub fn user_idle_seconds() -> u64 {
    let mut info = LastInputInfo {
        cb_size: std::mem::size_of::<LastInputInfo>() as u32,
        dw_time: 0,
    };
    let ok = unsafe { GetLastInputInfo(&mut info) != 0 };
    if !ok {
        return 0;
    }
    let now = unsafe { GetTickCount() };
    (now.wrapping_sub(info.dw_time) / 1000) as u64
}

#[cfg(target_os = "macos")]
fn user_idle_seconds_uncached() -> u64 {
    let Ok(out) = std::process::Command::new("ioreg")
        .args(["-c", "IOHIDSystem", "-d", "4"])
        .output()
    else {
        return 0;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if let Some((_, rhs)) = line.split_once("\"HIDIdleTime\"") {
            let digits: String = rhs.chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(ns) = digits.parse::<u64>() {
                return ns / 1_000_000_000;
            }
        }
    }
    0
}

#[cfg(target_os = "linux")]
fn user_idle_seconds_uncached() -> u64 {
    let Ok(out) = std::process::Command::new("xprintidle").output() else {
        return 0;
    };
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<u64>()
        .map(|ms| ms / 1000)
        .unwrap_or(0)
}

#[cfg(not(target_os = "windows"))]
pub fn user_idle_seconds() -> u64 {
    if let Ok(st) = USER_ACTIVITY.lock() {
        if let Some((idle, _, at)) = st.cached_poll {
            if at.elapsed() < Duration::from_secs(3) {
                return idle;
            }
        }
    }
    let idle = user_idle_seconds_uncached();
    let title = read_foreground_title_uncached();
    if let Ok(mut st) = USER_ACTIVITY.lock() {
        st.cached_poll = Some((idle, title, Instant::now()));
    }
    idle
}

/// Samples current mouse/keyboard idle time and tracks the active foreground window
/// (remembering the last non-pet window so chatting in Settings still knows what the user was viewing).
pub fn sample_user_activity() -> u64 {
    let idle = user_idle_seconds();
    let fg = read_foreground_title();
    if let Ok(mut st) = USER_ACTIVITY.lock() {
        if idle >= 10 {
            if idle > st.peak_idle_secs {
                st.peak_idle_secs = idle;
            }
        } else {
            if st.peak_idle_secs >= 180 {
                st.last_return = Some((st.peak_idle_secs, Instant::now()));
            }
            st.peak_idle_secs = 0;
        }
        if let Some(title) = fg {
            if !is_self_window_title(&title) {
                st.last_external_window = Some((title, Instant::now()));
            }
        }
    }
    idle
}

/// Returns the user's current foreground window title (falling back to the last external window
/// viewed within 10 minutes when the pet or its Settings panel is currently focused).
pub fn foreground_window_summary() -> Option<String> {
    let _ = sample_user_activity();
    if let Some(title) = read_foreground_title() {
        if !is_self_window_title(&title) {
            return Some(title);
        }
    }
    if let Ok(st) = USER_ACTIVITY.lock() {
        if let Some((title, at)) = &st.last_external_window {
            if at.elapsed().as_secs() <= 600 {
                return Some(title.clone());
            }
        }
    }
    None
}

/// Human-readable summary of user mouse/keyboard idle or recent return state.
pub fn user_activity_summary() -> String {
    let idle = sample_user_activity();
    if let Ok(st) = USER_ACTIVITY.lock() {
        if idle < 15 {
            if let Some((away_secs, at)) = st.last_return {
                let ago = at.elapsed().as_secs();
                if ago <= 180 {
                    let mins = (away_secs / 60).max(1);
                    return format!("离开约 {mins} 分钟后刚刚回来（{ago}秒前重新动了键鼠）");
                }
            }
        }
    }
    if idle >= 60 {
        format!("已静置 {} 分钟", idle / 60)
    } else if idle >= 10 {
        format!("已静置 {idle} 秒")
    } else {
        "活跃（刚刚动过）".into()
    }
}

#[cfg(target_os = "windows")]
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *const std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
    fn DwmGetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *mut std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

/// Enable crisp Windows 11 DWM rounded corners with no system white border line (no-op on macOS/Linux).
pub fn apply_rounded_window(win: &Window) {
    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = win.hwnd() {
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        const DWMWCP_ROUND: u32 = 2;
        const DWMWA_BORDER_COLOR: u32 = 34;
        const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd.0 as isize,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&DWMWCP_ROUND as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd.0 as isize,
                DWMWA_BORDER_COLOR,
                (&DWMWA_COLOR_NONE as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = win;
}

/// Start native 8-direction borderless window resize dragging on Windows.
pub fn start_resize_window(win: &Window, direction: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        extern "system" {
            fn ReleaseCapture() -> i32;
            fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
        }
        const WM_SYSCOMMAND: u32 = 0x0112;
        const SC_SIZE: usize = 0xF000;
        let wmsz: usize = match direction {
            "w" => 1,  // WMSZ_LEFT
            "e" => 2,  // WMSZ_RIGHT
            "n" => 3,  // WMSZ_TOP
            "nw" => 4, // WMSZ_TOPLEFT
            "ne" => 5, // WMSZ_TOPRIGHT
            "s" => 6,  // WMSZ_BOTTOM
            "sw" => 7, // WMSZ_BOTTOMLEFT
            "se" => 8, // WMSZ_BOTTOMRIGHT
            _ => return Err("invalid_resize_direction".into()),
        };
        let hwnd = win.hwnd().map_err(|_| "hwnd_unavailable".to_owned())?;
        unsafe {
            ReleaseCapture();
            if PostMessageW(hwnd.0 as isize, WM_SYSCOMMAND, SC_SIZE + wmsz, 0) == 0 {
                return Err("resize_post_failed".into());
            }
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (win, direction);
        Err("resize_unsupported".into())
    }
}

static LEASE: Mutex<Option<Instant>> = Mutex::new(None);
static DRAG_SAMPLES: Mutex<Option<VecDeque<(Instant, i32, i32)>>> = Mutex::new(None);
static PET_SCALE: AtomicU32 = AtomicU32::new(100);
const TTL: Duration = Duration::from_millis(700);

pub fn set_pet_scale(scale: u32) {
    PET_SCALE.store(scale.clamp(40, 150), Ordering::Relaxed);
}

fn visible_padding(win_w: u32, win_h: u32) -> (i32, i32) {
    let pet_scale = PET_SCALE.load(Ordering::Relaxed) as f64 / 100.0;
    let dpi_x = win_w as f64 / 380.0;
    let dpi_y = win_h as f64 / 432.0;
    let visible_w = (136.0 * pet_scale * dpi_x).min(win_w as f64);
    let visible_h = (250.0 * pet_scale * dpi_y).min(win_h as f64);
    let pad_x = ((win_w as f64 - visible_w) * 0.5).max(0.0).round() as i32;
    let pad_top = (win_h as f64 - visible_h).max(0.0).round() as i32;
    (pad_x, pad_top)
}

fn constrain_range(point: i32, anchor: i32, min: i32, max: i32) -> i32 {
    if min <= max {
        (point - anchor).clamp(min, max)
    } else {
        min
    }
}

#[allow(dead_code)]
fn constrain(point: i32, anchor: i32, origin: i32, span: u32, size: u32) -> i32 {
    (point - anchor).clamp(origin, origin + span.saturating_sub(size) as i32)
}

fn push_drag_sample(x: i32, y: i32) -> (f64, f64) {
    let now = Instant::now();
    let mut guard = DRAG_SAMPLES.lock().unwrap();
    let q = guard.get_or_insert_with(VecDeque::new);
    q.push_back((now, x, y));
    while q.len() > 8 {
        q.pop_front();
    }
    while let Some((t, _, _)) = q.front() {
        if now.duration_since(*t) > Duration::from_millis(110) && q.len() > 2 {
            q.pop_front();
        } else {
            break;
        }
    }
    let vec: Vec<_> = q.iter().copied().collect();
    compute_release_velocity(&vec)
}

pub fn compute_release_velocity(samples: &[(Instant, i32, i32)]) -> (f64, f64) {
    if samples.len() < 2 {
        return (0.0, 0.0);
    }
    let (t0, x0, y0) = samples[0];
    let (t1, x1, y1) = samples[samples.len() - 1];
    let dt = t1.duration_since(t0).as_secs_f64();
    if dt < 0.008 || dt > 0.25 {
        return (0.0, 0.0);
    }
    let vx = ((x1 - x0) as f64 / dt).clamp(-2800.0, 2800.0);
    let vy = ((y1 - y0) as f64 / dt).clamp(-2800.0, 2800.0);
    (vx, vy)
}

#[tauri::command]
pub fn take_release_velocity() -> (f64, f64) {
    let mut guard = DRAG_SAMPLES.lock().unwrap();
    let Some(q) = guard.as_mut() else {
        return (0.0, 0.0);
    };
    let vec: Vec<_> = q.drain(..).collect();
    compute_release_velocity(&vec)
}

pub fn describe_zone(rx: f64, ry: f64, altitude: i32) -> String {
    let horiz = if rx < 0.16 {
        "最左侧"
    } else if rx < 0.38 {
        "偏左"
    } else if rx <= 0.62 {
        "正中央"
    } else if rx <= 0.84 {
        "偏右"
    } else {
        "最右侧"
    };
    if altitude <= 6 {
        format!("任务栏{horiz}")
    } else {
        let vert = if ry < 0.34 {
            "上方半空"
        } else if ry < 0.68 {
            "中部半空"
        } else {
            "下方半空"
        };
        format!("屏幕{horiz}{vert}")
    }
}

pub fn spatial_snapshot(window: &Window) -> Result<Value, String> {
    let pos = window.outer_position().map_err(|_| "pos")?;
    let size = window.outer_size().map_err(|_| "size")?;
    let cx = pos.x + (size.width / 2) as i32;
    let cy = pos.y + (size.height / 2) as i32;
    let monitor = window
        .monitor_from_point(cx as f64, cy as f64)
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
        .ok_or_else(|| "monitor".to_owned())?;
    let b = monitor.work_area();
    let (pad_x, pad_top) = visible_padding(size.width, size.height);
    let rail_y = b.position.y + b.size.height.saturating_sub(size.height) as i32;
    let min_x = b.position.x - pad_x;
    let max_x = b.position.x + b.size.width as i32 - size.width as i32 + pad_x;
    let min_y = b.position.y - pad_top;
    let foot_x = pos.x + (size.width / 2) as i32;
    let foot_y = pos.y + size.height as i32;
    let altitude = (rail_y - pos.y).max(0);
    let rx = if b.size.width > 0 {
        ((foot_x - b.position.x) as f64 / b.size.width as f64).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let ry = if b.size.height > 0 {
        ((foot_y - b.position.y) as f64 / b.size.height as f64).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let zone_label = describe_zone(rx, ry, altitude);
    Ok(json!({
        "winX": pos.x,
        "winY": pos.y,
        "winW": size.width,
        "winH": size.height,
        "workX": b.position.x,
        "workY": min_y,
        "workTop": b.position.y,
        "screen": [monitor.position().x,monitor.position().y,monitor.size().width,monitor.size().height],
        "workW": b.size.width,
        "workH": b.size.height,
        "minX": min_x,
        "maxX": max_x,
        "railY": rail_y,
        "footX": foot_x,
        "footY": foot_y,
        "altitude": altitude,
        "rx": (rx * 1000.0).round() / 1000.0,
        "ry": (ry * 1000.0).round() / 1000.0,
        "zoneLabel": zone_label,
    }))
}

#[tauri::command]
pub fn get_spatial_state(window: Window) -> Result<Value, String> {
    spatial_snapshot(&window)
}

pub fn ensure_on_screen(window: &Window) {
    let Ok(pos) = window.outer_position() else { return };
    let Ok(size) = window.outer_size() else { return };
    let cx = pos.x + (size.width / 2) as i32;
    let cy = pos.y + (size.height / 2) as i32;
    let Some(monitor) = window
        .monitor_from_point(cx as f64, cy as f64)
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
    else {
        return;
    };
    let b = monitor.work_area();
    let (pad_x, pad_top) = visible_padding(size.width, size.height);
    let min_x = b.position.x - pad_x;
    let max_x = b.position.x + b.size.width as i32 - size.width as i32 + pad_x;
    let min_y = b.position.y - pad_top;
    let max_y = b.position.y + b.size.height as i32 - size.height as i32;
    let nx = if min_x <= max_x { pos.x.clamp(min_x, max_x) } else { min_x };
    let ny = if min_y <= max_y { pos.y.clamp(min_y, max_y) } else { min_y };
    if nx != pos.x || ny != pos.y {
        let _ = window.set_position(PhysicalPosition::new(nx, ny));
    }
}

#[tauri::command]
pub fn move_window(window: Window, x: i32, y: i32) -> Result<(), String> {
    let pos = PhysicalPosition::new(x, y);
    if window.outer_position().ok() != Some(pos) {
        window.set_position(pos).map_err(|_| "move")?;
    }
    Ok(())
}

#[tauri::command]
pub fn pointer(
    window: Window,
    grab: Option<[f64; 2]>,
    interactive: bool,
    scale: f64,
) -> Result<(f64, f64, bool, f64, f64), String> {
    if !(0.4..=8.).contains(&scale) {
        return Err("scale".into());
    }
    let _ = sample_user_activity();

    #[cfg(target_os = "windows")]
    let (screen_x, screen_y, held) = {
        let mut p = Point { x: 0, y: 0 };
        if unsafe { GetCursorPos(&mut p) } == 0 {
            return Ok((-1., -1., false, 0., 0.));
        }
        let is_held = grab.is_some() && unsafe { GetAsyncKeyState(1) } < 0;
        (p.x, p.y, is_held)
    };

    #[cfg(not(target_os = "windows"))]
    let (screen_x, screen_y, held) = {
        let Ok(cur) = window.cursor_position() else {
            return Ok((-1., -1., false, 0., 0.));
        };
        (cur.x.round() as i32, cur.y.round() as i32, grab.is_some())
    };

    let mut drag_vel = (0.0, 0.0);
    if let Some([x, y]) = grab.filter(|_| held) {
        let screen = window
            .monitor_from_point(screen_x as f64, screen_y as f64)
            .ok()
            .flatten()
            .or_else(|| window.primary_monitor().ok().flatten());
        if let Some(screen) = screen {
            let b = screen.work_area();
            let size = window.outer_size().map_err(|_| "size")?;
            let (pad_x, pad_top) = visible_padding(size.width, size.height);
            let min_x = b.position.x - pad_x;
            let max_x = b.position.x + b.size.width as i32 - size.width as i32 + pad_x;
            let min_y = b.position.y - pad_top;
            let max_y = b.position.y + b.size.height as i32 - size.height as i32;
            let pos = PhysicalPosition::new(
                constrain_range(screen_x, (x * scale).round() as i32, min_x, max_x),
                constrain_range(screen_y, (y * scale).round() as i32, min_y, max_y),
            );
            if window.outer_position().ok() != Some(pos) {
                window.set_position(pos).map_err(|_| "move")?;
            }
            drag_vel = push_drag_sample(pos.x, pos.y);
        }
    }

    #[cfg(target_os = "windows")]
    let (client_x, client_y) = {
        let handle = window.hwnd().map_err(|_| "window")?.0 as isize;
        let mut p = Point {
            x: screen_x,
            y: screen_y,
        };
        if unsafe { ScreenToClient(handle, &mut p) } == 0 {
            return Err("cursor".into());
        }
        (p.x as f64, p.y as f64)
    };

    #[cfg(not(target_os = "windows"))]
    let (client_x, client_y) = {
        let pos = window.outer_position().map_err(|_| "pos")?;
        ((screen_x - pos.x) as f64, (screen_y - pos.y) as f64)
    };

    let mut lease = LEASE.lock().unwrap();
    if interactive != lease.is_some() {
        window
            .set_ignore_cursor_events(!interactive)
            .map_err(|_| "input")?;
    }
    *lease = interactive.then(Instant::now);
    Ok((
        client_x / scale,
        client_y / scale,
        held,
        drag_vel.0,
        drag_vel.1,
    ))
}

pub fn attach(win: &Window) -> tauri::Result<()> {
    win.set_ignore_cursor_events(true)?;
    let w = win.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(160));
        let release = {
            let mut lease = LEASE.lock().unwrap();
            if lease.is_some_and(|t| t.elapsed() > TTL) {
                *lease = None;
                true
            } else {
                false
            }
        };
        if release && w.set_ignore_cursor_events(true).is_err() {
            break;
        }
    });
    #[cfg(target_os = "windows")]
    win.with_webview(|view| unsafe {
        let webview = view.controller().CoreWebView2().unwrap();
        let failures = std::cell::Cell::new(0);
        let handler = ProcessFailedEventHandler::create(Box::new(move |sender, args| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            if let Some(args) = args {
                args.ProcessFailedKind(&mut kind)?;
            }
            if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED && failures.get() < 3
            {
                failures.set(failures.get() + 1);
                if let Some(sender) = sender {
                    sender.Reload()?;
                }
            }
            Ok(())
        }));
        let mut token = 0;
        webview.add_ProcessFailed(&handler, &mut token).unwrap();
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_preserves_anchor_and_stays_inside_the_work_area() {
        assert_eq!(constrain(109, 90, 0, 1920, 470), 19);
        assert_eq!(constrain(-1900, 190, -1920, 1920, 470), -1920);
        assert_eq!(constrain(1900, 25, 0, 1920, 470), 1450);
        assert_eq!(constrain(10, 20, 0, 200, 470), 0);
    }

    #[test]
    fn zone_description_distinguishes_taskbar_and_air() {
        assert_eq!(describe_zone(0.88, 1.0, 0), "任务栏最右侧");
        assert_eq!(describe_zone(0.50, 1.0, 2), "任务栏正中央");
        assert_eq!(describe_zone(0.10, 0.2, 420), "屏幕最左侧上方半空");
    }
}


#[tauri::command]
pub fn avoidance_area(window:Window)->Result<Value,String>{
    let mut state=spatial_snapshot(&window)?;
    state["idleSeconds"]=json!(user_idle_seconds());
    #[cfg(windows)] unsafe {
        use std::ffi::c_void;
        #[repr(C)]
        #[derive(Default)]
        struct Gui { size:u32,flags:u32,active:isize,focus:isize,capture:isize,menu:isize,moving:isize,caret:isize,rect:[i32;4] }
        #[repr(C)]
        #[derive(Default)]
        struct Info { size:u32,rect:[i32;4],client:[i32;4],style:u32,ex:u32,status:u32,x:u32,y:u32,atom:u16,ver:u16 }
        #[link(name="user32")]
        extern "system"{
            fn GetGUIThreadInfo(id:u32,info:*mut Gui)->i32;
            fn GetWindowInfo(hwnd:*mut c_void,info:*mut Info)->i32;
            fn IsZoomed(hwnd:*mut c_void)->i32;
            fn ClientToScreen(hwnd:isize,pt:*mut Point)->i32;
            fn GetClassNameW(hwnd:*mut c_void,text:*mut u16,n:i32)->i32;
            fn GetWindowThreadProcessId(hwnd:*mut c_void,pid:*mut u32)->u32;
        }
        let fg=GetForegroundWindow();
        let mut pid=0;
        let tid=GetWindowThreadProcessId(fg,&mut pid);
        let mut name=[0u16;64];
        let len=GetClassNameW(fg,name.as_mut_ptr(),64);
        let class=String::from_utf16_lossy(&name[..len.max(0) as usize]);
        if tid==0 || pid==std::process::id() || matches!(class.as_str(),"Progman"|"WorkerW"|"Shell_TrayWnd"|"Shell_SecondaryTrayWnd"){return Ok(state)}
        let mut rect = [0i32; 4];
        let has_dwm = DwmGetWindowAttribute(
            fg as isize,
            9, // DWMWA_EXTENDED_FRAME_BOUNDS: excludes invisible Win11 shadow borders
            rect.as_mut_ptr() as *mut c_void,
            std::mem::size_of::<[i32; 4]>() as u32,
        ) == 0;
        let has_rect = if has_dwm {
            true
        } else {
            let mut info=Info{size:std::mem::size_of::<Info>() as u32,..Default::default()};
            if GetWindowInfo(fg,&mut info)!=0 { rect = info.rect; true } else { false }
        };
        if has_rect {
            // Regular maximized windows (WS_MAXIMIZE) must not trigger fullscreen hide.
            if IsZoomed(fg) != 0 {
                if let (Some(wy), Some(wh)) = (state["workTop"].as_i64(), state["workH"].as_i64()) {
                    let work_bottom = (wy + wh) as i32;
                    if rect[3] > work_bottom {
                        rect[3] = work_bottom;
                    }
                }
            }
            state["foreground"]=json!(rect);
        }
        let mut gui=Gui{size:std::mem::size_of::<Gui>() as u32,..Default::default()};
        if GetGUIThreadInfo(tid,&mut gui)!=0 && gui.caret!=0 {
            let mut p=Point{x:gui.rect[0],y:gui.rect[1]};
            if ClientToScreen(gui.caret,&mut p)!=0{state["caret"]=json!([p.x,p.y]);}
        }
        let mut p=Point{x:0,y:0};
        if GetCursorPos(&mut p)!=0 {state["cursor"]=json!([p.x,p.y]);}
    }
    Ok(state)
}
