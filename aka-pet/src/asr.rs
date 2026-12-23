//! Native push-to-talk global hotkey watcher, 16 kHz mono PCM WAV microphone recorder,
//! and multi-engine speech-to-text transcription:
//! - `api`: OpenAI / Whisper-compatible `/audio/transcriptions` HTTP multipart endpoint
//! - `sherpa`: offline local Sherpa-ONNX CLI (`sherpa-onnx-offline`) with SenseVoice / Whisper / Paraformer auto-detection
//! - `sapi`: offline Windows `System.Speech` SAPI dictation recognizer
//! - `web`: browser Web Speech API (handled in frontend)
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};

pub const SAMPLE_RATE: u32 = 16_000;
const MAX_RECORD_SECS: usize = 60;
const MIN_AUDIO_SAMPLES: usize = (SAMPLE_RATE as usize) / 4; // 250 ms

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeySpec {
    pub keys: Vec<u16>,
    pub taps: u8,
}

#[derive(Debug, Clone)]
pub struct AsrConfig {
    pub engine: String,
    pub language: String,
    pub url: String,
    pub model: String,
    pub api_key: String,
    pub sherpa_bin: String,
    pub sherpa_model_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SherpaModel {
    SenseVoice {
        model: PathBuf,
        tokens: PathBuf,
    },
    Whisper {
        encoder: PathBuf,
        decoder: PathBuf,
        tokens: PathBuf,
    },
    Paraformer {
        model: PathBuf,
        tokens: PathBuf,
    },
}

fn named_vk(token: &str) -> Option<u16> {
    match token.trim().to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some(0x11),
        "leftctrl" | "lctrl" => Some(0xA2),
        "rightctrl" | "rctrl" => Some(0xA3),
        "alt" | "menu" => Some(0x12),
        "leftalt" | "lalt" => Some(0xA4),
        "rightalt" | "ralt" => Some(0xA5),
        "shift" => Some(0x10),
        "leftshift" | "lshift" => Some(0xA0),
        "rightshift" | "rshift" => Some(0xA1),
        "win" | "meta" | "super" | "leftwin" => Some(0x5B),
        "rightwin" => Some(0x5C),
        "space" => Some(0x20),
        "tab" => Some(0x09),
        "capslock" => Some(0x14),
        "backquote" | "`" => Some(0xC0),
        "enter" | "return" => Some(0x0D),
        "insert" => Some(0x2D),
        "delete" => Some(0x2E),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "pause" => Some(0x13),
        "scrolllock" => Some(0x91),
        "mouse3" => Some(0x04),
        "mouse4" => Some(0x05),
        "mouse5" => Some(0x06),
        other => {
            if let Some(num) = other.strip_prefix('f') {
                if let Ok(n) = num.parse::<u16>() {
                    if (1..=24).contains(&n) {
                        return Some(0x6F + n);
                    }
                }
            }
            if other.len() == 1 {
                let b = other.as_bytes()[0];
                if b.is_ascii_lowercase() {
                    return Some((b - b'a' + b'A') as u16);
                }
                if b.is_ascii_digit() {
                    return Some(b as u16);
                }
            }
            None
        }
    }
}

/// Parses hotkey expressions such as `RightAlt`, `LeftAlt*2`, `Ctrl+Space`, `F8`, `Mouse4`.
pub fn parse_hotkey(raw: &str) -> Option<HotkeySpec> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("off") || trimmed.eq_ignore_ascii_case("none") {
        return None;
    }
    let (combo, taps) = if let Some((lhs, rhs)) = trimmed.rsplit_once('*') {
        let count = rhs.trim().parse::<u8>().ok()?;
        if !(1..=3).contains(&count) {
            return None;
        }
        (lhs.trim(), count)
    } else {
        (trimmed, 1)
    };
    let mut keys = Vec::new();
    for part in combo.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let vk = named_vk(part)?;
        if !keys.contains(&vk) {
            keys.push(vk);
        }
    }
    if keys.is_empty() || keys.len() > 4 {
        return None;
    }
    Some(HotkeySpec { keys, taps })
}

/// Encodes 16 kHz 16-bit signed mono PCM samples into a complete RIFF/WAVE file.
pub fn encode_wav_16k_mono(pcm: &[i16]) -> Vec<u8> {
    let data_bytes = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36u32.saturating_add(data_bytes)).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in pcm {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// Validates and normalizes an OpenAI-compatible transcription endpoint.
/// Allows `https://` everywhere and `http://` only for loopback hosts.
pub fn normalize_transcription_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("missing_asr_url".into());
    }
    let parsed = tauri::Url::parse(trimmed).map_err(|_| "invalid_asr_url".to_owned())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "invalid_asr_url".to_owned())?;
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !(parsed.scheme() == "https" || (parsed.scheme() == "http" && local)) {
        return Err("asr_url_must_be_https".into());
    }
    if trimmed.ends_with("/audio/transcriptions") || trimmed.ends_with("/transcriptions") {
        Ok(trimmed.to_owned())
    } else {
        Ok(format!("{trimmed}/audio/transcriptions"))
    }
}

