use serde_json::{json, Value};
use std::{fs, path::Path};

#[derive(Clone, Debug)]
pub struct Settings {
    pub ui_language: String,
    pub figure_mode: String,
    pub roam_mode: String,
    pub dock_mode: String,
    pub dock_pos: String,
    pub fade_delay: u32,
    pub scale: u32,
    pub reading_speed:u32,
    pub typing_speed:u32,
    pub avoid_mode:String,
    pub panel_opacity: u32,
    pub always_on_top: bool,
    pub remember_pos: bool,
    pub allow_browser: bool,
    pub allow_screen_view: bool,
    pub allow_cua: bool,
    pub allow_terminal: bool,
    pub stable_activity: Option<[String;2]>,
    pub window_pos: Option<[i32; 2]>,
    pub model_url: String,
    pub model_name: String,
    pub vision_url: String,
    pub vision_model: String,
    pub asr_engine: String,
    pub asr_hotkey: String,
    pub asr_auto_send: bool,
    pub asr_language: String,
    pub asr_url: String,
    pub asr_model: String,
    pub asr_sherpa_bin: String,
    pub asr_sherpa_model_dir: String,
    pub profile: String,
    pub system_prompt: String,
    pub remember_key: bool,
    pub encrypted_key: String,
    pub encrypted_vision_key: String,
    pub encrypted_asr_key: String,
    pub last_pane: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ui_language: "auto".into(),
            figure_mode: "dafeiyu".into(),
            roam_mode: "calm".into(),
            dock_mode: "hover".into(),
            dock_pos: "bottom".into(),
            fade_delay: 1000,
            scale: 100,
            reading_speed:100,
            typing_speed:100,
            avoid_mode:"off".into(),
            panel_opacity: 86,
            always_on_top: true,
            remember_pos: true,
            allow_browser: false,
            allow_screen_view: false,
            allow_cua: false,
            allow_terminal: false,
            stable_activity: None,
            window_pos: None,
            model_url: String::new(),
            model_name: String::new(),
            vision_url: String::new(),
            vision_model: String::new(),
            asr_engine: "web".into(),
            asr_hotkey: String::new(),
            asr_auto_send: true,
            asr_language: "auto".into(),
            asr_url: String::new(),
            asr_model: String::new(),
            asr_sherpa_bin: String::new(),
            asr_sherpa_model_dir: String::new(),
            profile: String::new(),
            system_prompt: String::new(),
            remember_key: false,
            encrypted_key: String::new(),
            encrypted_vision_key: String::new(),
            encrypted_asr_key: String::new(),
            last_pane: "pet".into(),
        }
    }
}

impl Settings {
    pub fn file_path(root: &Path) -> std::path::PathBuf {
        root.join("local-data").join("pet-settings.json")
    }

    pub fn load(root: &Path) -> Self {
        let mut s = Self::default();
        let Ok(raw) = fs::read_to_string(Self::file_path(root)) else {
            return s;
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            return s;
        };
        s.apply_patch(&v);
        s.stable_activity=serde_json::from_value(v["stableActivity"].clone()).ok();
        if let Some(u) = v["modelUrl"].as_str() {
            s.model_url = u.trim().to_owned();
        }
        if let Some(m) = v["modelName"].as_str() {
            s.model_name = m.trim().to_owned();
        }
        if let Some(u) = v["visionUrl"].as_str() {
            s.vision_url = u.trim().to_owned();
        }
        if let Some(m) = v["visionModel"].as_str() {
            s.vision_model = m.trim().to_owned();
        }
        if let Some(u) = v["asrUrl"].as_str() {
            s.asr_url = u.trim().to_owned();
        }
        if let Some(m) = v["asrModel"].as_str() {
            s.asr_model = m.trim().to_owned();
        }
        if let Some(b) = v["asrSherpaBin"].as_str() {
            s.asr_sherpa_bin = b.trim().to_owned();
        }
        if let Some(d) = v["asrSherpaModelDir"].as_str() {
            s.asr_sherpa_model_dir = d.trim().to_owned();
        }
        if let Some(p) = v["profile"].as_str() {
            let trimmed = p.trim();
            if valid_profile(trimmed) {
                s.profile = trimmed.to_owned();
            }
        }
        if let Some(p) = v["systemPrompt"].as_str() {
            s.system_prompt = p.to_owned();
        }
        if let Some(r) = v["rememberKey"].as_bool() {
            s.remember_key = r;
        }
        if let Some(k) = v["encryptedKey"].as_str() {
            s.encrypted_key = k.to_owned();
        }
        if let Some(k) = v["encryptedVisionKey"].as_str() {
            s.encrypted_vision_key = k.to_owned();
        }
        if let Some(k) = v["encryptedAsrKey"].as_str() {
            s.encrypted_asr_key = k.to_owned();
        }
        if let Some(arr) = v["windowPos"].as_array() {
            if arr.len() == 2 {
                if let (Some(x), Some(y)) = (arr[0].as_i64(), arr[1].as_i64()) {
                    s.window_pos = Some([x as i32, y as i32]);
                }
            }
        }
        s
    }

