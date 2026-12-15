//! WebView2 cannot receive pointer movement while the transparent window passes clicks through.
//! The renderer hit-tests the actual drawn silhouette and renews a short input lease.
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
use webview2_com::{Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler};

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[link(name = "user32")]
extern "system" {
    fn GetCursorPos(pt: *mut Point) -> i32;
    fn ScreenToClient(hwnd: isize, pt: *mut Point) -> i32;
    fn GetAsyncKeyState(key: i32) -> i16;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *const std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

/// Enable crisp Windows 11 DWM rounded corners with no system white border line.
pub fn apply_rounded_window(win: &Window) {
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
    let handle = window.hwnd().map_err(|_| "window")?.0 as isize;
    let mut p = Point { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut p) } == 0 {
        return Ok((-1., -1., false, 0., 0.));
    }
    let held = grab.is_some() && unsafe { GetAsyncKeyState(1) } < 0;
    let mut drag_vel = (0.0, 0.0);
    if let Some([x, y]) = grab.filter(|_| held) {
        let screen = window
            .monitor_from_point(p.x as f64, p.y as f64)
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
                constrain_range(p.x, (x * scale).round() as i32, min_x, max_x),
                constrain_range(p.y, (y * scale).round() as i32, min_y, max_y),
            );
            if window.outer_position().ok() != Some(pos) {
                window.set_position(pos).map_err(|_| "move")?;
            }
            drag_vel = push_drag_sample(pos.x, pos.y);
        }
    }
    if unsafe { ScreenToClient(handle, &mut p) } == 0 {
        return Err("cursor".into());
    }
    let mut lease = LEASE.lock().unwrap();
    if interactive != lease.is_some() {
        window
            .set_ignore_cursor_events(!interactive)
            .map_err(|_| "input")?;
    }
    *lease = interactive.then(Instant::now);
    Ok((p.x as f64 / scale, p.y as f64 / scale, held, drag_vel.0, drag_vel.1))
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