/// Auto-detects SenseVoice, Whisper, or Paraformer ONNX model files inside `dir`.
pub fn detect_sherpa_model(dir: &Path) -> Result<SherpaModel, String> {
    if !dir.is_dir() {
        return Err("sherpa_model_dir_missing".into());
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|_| "sherpa_model_dir_unreadable".to_owned())?.flatten() {
        let p = entry.path();
        if p.is_file() {
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            entries.push((name, p));
        }
    }
    let find_tokens = entries
        .iter()
        .find(|(n, _)| n == "tokens.txt")
        .or_else(|| entries.iter().find(|(n, _)| n.ends_with("tokens.txt")))
        .map(|(_, p)| p.clone())
        .ok_or_else(|| "sherpa_tokens_missing".to_owned())?;

    // 1. Whisper: encoder + decoder
    let encoder = entries
        .iter()
        .find(|(n, _)| n.contains("encoder") && n.ends_with(".int8.onnx"))
        .or_else(|| entries.iter().find(|(n, _)| n.contains("encoder") && n.ends_with(".onnx")))
        .map(|(_, p)| p.clone());
    let decoder = entries
        .iter()
        .find(|(n, _)| n.contains("decoder") && n.ends_with(".int8.onnx"))
        .or_else(|| entries.iter().find(|(n, _)| n.contains("decoder") && n.ends_with(".onnx")))
        .map(|(_, p)| p.clone());
    if let (Some(enc), Some(dec)) = (encoder, decoder) {
        return Ok(SherpaModel::Whisper {
            encoder: enc,
            decoder: dec,
            tokens: find_tokens,
        });
    }

    // 2. Single-file model: SenseVoice or Paraformer
    let single = entries
        .iter()
        .find(|(n, _)| n == "model.int8.onnx")
        .or_else(|| entries.iter().find(|(n, _)| n == "model.onnx"))
        .or_else(|| entries.iter().find(|(n, _)| n.ends_with(".onnx")))
        .map(|(_, p)| p.clone())
        .ok_or_else(|| "sherpa_onnx_model_missing".to_owned())?;

    let dir_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if dir_name.contains("paraformer") {
        Ok(SherpaModel::Paraformer {
            model: single,
            tokens: find_tokens,
        })
    } else {
        Ok(SherpaModel::SenseVoice {
            model: single,
            tokens: find_tokens,
        })
    }
}

pub fn parse_sherpa_output(stdout: &str, stderr: &str) -> String {
    let combined = format!("{stdout}\n{stderr}");
    // Prefer the last JSON object containing a `"text"` field (sherpa-onnx-offline format).
    let mut json_text = None;
    for line in combined.lines() {
        let t = line.trim();
        if t.starts_with('{') && t.ends_with('}') {
            if let Ok(v) = serde_json::from_str::<Value>(t) {
                if let Some(s) = v["text"].as_str() {
                    let clean = s.trim();
                    if !clean.is_empty() {
                        json_text = Some(clean.to_owned());
                    }
                }
            }
        }
    }
    if let Some(text) = json_text {
        return text;
    }
    // Fallback: last non-log line from stdout.
    for line in stdout.lines().rev() {
        let t = line.trim();
        if t.is_empty()
            || t.starts_with("----")
            || t.starts_with("Elapsed")
            || t.starts_with("Real time")
            || t.starts_with("Wave duration")
            || t.contains(".wav")
        {
            continue;
        }
        return t.to_owned();
    }
    String::new()
}

fn temp_wav_path() -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    std::env::temp_dir().join(format!("aka-asr-{}-{ts}-{n}.wav", std::process::id()))
}

/* ---------- Native Microphone Recorder ---------- */

struct ActiveRecording {
    stop: std::sync::Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Vec<i16>, String>>,
}

static RECORDER: OnceLock<Mutex<Option<ActiveRecording>>> = OnceLock::new();

fn recorder_slot() -> &'static Mutex<Option<ActiveRecording>> {
    RECORDER.get_or_init(|| Mutex::new(None))
}