    pub fn apply_patch(&mut self, v: &Value) {
        if let Some(lang) = v["uiLanguage"].as_str() {
            if matches!(
                lang,
                "auto"
                    | "zh"
                    | "zh-Hant"
                    | "en"
                    | "ja"
                    | "ko"
                    | "fr"
                    | "de"
                    | "es-419"
                    | "pt-BR"
                    | "it"
                    | "ru"
            ) {
                self.ui_language = lang.to_owned();
            }
        }
        if let Some(n)=v["readingSpeed"].as_u64(){self.reading_speed=n.clamp(50,300) as u32;}
        if let Some(n)=v["typingSpeed"].as_u64(){self.typing_speed=n.clamp(50,300) as u32;}
        if let Some(mode @ ("auto"|"off"|"lock"))=v["avoidMode"].as_str(){self.avoid_mode=mode.into();}
        if let Some(fig) = v["figureMode"].as_str() {
            let fig = if fig == "fox" { "dafeiyu" } else { fig };
            let valid_custom = fig
                .strip_prefix("custom:")
                .is_some_and(|id| !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
            if fig == "dafeiyu" || valid_custom {
                self.figure_mode = fig.to_owned();
            }
        }
        if let Some(roam) = v["roamMode"].as_str() {
            if matches!(roam, "off" | "calm" | "free") {
                self.roam_mode = roam.to_owned();
            }
        }
        if let Some(mode) = v["dockMode"].as_str() {
            if matches!(mode, "hover" | "always") {
                self.dock_mode = mode.to_owned();
            }
        }
        if let Some(pos) = v["dockPos"].as_str() {
            if matches!(pos, "bottom" | "side") {
                self.dock_pos = pos.to_owned();
            }
        }
        if let Some(delay) = v["fadeDelay"].as_u64() {
            self.fade_delay = (delay as u32).clamp(200, 5000);
        }
        if let Some(scale) = v["scale"].as_u64() {
            self.scale = (scale as u32).clamp(40, 150);
        }
        if let Some(op) = v["panelOpacity"].as_u64() {
            self.panel_opacity = (op as u32).clamp(60, 100);
        }
        if let Some(top) = v["alwaysOnTop"].as_bool() {
            self.always_on_top = top;
        }
        if let Some(rem) = v["rememberPos"].as_bool() {
            self.remember_pos = rem;
        }
        if let Some(b) = v["allowBrowser"].as_bool() {
            self.allow_browser = b;
        }
        if let Some(sv) = v["allowScreenView"].as_bool() {
            self.allow_screen_view = sv;
        }
        if let Some(cua) = v["allowCua"].as_bool() {
            self.allow_cua = cua;
        }
        if let Some(term) = v["allowTerminal"].as_bool() {
            self.allow_terminal = term;
        }
        if let Some(eng) = v["asrEngine"].as_str() {
            if matches!(eng, "web" | "api" | "sherpa" | "sapi") {
                self.asr_engine = eng.to_owned();
            }
        }
        if let Some(hk) = v["asrHotkey"].as_str() {
            let trimmed = hk.trim();
            if trimmed.is_empty() || crate::asr::parse_hotkey(trimmed).is_some() {
                self.asr_hotkey = trimmed.to_owned();
            }
        }
        if let Some(auto) = v["asrAutoSend"].as_bool() {
            self.asr_auto_send = auto;
        }
        if let Some(lang) = v["asrLanguage"].as_str() {
            let trimmed = lang.trim();
            if trimmed == "auto" || (trimmed.len() == 2 && trimmed.chars().all(|c| c.is_ascii_alphabetic())) {
                self.asr_language = trimmed.to_ascii_lowercase();
            }
        }
        if let Some(pane) = v["lastPane"].as_str() {
            if matches!(
                pane,
                "chat" | "pet" | "actions" | "model" | "memory" | "plans" | "companion" | "tools" | "data"
            ) {
                self.last_pane = pane.to_owned();
            }
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let path = Self::file_path(root);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|_| "io_dir")?;
        }
        let body = json!({
            "uiLanguage": self.ui_language,
            "figureMode": self.figure_mode,
            "roamMode": self.roam_mode,
            "dockMode": self.dock_mode,
            "dockPos": self.dock_pos,
            "fadeDelay": self.fade_delay,
            "scale": self.scale,
            "readingSpeed":self.reading_speed,"typingSpeed":self.typing_speed,"avoidMode":self.avoid_mode,
            "panelOpacity": self.panel_opacity,
            "alwaysOnTop": self.always_on_top,
            "rememberPos": self.remember_pos,
            "allowBrowser": self.allow_browser,
            "allowScreenView": self.allow_screen_view,
            "allowCua": self.allow_cua,
            "allowTerminal": self.allow_terminal,
            "stableActivity":self.stable_activity,
            "windowPos": self.window_pos,
            "modelUrl": self.model_url,
            "modelName": self.model_name,
            "visionUrl": self.vision_url,
            "visionModel": self.vision_model,
            "asrEngine": self.asr_engine,
            "asrHotkey": self.asr_hotkey,
            "asrAutoSend": self.asr_auto_send,
            "asrLanguage": self.asr_language,
            "asrUrl": self.asr_url,
            "asrModel": self.asr_model,
            "asrSherpaBin": self.asr_sherpa_bin,
            "asrSherpaModelDir": self.asr_sherpa_model_dir,
            "profile": self.profile,
            "systemPrompt": self.system_prompt,
            "rememberKey": self.remember_key,
            "encryptedKey": self.encrypted_key,
            "encryptedVisionKey": self.encrypted_vision_key,
            "encryptedAsrKey": self.encrypted_asr_key,
            "lastPane": self.last_pane,
        });
        let text = serde_json::to_string_pretty(&body).map_err(|_| "serialize")?;
        let tmp=path.with_extension(format!("{}.tmp",std::process::id()));
        fs::write(&tmp, text).and_then(|_|fs::rename(&tmp,&path)).map_err(|_| "io_write".to_owned())
    }

