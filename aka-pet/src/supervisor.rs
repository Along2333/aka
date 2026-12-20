use super::*;
use std::{
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn permit(times: &mut Vec<u64>, at: u64) -> bool {
    times.retain(|t| at.saturating_sub(*t) < 300);
    if times.len() >= 3 {
        return false;
    }
    times.push(at);
    true
}
fn record(root: &Path, stage: &str, code: u32) {
    let dir = root.join("local-data");
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(
        dir.join("last-recovery.txt"),
        format!("{} {stage} {code}\n", now()),
    );
}

#[cfg(windows)]
pub fn boot(root: &Path) -> bool {
    use std::{ffi::c_void, os::windows::process::CommandExt};
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
        fn GetExitCodeProcess(h: *mut c_void, code: *mut u32) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
        fn CreateMutexW(attr: usize, owner: i32, name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
        fn QueryFullProcessImageNameW(
            h: *mut c_void,
            flags: u32,
            path: *mut u16,
            len: *mut u32,
        ) -> i32;
    }
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    let mut args = env::args_os().skip(1);
    if args.next().is_some_and(|s| s == "--watch-aka") {
        let Some(pid) = args.next().and_then(|s| s.to_str()?.parse::<u32>().ok()) else {
            return false;
        };
        let mut code = 0;
        unsafe {
            let h = OpenProcess(0x101000, 0, pid);
            if h.is_null() {
                return false;
            }
            let mut path = [0u16; 32768];
            let mut len = path.len() as u32;
            if QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len) != 0
                && PathBuf::from(String::from_utf16_lossy(&path[..len as usize])) == exe
                && WaitForSingleObject(h, u32::MAX) == 0
            {
                GetExitCodeProcess(h, &mut code);
            }
            CloseHandle(h);
        }
        if code == 0 {
            return false;
        }
        let mut times: Vec<u64> = env::var("AKA_CRASH_TIMES")
            .unwrap_or_default()
            .split(',')
            .filter_map(|s| s.parse().ok())
            .collect();
        if !permit(&mut times, now()) {
            record(root, "app-stopped", code);
            #[link(name = "user32")]
            extern "system" {
                fn MessageBoxW(w: isize, text: *const u16, title: *const u16, kind: u32) -> i32;
            }
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
            unsafe {
                MessageBoxW(
                    0,
                    wide(
                        "大肥鱼在五分钟内连续退出，已停止重启。详情见 local-data/last-recovery.txt。",
                    )
                    .as_ptr(),
                    wide("大肥鱼").as_ptr(),
                    48,
                );
            }
            return false;
        }
        record(root, "app-exit", code);
        thread::sleep(Duration::from_secs(times.len() as u64));
        if Command::new(&exe)
            .current_dir(root)
            .env(
                "AKA_CRASH_TIMES",
                times
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            )
            .creation_flags(0x08000000)
            .spawn()
            .is_err()
        {
            record(root, "restart-failed", code)
        }
        return false;
    }
    let name: Vec<_> = format!(
        "Local\\AkaHost-{}",
        profile_for_url(&root.to_string_lossy().to_lowercase())
    )
    .encode_utf16()
    .chain([0])
    .collect();
    for attempt in 0..16 {
        unsafe {
            let h = CreateMutexW(0, 0, name.as_ptr());
            if h.is_null() {
                return false;
            }
            // The first handle stays open for the lifetime of this host.
            if GetLastError() != 183 {
                break;
            }
            CloseHandle(h);
        }
        if attempt == 15 {
            return false;
        }
        thread::sleep(Duration::from_millis(125));
    }
    if Command::new(exe)
        .arg("--watch-aka")
        .arg(std::process::id().to_string())
        .current_dir(root)
        .creation_flags(0x08000000)
        .spawn()
        .is_err()
    {
        record(root, "monitor-failed", 0)
    }
    true
}

pub fn supervise(app: AppHandle) {
    thread::spawn(move || {
        let mut failures = vec![];
        let mut last = None;
        let mut saved = None;
        loop {
            thread::sleep(Duration::from_millis(750));
            let Some(win) = app.get_webview_window("main") else {
                break;
            };
            let state = app.state::<AppState>();
            if let Ok(pos) = win.outer_position() {
                let xy = [pos.x, pos.y];
                if last == Some(xy) && saved != last {
                    if let Ok(mut cfg) = state.settings.try_lock() {
                        if cfg.remember_pos && cfg.window_pos != last {
                            cfg.window_pos = last;
                            if cfg.save(&state.root).is_err() {
                                continue;
                            }
                        }
                        saved = last;
                    }
                }
                last = Some(xy);
            }
            let Some(old) = state.core.lock().unwrap().clone() else {
                continue;
            };
            let Ok(mut client) = old.try_lock() else {
                continue;
            };
            if !client.exited() {
                continue;
            }
            drop(client);
            if !permit(&mut failures, now()) {
                record(&state.root, "core-stopped", 0);
                let _ = app.emit("recovery-status", "连接连续中断，请在设置中重新连接模型。");
                loop {
                    thread::sleep(Duration::from_secs(2));
                    if !state
                        .core
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|c| Arc::ptr_eq(c, &old))
                    {
                        break;
                    }
                }
                failures.clear();
                continue;
            }
            let epoch = takeover::begin();
            let _ = app.emit("chat-running", json!({"epoch":epoch,"busy":false}));
            browser::dismiss_question();
            let info = state.info.lock().unwrap().clone();
            let cfg = state.settings.lock().unwrap().clone();
            let key = state.runtime_key.lock().unwrap().clone();
            let vision = state.runtime_vision_key.lock().unwrap().clone();
            let result = connect_with(
                &state.root,
                &info.profile,
                &info.url,
                &info.model,
                &key,
                &cfg.vision_url,
                &cfg.vision_model,
                &vision,
                &cfg.system_prompt,
            );
            let Ok((new, profile, runtime)) = result else {
                record(&state.root, "core-retry", 0);
                continue;
            };
            let mut slot = state.core.lock().unwrap();
            if !slot.as_ref().is_some_and(|c| Arc::ptr_eq(c, &old)) || profile != info.profile {
                continue;
            }
            *slot = Some(Arc::new(Mutex::new(new)));
            drop(slot);
            {
                let mut live = state.info.lock().unwrap();
                if live.profile != profile {
                    continue;
                }
                live.sleeping = runtime["policy"]["sleeping"].as_bool().unwrap_or(false);
                live.autonomy_seconds = runtime["autonomySeconds"].as_u64().unwrap_or(0);
            }
            record(&state.root, "core-reconnected", 0);
            let _ = app.emit("settings-changed", current_payload(&state));
            let _ = app.emit("recovery-status", "连接已恢复");
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn limits_restarts_in_a_rolling_window() {
        let mut t = vec![];
        for now in [1, 2, 3] {
            assert!(super::permit(&mut t, now))
        }
        assert!(!super::permit(&mut t, 300));
        assert!(super::permit(&mut t, 301));
    }
}