#[cfg(target_os = "windows")]
mod mic {
    use super::{MAX_RECORD_SECS, SAMPLE_RATE};
    use std::{
        ffi::c_void,
        mem, ptr,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        },
        thread,
        time::{Duration, Instant},
    };

    const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WHDR_DONE: u32 = 0x0000_0001;

    #[repr(C)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    extern "system" {
        fn waveInOpen(
            phwi: *mut *mut c_void,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn waveInPrepareHeader(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInUnprepareHeader(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInAddBuffer(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInStart(hwi: *mut c_void) -> u32;
        fn waveInStop(hwi: *mut c_void) -> u32;
        fn waveInReset(hwi: *mut c_void) -> u32;
        fn waveInClose(hwi: *mut c_void) -> u32;
    }

    pub fn record_until(stop: Arc<AtomicBool>) -> Result<Vec<i16>, String> {
        let fmt = WaveFormatEx {
            w_format_tag: WAVE_FORMAT_PCM,
            n_channels: 1,
            n_samples_per_sec: SAMPLE_RATE,
            n_avg_bytes_per_sec: SAMPLE_RATE * 2,
            n_block_align: 2,
            w_bits_per_sample: 16,
            cb_size: 0,
        };
        let mut hwi: *mut c_void = ptr::null_mut();
        let rc = unsafe { waveInOpen(&mut hwi, WAVE_MAPPER, &fmt, 0, 0, 0) };
        if rc != 0 || hwi.is_null() {
            return Err(format!("mic_open_failed_{rc}"));
        }

        const CHUNK_SAMPLES: usize = 1600; // 100 ms @ 16 kHz
        const CHUNK_BYTES: usize = CHUNK_SAMPLES * 2;
        const NUM_BUFS: usize = 4;

        let mut raw_bufs: Vec<Box<[u8; CHUNK_BYTES]>> = (0..NUM_BUFS)
            .map(|_| Box::new([0u8; CHUNK_BYTES]))
            .collect();
        let mut hdrs: Vec<Box<WaveHdr>> = raw_bufs
            .iter_mut()
            .map(|b| {
                Box::new(WaveHdr {
                    lp_data: b.as_mut_ptr(),
                    dw_buffer_length: CHUNK_BYTES as u32,
                    dw_bytes_recorded: 0,
                    dw_user: 0,
                    dw_flags: 0,
                    dw_loops: 0,
                    lp_next: ptr::null_mut(),
                    reserved: 0,
                })
            })
            .collect();

        let hdr_size = mem::size_of::<WaveHdr>() as u32;
        for h in &mut hdrs {
            let p_rc = unsafe { waveInPrepareHeader(hwi, h.as_mut(), hdr_size) };
            let a_rc = if p_rc == 0 {
                unsafe { waveInAddBuffer(hwi, h.as_mut(), hdr_size) }
            } else {
                p_rc
            };
            if a_rc != 0 {
                unsafe {
                    waveInClose(hwi);
                }
                return Err(format!("mic_buffer_failed_{a_rc}"));
            }
        }

        if unsafe { waveInStart(hwi) } != 0 {
            unsafe {
                waveInReset(hwi);
                for h in &mut hdrs {
                    waveInUnprepareHeader(hwi, h.as_mut(), hdr_size);
                }
                waveInClose(hwi);
            }
            return Err("mic_start_failed".into());
        }

        let mut samples = Vec::with_capacity(SAMPLE_RATE as usize * 4);
        let max_samples = SAMPLE_RATE as usize * MAX_RECORD_SECS;
        let deadline = Instant::now() + Duration::from_secs(MAX_RECORD_SECS as u64);

        while !stop.load(Ordering::Relaxed)
            && Instant::now() < deadline
            && samples.len() < max_samples
        {
            let mut progressed = false;
            for i in 0..NUM_BUFS {
                let flags = unsafe { ptr::read_volatile(&hdrs[i].dw_flags) };
                if (flags & WHDR_DONE) != 0 {
                    let recorded =
                        (unsafe { ptr::read_volatile(&hdrs[i].dw_bytes_recorded) } as usize)
                            .min(CHUNK_BYTES);
                    for pair in raw_bufs[i][..recorded].chunks_exact(2) {
                        samples.push(i16::from_le_bytes([pair[0], pair[1]]));
                    }
                    hdrs[i].dw_bytes_recorded = 0;
                    hdrs[i].dw_flags &= !WHDR_DONE;
                    let _ = unsafe { waveInAddBuffer(hwi, hdrs[i].as_mut(), hdr_size) };
                    progressed = true;
                }
            }
            if !progressed {
                thread::sleep(Duration::from_millis(12));
            }
        }

        unsafe {
            waveInStop(hwi);
            waveInReset(hwi);
        }
        // Collect any partially filled buffers returned by waveInReset.
        for i in 0..NUM_BUFS {
            let recorded = (unsafe { ptr::read_volatile(&hdrs[i].dw_bytes_recorded) } as usize)
                .min(CHUNK_BYTES);
            if recorded > 0 {
                for pair in raw_bufs[i][..recorded].chunks_exact(2) {
                    samples.push(i16::from_le_bytes([pair[0], pair[1]]));
                }
            }
            unsafe {
                waveInUnprepareHeader(hwi, hdrs[i].as_mut(), hdr_size);
            }
        }
        unsafe {
            waveInClose(hwi);
        }
        Ok(samples)
    }
}

#[cfg(not(target_os = "windows"))]
mod mic {
    use super::{temp_wav_path, MAX_RECORD_SECS};
    use std::{
        fs,
        process::{Command, Stdio},
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        },
        thread,
        time::{Duration, Instant},
    };

    pub fn record_until(stop: Arc<AtomicBool>) -> Result<Vec<i16>, String> {
        let tmp = temp_wav_path();
        #[cfg(target_os = "macos")]
        let mut child = Command::new("rec")
            .args(["-q", "-r", "16000", "-c", "1", "-b", "16", "-e", "signed-integer"])
            .arg(&tmp)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "mic_recorder_not_found_install_sox".to_owned())?;
        #[cfg(target_os = "linux")]
        let mut child = Command::new("arecord")
            .args(["-q", "-f", "S16_LE", "-r", "16000", "-c", "1", "-t", "wav"])
            .arg(&tmp)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "mic_recorder_not_found_install_alsa_utils".to_owned())?;

        let deadline = Instant::now() + Duration::from_secs(MAX_RECORD_SECS as u64);
        while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
            if child.try_wait().ok().flatten().is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let _ = child.kill();
        let _ = child.wait();
        let bytes = fs::read(&tmp).unwrap_or_default();
        let _ = fs::remove_file(&tmp);
        if bytes.len() <= 44 {
            return Ok(Vec::new());
        }
        let mut samples = Vec::with_capacity((bytes.len() - 44) / 2);
        for pair in bytes[44..].chunks_exact(2) {
            samples.push(i16::from_le_bytes([pair[0], pair[1]]));
        }
        Ok(samples)
    }
}