    pub fn to_public_json(&self) -> Value {
        json!({
            "uiLanguage": self.ui_language,
            "figureMode": self.figure_mode,
            "roamMode": self.roam_mode,
            "dockMode": self.dock_mode,
            "dockPos": self.dock_pos,
            "fadeDelay": self.fade_delay,
            "scale": self.scale,
            "readingSpeed":self.reading_speed,"typingSpeed":self.typing_speed,"avoidMode":self.avoid_mode,
            "panelOpacity": self.panel_opacity,
            "alwaysOnTop": self.always_on_top,
            "rememberPos": self.remember_pos,
            "allowBrowser": self.allow_browser,
            "allowScreenView": self.allow_screen_view,
            "allowCua": self.allow_cua,
            "allowTerminal": self.allow_terminal,
            "modelUrl": self.model_url,
            "modelName": self.model_name,
            "visionUrl": self.vision_url,
            "visionModel": self.vision_model,
            "asrEngine": self.asr_engine,
            "asrHotkey": self.asr_hotkey,
            "asrAutoSend": self.asr_auto_send,
            "asrLanguage": self.asr_language,
            "asrUrl": self.asr_url,
            "asrModel": self.asr_model,
            "asrSherpaBin": self.asr_sherpa_bin,
            "asrSherpaModelDir": self.asr_sherpa_model_dir,
            "profile": self.profile,
            "systemPrompt": self.system_prompt,
            "rememberKey": self.remember_key,
            "hasSavedKey": !self.encrypted_key.is_empty(),
            "hasSavedVisionKey": !self.encrypted_vision_key.is_empty(),
            "hasSavedAsrKey": !self.encrypted_asr_key.is_empty(),
            "lastPane": self.last_pane,
        })
    }
}

#[cfg(windows)]
mod dpapi {
    use std::ptr;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut std::ffi::c_void,
            p_prompt_struct: *mut std::ffi::c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut std::ffi::c_void,
            p_prompt_struct: *mut std::ffi::c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(hmem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    pub fn encrypt(plain: &str) -> Result<String, String> {
        if plain.is_empty() {
            return Ok(String::new());
        }
        let mut bytes = plain.as_bytes().to_vec();
        let input = DataBlob {
            cb_data: bytes.len() as u32,
            pb_data: bytes.as_mut_ptr(),
        };
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err("dpapi_encrypt_failed".into());
        }
        let slice = unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize) };
        let hex = slice.iter().map(|b| format!("{b:02x}")).collect::<String>();
        unsafe {
            LocalFree(output.pb_data.cast());
        }
        Ok(hex)
    }

    pub fn decrypt(hex: &str) -> Result<String, String> {
        if hex.is_empty() {
            return Ok(String::new());
        }
        if hex.len() % 2 != 0 {
            return Err("dpapi_invalid_hex".into());
        }
        let mut raw = Vec::with_capacity(hex.len() / 2);
        for pair in hex.as_bytes().chunks_exact(2) {
            let s = std::str::from_utf8(pair).map_err(|_| "dpapi_invalid_hex")?;
            let b = u8::from_str_radix(s, 16).map_err(|_| "dpapi_invalid_hex")?;
            raw.push(b);
        }
        let input = DataBlob {
            cb_data: raw.len() as u32,
            pb_data: raw.as_mut_ptr(),
        };
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err("dpapi_decrypt_failed".into());
        }
        let slice = unsafe { std::slice::from_raw_parts(output.pb_data, output.cb_data as usize) };
        let plain = String::from_utf8(slice.to_vec()).map_err(|_| "dpapi_invalid_utf8".to_owned());
        unsafe {
            LocalFree(output.pb_data.cast());
        }
        plain
    }
}