pub fn start_recording() -> Result<(), String> {
    let mut slot = recorder_slot().lock().unwrap();
    if slot.is_some() {
        return Ok(());
    }
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = mic::record_until(stop_c);
        let _ = tx.send(res);
    });
    *slot = Some(ActiveRecording { stop, rx });
    Ok(())
}

pub fn stop_recording() -> Result<Vec<i16>, String> {
    let active = recorder_slot().lock().unwrap().take();
    let Some(rec) = active else {
        return Err("not_recording".into());
    };
    rec.stop.store(true, Ordering::Relaxed);
    rec.rx
        .recv_timeout(Duration::from_secs(4))
        .map_err(|_| "mic_stop_timeout".to_owned())?
}

/* ---------- Transcription Engines ---------- */

fn run_transcription_api(wav_path: &Path, cfg: &AsrConfig) -> Result<String, String> {
    run_transcription_api_media(wav_path, "audio/wav", 30, cfg)
}

fn run_transcription_api_media(
    media_path: &Path,
    mime: &str,
    timeout_secs: u64,
    cfg: &AsrConfig,
) -> Result<String, String> {
    let endpoint = normalize_transcription_url(&cfg.url)?;
    let model = cfg.model.trim();
    if model.is_empty() {
        return Err("missing_asr_model".into());
    }
    let mut curl_cfg = String::new();
    if !cfg.api_key.trim().is_empty() {
        let escaped = cfg.api_key.trim().replace('\\', "\\\\").replace('"', "\\\"");
        curl_cfg.push_str(&format!("header = \"Authorization: Bearer {escaped}\"\n"));
    }

    let mut cmd = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let timeout_str = timeout_secs.to_string();
    cmd.args([
        "-sS",
        "--max-time",
        &timeout_str,
        "-w",
        "\n%{http_code}",
        "-X",
        "POST",
        "-K",
        "-",
        "-F",
        &format!("file=@{};type={mime}", media_path.display()),
        "-F",
        &format!("model={model}"),
        "-F",
        "response_format=json",
    ]);
    let lang = cfg.language.trim().to_ascii_lowercase();
    if lang.len() == 2 && lang.chars().all(|c| c.is_ascii_lowercase()) && lang != "au" {
        cmd.args(["-F", &format!("language={lang}")]);
    }
    cmd.arg(&endpoint)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("curl_spawn_failed: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(curl_cfg.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("curl_wait_failed: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            "asr_network_error".into()
        } else {
            format!("asr_network_error: {}", err.chars().take(160).collect::<String>())
        });
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let (body, code_str) = raw.rsplit_once('\n').unwrap_or((raw.as_ref(), "0"));
    let status: u16 = code_str.trim().parse().unwrap_or(0);
    if !(200..=299).contains(&status) {
        let short: String = body.trim().chars().take(180).collect();
        return Err(format!("asr_http_{status}: {short}"));
    }
    let parsed: Value =
        serde_json::from_str(body).map_err(|_| "asr_invalid_json_response".to_owned())?;
    let text = parsed["text"]
        .as_str()
        .ok_or_else(|| "asr_missing_text".to_owned())?;
    Ok(text.trim().to_owned())
}

fn run_sherpa_offline(wav_path: &Path, cfg: &AsrConfig) -> Result<String, String> {
    let bin = cfg.sherpa_bin.trim();
    if bin.is_empty() {
        return Err("missing_sherpa_bin".into());
    }
    if !Path::new(bin).is_file() {
        return Err("sherpa_bin_not_found".into());
    }
    let model = detect_sherpa_model(Path::new(cfg.sherpa_model_dir.trim()))?;
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let lang = cfg.language.trim().to_ascii_lowercase();
    cmd.arg("--num-threads=2");
    match model {
        SherpaModel::SenseVoice { model, tokens } => {
            cmd.arg(format!("--sense-voice-model={}", model.display()));
            cmd.arg("--sense-voice-use-itn=1");
            if matches!(lang.as_str(), "zh" | "en" | "ja" | "ko" | "yue") {
                cmd.arg(format!("--sense-voice-language={lang}"));
            }
            cmd.arg(format!("--tokens={}", tokens.display()));
        }
        SherpaModel::Whisper {
            encoder,
            decoder,
            tokens,
        } => {
            cmd.arg(format!("--whisper-encoder={}", encoder.display()));
            cmd.arg(format!("--whisper-decoder={}", decoder.display()));
            if lang.len() == 2 && lang != "au" {
                cmd.arg(format!("--whisper-language={lang}"));
            }
            cmd.arg("--whisper-task=transcribe");
            cmd.arg(format!("--tokens={}", tokens.display()));
        }
        SherpaModel::Paraformer { model, tokens } => {
            cmd.arg(format!("--paraformer={}", model.display()));
            cmd.arg(format!("--tokens={}", tokens.display()));
        }
    }
    cmd.arg(wav_path);
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("sherpa_spawn_failed: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        let short: String = stderr.trim().chars().take(180).collect();
        return Err(format!("sherpa_failed: {short}"));
    }
    Ok(parse_sherpa_output(&stdout, &stderr))
}

#[cfg(target_os = "windows")]
fn run_windows_sapi(wav_path: &Path, cfg: &AsrConfig) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let lang = cfg.language.trim().to_ascii_lowercase();
    let script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$lang = $env:AKA_SAPI_LANG