pub fn encrypt_key(plain: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        dpapi::encrypt(plain)
    }
    #[cfg(not(windows))]
    {
        let _ = plain;
        Ok(String::new())
    }
}

pub fn decrypt_key(hex: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        dpapi::decrypt(hex)
    }
    #[cfg(not(windows))]
    {
        let _ = hex;
        Ok(String::new())
    }
}

pub fn valid_profile(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn resolve_profile(
    explicit: &str,
    url: &str,
    legacy_for_url: impl FnOnce(&str) -> String,
) -> Result<String, String> {
    let trimmed = explicit.trim();
    if trimmed.is_empty() {
        return Ok(legacy_for_url(url));
    }
    if !valid_profile(trimmed) {
        return Err("invalid_profile".into());
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_resolution_keeps_legacy_default_and_isolates_explicit_identities() {
        let hash = |u: &str| format!("legacy-{}", u.len());
        assert_eq!(
            resolve_profile("", "https://a.example/v1", hash).unwrap(),
            "legacy-20"
        );
        // Same identity across different model URLs
        assert_eq!(
            resolve_profile("aka-main", "https://a.example/v1", hash).unwrap(),
            "aka-main"
        );
        assert_eq!(
            resolve_profile("aka-main", "https://b.example/v2", hash).unwrap(),
            "aka-main"
        );
        // Separate identity on the same model URL
        assert_eq!(
            resolve_profile("guest-1", "https://a.example/v1", hash).unwrap(),
            "guest-1"
        );
        // Reject path traversal
        assert!(resolve_profile("../evil", "https://a.example/v1", hash).is_err());
        assert!(resolve_profile("a/b", "https://a.example/v1", hash).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip_works() {
        let secret = "sample";
        let enc = encrypt_key(secret).expect("encrypt");
        assert_ne!(enc, secret);
        assert_eq!(decrypt_key(&enc).expect("decrypt"), secret);
    }

    #[test]
    fn previous_builtin_maps_to_dafeiyu_and_custom_figures_stay_selected() {
        let mut s = Settings::default();
        s.apply_patch(&json!({"figureMode":"custom:my_pet"}));
        assert_eq!(s.figure_mode, "custom:my_pet");
        s.apply_patch(&json!({"figureMode":"fox"}));
        assert_eq!(s.figure_mode, Settings::default().figure_mode);
    }

    #[test]
    fn patch_clamps_values() {
        let mut s = Settings::default();
        s.apply_patch(&json!({"figureMode":"live2d","roamMode":"free","dockMode":"always","dockPos":"side","fadeDelay":50,"scale":999,"lastPane":"model"}));
        assert_eq!(s.figure_mode, "dafeiyu");
        assert_eq!(s.roam_mode, "free");
        assert_eq!(s.dock_mode, "always");
        assert_eq!(s.dock_pos, "side");
        assert_eq!(s.fade_delay, 200);
        assert_eq!(s.scale, 150);
        assert_eq!(s.last_pane, "model");
        s.apply_patch(&json!({"scale":10,"figureMode":"custom:my_pet_1","roamMode":"bad"}));
        assert_eq!(s.scale, 40);
        assert_eq!(s.figure_mode, "custom:my_pet_1");
        assert_eq!(s.roam_mode, "free");
        s.apply_patch(&json!({"figureMode":"custom:../evil"}));
        assert_eq!(s.figure_mode, "custom:my_pet_1");
    }

    #[test]
    fn terminal_permission_and_language_are_persisted_and_validated() {
        let mut s = Settings::default();
        assert!(!s.allow_terminal);
        assert_eq!(s.ui_language, "auto");
        s.apply_patch(&json!({"allowTerminal": true, "uiLanguage": "ja"}));
        assert!(s.allow_terminal);
        assert_eq!(s.ui_language, "ja");
        assert_eq!(s.to_public_json()["allowTerminal"], json!(true));
        assert_eq!(s.to_public_json()["uiLanguage"], json!("ja"));
        s.apply_patch(&json!({"allowTerminal": false, "uiLanguage": "xx-invalid"}));
        assert!(!s.allow_terminal);
        assert_eq!(s.ui_language, "ja");
    }
}