$wav = $env:AKA_SAPI_WAV
$pick = $null
$prefer = [System.Globalization.CultureInfo]::CurrentUICulture.Name
foreach ($r in [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()) {
  $fits = ($lang -eq '' -or $lang -eq 'auto' -or $r.Culture.TwoLetterISOLanguageName.Equals($lang, [System.StringComparison]::OrdinalIgnoreCase))
  if (-not $fits) { continue }
  if ($null -eq $pick -or $r.Culture.Name.Equals($prefer, [System.StringComparison]::OrdinalIgnoreCase)) { $pick = $r }
}
if ($null -eq $pick) { Write-Error 'sapi_no_recognizer'; exit 2 }
$engine = New-Object System.Speech.Recognition.SpeechRecognitionEngine($pick)
$engine.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))
$engine.SetInputToWaveFile($wav)
$parts = New-Object System.Collections.Generic.List[string]
while ($true) {
  $res = $engine.Recognize()
  if ($null -eq $res) { break }
  if ($res.Text) { $parts.Add($res.Text) }
}
$engine.Dispose()
Write-Output ($parts -join '')
"#;
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("AKA_SAPI_LANG", &lang)
        .env("AKA_SAPI_WAV", wav_path)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("sapi_spawn_failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("sapi_no_recognizer") {
            return Err("sapi_no_recognizer_installed".into());
        }
        return Err(format!(
            "sapi_failed: {}",
            err.trim().chars().take(160).collect::<String>()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[cfg(not(target_os = "windows"))]
fn run_windows_sapi(_wav_path: &Path, _cfg: &AsrConfig) -> Result<String, String> {
    Err("sapi_windows_only".into())
}

pub fn transcribe_pcm(pcm: &[i16], cfg: &AsrConfig) -> Result<Value, String> {
    if pcm.len() < MIN_AUDIO_SAMPLES {
        return Ok(json!({ "ok": true, "text": "", "tooShort": true }));
    }
    let started = Instant::now();
    let wav = encode_wav_16k_mono(pcm);
    let tmp = temp_wav_path();
    fs::write(&tmp, &wav).map_err(|_| "asr_temp_write_failed".to_owned())?;
    let res = match cfg.engine.as_str() {
        "api" => run_transcription_api(&tmp, cfg),
        "sherpa" => run_sherpa_offline(&tmp, cfg),
        "sapi" => run_windows_sapi(&tmp, cfg),
        _ => Err("asr_engine_not_native".into()),
    };
    let _ = fs::remove_file(&tmp);
    let text = res?;
    Ok(json!({
        "ok": true,
        "text": text,
        "engine": cfg.engine,
        "durationMs": (pcm.len() as u64 * 1000) / (SAMPLE_RATE as u64),
        "elapsedMs": started.elapsed().as_millis() as u64,
    }))
}

/// Resolves the best non-browser ASR engine available from the user's current `AsrConfig`.
pub fn resolve_file_engine(cfg: &AsrConfig) -> Result<&'static str, String> {
    match cfg.engine.trim() {
        "api" => Ok("api"),
        "sherpa" => Ok("sherpa"),
        "sapi" => Ok("sapi"),
        _ => {
            if !cfg.url.trim().is_empty() && !cfg.model.trim().is_empty() {
                Ok("api")
            } else if !cfg.sherpa_bin.trim().is_empty()
                && Path::new(cfg.sherpa_bin.trim()).is_file()
                && detect_sherpa_model(Path::new(cfg.sherpa_model_dir.trim())).is_ok()
            {
                Ok("sherpa")
            } else {
                #[cfg(target_os = "windows")]
                {
                    Ok("sapi")
                }
                #[cfg(not(target_os = "windows"))]
                {
                    Err("asr_not_configured".into())
                }
            }
        }
    }
}

/// Transcribes a downloaded media file (`.mp4`/`.m4a`/`.wav`) using the resolved ASR engine.
/// If `wav_16k_path` is provided, local engines (`sherpa`/`sapi`) use it directly (chunked for `sherpa`).
pub fn transcribe_media_file(
    media_path: &Path,
    wav_16k_path: Option<&Path>,
    cfg: &AsrConfig,
) -> Result<(String, &'static str), String> {
    let engine = resolve_file_engine(cfg)?;
    match engine {
        "api" => {
            let ext = media_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let mime = match ext.as_str() {
                "mp4" | "m4a" => "audio/mp4",
                "mp3" => "audio/mpeg",
                "wav" => "audio/wav",
                _ => "application/octet-stream",
            };
            match run_transcription_api_media(media_path, mime, 90, cfg) {
                Ok(text) => Ok((text, "api")),
                Err(err) => {
                    if let Some(wav) = wav_16k_path {
                        let text = run_transcription_api_media(wav, "audio/wav", 90, cfg)?;
                        Ok((text, "api"))
                    } else {
                        Err(err)
                    }
                }
            }
        }
        "sherpa" => {
            let wav = wav_16k_path.ok_or_else(|| "wav_extraction_required".to_owned())?;
            let text = transcribe_wav_chunked_sherpa(wav, cfg)?;
            Ok((text, "sherpa"))
        }
        "sapi" => {
            let wav = wav_16k_path.ok_or_else(|| "wav_extraction_required".to_owned())?;
            let text = run_windows_sapi(wav, cfg)?;
            Ok((text, "sapi"))
        }
        _ => Err("asr_not_configured".into()),
    }
}

fn transcribe_wav_chunked_sherpa(wav_path: &Path, cfg: &AsrConfig) -> Result<String, String> {
    let bytes = fs::read(wav_path).map_err(|_| "wav_read_failed".to_owned())?;
    // If <= 30s of 16kHz 16-bit mono PCM (~960 KB), run directly in one pass.
    if bytes.len() <= 44 + (SAMPLE_RATE as usize) * 2 * 30 {
        return run_sherpa_offline(wav_path, cfg);
    }
    let pcm_bytes = extract_wav_data_slice(&bytes).unwrap_or(&bytes[44.min(bytes.len())..]);
    let samples: Vec<i16> = pcm_bytes
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    let chunk_samples = (SAMPLE_RATE as usize) * 25;
    let mut parts = Vec::new();
    for (idx, chunk) in samples.chunks(chunk_samples).take(24).enumerate() {
        if chunk.len() < MIN_AUDIO_SAMPLES {
            continue;
        }
        let chunk_wav = encode_wav_16k_mono(chunk);
        let tmp = std::env::temp_dir().join(format!(
            "aka-douyin-chunk-{}-{idx}.wav",
            std::process::id()
        ));
        fs::write(&tmp, &chunk_wav).map_err(|_| "asr_temp_write_failed".to_owned())?;
        let res = run_sherpa_offline(&tmp, cfg);
        let _ = fs::remove_file(&tmp);
        if let Ok(seg) = res {
            let trimmed = seg.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_owned());
            }
        }
    }
    Ok(parts.join(" "))
}

fn extract_wav_data_slice(wav: &[u8]) -> Option<&[u8]> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        pos += 8;
        if id == b"data" {
            let end = pos.saturating_add(size).min(wav.len());
            return Some(&wav[pos..end]);
        }
        pos = pos.saturating_add(size);
        if size % 2 == 1 {
            pos = pos.saturating_add(1);
        }
    }
    None
}

/// Diagnoses whether the currently selected ASR engine is ready to use without sending user speech.
pub fn check_engine(cfg: &AsrConfig) -> Value {
    match cfg.engine.as_str() {
        "web" => json!({ "ok": true, "engine": "web", "detail": "浏览器 Web Speech 语音输入已就绪" }),
        "api" => match normalize_transcription_url(&cfg.url) {
            Ok(endpoint) if !cfg.model.trim().is_empty() => json!({
                "ok": true,
                "engine": "api",
                "endpoint": endpoint,
                "detail": format!("转写接口配置有效（{endpoint}）")
            }),
            Ok(_) => json!({ "ok": false, "engine": "api", "error": "missing_asr_model" }),
            Err(e) => json!({ "ok": false, "engine": "api", "error": e }),
        },
        "sherpa" => {
            let bin = cfg.sherpa_bin.trim();
            if bin.is_empty() || !Path::new(bin).is_file() {
                return json!({ "ok": false, "engine": "sherpa", "error": "sherpa_bin_not_found" });
            }
            match detect_sherpa_model(Path::new(cfg.sherpa_model_dir.trim())) {
                Ok(m) => {
                    let kind = match m {
                        SherpaModel::SenseVoice { .. } => "SenseVoice",
                        SherpaModel::Whisper { .. } => "Whisper",
                        SherpaModel::Paraformer { .. } => "Paraformer",
                    };
                    json!({ "ok": true, "engine": "sherpa", "modelKind": kind, "detail": format!("Sherpa-ONNX 离线引擎就绪（{kind}）") })
                }
                Err(e) => json!({ "ok": false, "engine": "sherpa", "error": e }),
            }
        }
        "sapi" => {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                let out = Command::new("powershell")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Speech; ([System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers() | ForEach-Object { $_.Culture.Name }) -join ','",
                    ])
                    .creation_flags(0x0800_0000)
                    .stdin(Stdio::null())
                    .output();
                match out {
                    Ok(o) if o.status.success() => {
                        let langs = String::from_utf8_lossy(&o.stdout).trim().to_owned();
                        if langs.is_empty() {
                            json!({ "ok": false, "engine": "sapi", "error": "sapi_no_recognizer_installed" })
                        } else {
                            json!({ "ok": true, "engine": "sapi", "detail": format!("Windows SAPI 离线语音就绪（已安装：{langs}）") })
                        }
                    }
                    _ => json!({ "ok": false, "engine": "sapi", "error": "sapi_unavailable" }),
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                json!({ "ok": false, "engine": "sapi", "error": "sapi_windows_only" })
            }
        }
        _ => json!({ "ok": false, "error": "unknown_asr_engine" }),
    }
}

/* ---------- Global Push-to-Talk Hotkey Watcher ---------- */

static HOTKEY_CONFIG: OnceLock<Mutex<(String, Option<HotkeySpec>)>> = OnceLock::new();
static WATCHER_STARTED: AtomicBool = AtomicBool::new(false);

fn hotkey_slot() -> &'static Mutex<(String, Option<HotkeySpec>)> {
    HOTKEY_CONFIG.get_or_init(|| Mutex::new((String::new(), None)))
}

pub fn set_hotkey(raw: &str) {
    let spec = parse_hotkey(raw);
    let mut guard = hotkey_slot().lock().unwrap();
    *guard = (raw.trim().to_owned(), spec);
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn GetAsyncKeyState(v_key: i32) -> i16;
}

#[cfg(target_os = "windows")]
fn vk_down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

#[cfg(target_os = "windows")]
pub fn start_hotkey_watcher(app: AppHandle) {
    if WATCHER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(move || {
        let mut was_down = false;
        let mut active = false;
        let mut tap_count: u8 = 0;
        let mut press_at = Instant::now();
        let mut last_tap_at: Option<Instant> = None;

        loop {
            thread::sleep(Duration::from_millis(25));
            let (raw, spec) = {
                let g = hotkey_slot().lock().unwrap();
                (g.0.clone(), g.1.clone())
            };
            let Some(spec) = spec else {
                if active {
                    active = false;
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.emit("asr-hotkey", json!({ "phase": "up", "hotkey": raw }));
                    }
                }
                was_down = false;
                tap_count = 0;
                continue;
            };

            let is_down = spec.keys.iter().all(|&vk| vk_down(vk));
            if is_down && !was_down {
                press_at = Instant::now();
                if spec.taps <= 1 {
                    active = true;
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.emit("asr-hotkey", json!({ "phase": "down", "hotkey": raw }));
                    }
                } else {
                    if last_tap_at.is_some_and(|t| t.elapsed() > Duration::from_millis(420)) {
                        tap_count = 0;
                    }
                    if tap_count + 1 >= spec.taps {
                        tap_count = 0;
                        last_tap_at = None;
                        active = true;
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.emit("asr-hotkey", json!({ "phase": "down", "hotkey": raw }));
                        }
                    }
                }
            } else if !is_down && was_down {
                if active {
                    active = false;
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.emit("asr-hotkey", json!({ "phase": "up", "hotkey": raw }));
                    }
                } else if spec.taps > 1 && press_at.elapsed() <= Duration::from_millis(340) {
                    tap_count = tap_count.saturating_add(1);
                    last_tap_at = Some(Instant::now());
                } else {
                    tap_count = 0;
                }
            }
            was_down = is_down;
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub fn start_hotkey_watcher(_app: AppHandle) {
    let _ = WATCHER_STARTED.swap(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hotkey_handles_single_combo_taps_and_off() {
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("off"), None);
        assert_eq!(
            parse_hotkey("RightAlt"),
            Some(HotkeySpec {
                keys: vec![0xA5],
                taps: 1
            })
        );
        assert_eq!(
            parse_hotkey("LeftAlt*2"),
            Some(HotkeySpec {
                keys: vec![0xA4],
                taps: 2
            })
        );
        assert_eq!(
            parse_hotkey("Ctrl+Space"),
            Some(HotkeySpec {
                keys: vec![0x11, 0x20],
                taps: 1
            })
        );
        assert_eq!(
            parse_hotkey("F8"),
            Some(HotkeySpec {
                keys: vec![0x77],
                taps: 1
            })
        );
        assert_eq!(parse_hotkey("UnknownKey"), None);
    }

    #[test]
    fn encode_wav_produces_valid_16k_mono_header() {
        let pcm = vec![0i16, 1000, -1000, 32767];
        let wav = encode_wav_16k_mono(&pcm);
        assert_eq!(wav.len(), 44 + pcm.len() * 2);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 8);
    }

    #[test]
    fn normalize_transcription_url_appends_path_and_blocks_plain_remote_http() {
        assert_eq!(
            normalize_transcription_url("https://api.example.com/v1").unwrap(),
            "https://api.example.com/v1/audio/transcriptions"
        );
        assert_eq!(
            normalize_transcription_url("https://api.example.com/v1/audio/transcriptions").unwrap(),
            "https://api.example.com/v1/audio/transcriptions"
        );
        assert_eq!(
            normalize_transcription_url("http://127.0.0.1:8000/v1").unwrap(),
            "http://127.0.0.1:8000/v1/audio/transcriptions"
        );
        assert!(normalize_transcription_url("http://example.com/v1").is_err());
    }

    #[test]
    fn parse_sherpa_output_prefers_json_text_over_logs() {
        let stderr = "----\n/tmp/a.wav\n{\"text\": \"你好，Aka\", \"timestamps\": []}\n----";
        assert_eq!(parse_sherpa_output("", stderr), "你好，Aka");
    }

    #[test]
    fn detect_sherpa_model_identifies_sensevoice_and_whisper() {
        let dir = std::env::temp_dir().join(format!("aka-sherpa-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tokens.txt"), "a 0\n").unwrap();
        fs::write(dir.join("model.int8.onnx"), b"stub").unwrap();
        assert!(matches!(
            detect_sherpa_model(&dir).unwrap(),
            SherpaModel::SenseVoice { .. }
        ));
        let _ = fs::remove_dir_all(&dir);

        let wdir = std::env::temp_dir().join(format!("aka-whisper-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&wdir);
        fs::create_dir_all(&wdir).unwrap();
        fs::write(wdir.join("small-tokens.txt"), "a 0\n").unwrap();
        fs::write(wdir.join("small-encoder.int8.onnx"), b"stub").unwrap();
        fs::write(wdir.join("small-decoder.int8.onnx"), b"stub").unwrap();
        assert!(matches!(
            detect_sherpa_model(&wdir).unwrap(),
            SherpaModel::Whisper { .. }
        ));
        let _ = fs::remove_dir_all(&wdir);
    }
}
