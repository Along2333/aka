//! Douyin share link metadata resolution, audio extraction, and speech-to-text transcription.
//! Reuses the user's configured ASR engine (`api`, `sherpa`, or `sapi`) and never attempts to
//! bypass platform CAPTCHA or login verification gates.
use crate::asr;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

const MOBILE_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
const MAX_MEDIA_BYTES: u64 = 50 * 1024 * 1024;
const MAX_DURATION_SECS: u64 = 600;
const MAX_TRANSCRIPT_CHARS: usize = 6000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DouyinVideoInfo {
    pub video_id: String,
    pub title: String,
    pub author: String,
    pub duration_sec: u64,
    pub play_url: Option<String>,
}

fn host_matches(host: &str, suffixes: &[&str]) -> bool {
    let h = host.trim().to_ascii_lowercase();
    suffixes
        .iter()
        .any(|s| h == *s || h.ends_with(&format!(".{s}")))
}

fn is_douyin_page_host(host: &str) -> bool {
    host_matches(host, &["douyin.com", "iesdouyin.com"])
}

fn is_allowed_media_host(host: &str) -> bool {
    host_matches(
        host,
        &[
            "douyin.com",
            "iesdouyin.com",
            "douyinvod.com",
            "douyinpic.com",
            "snssdk.com",
            "amemv.com",
            "byteimg.com",
            "ibytedtos.com",
            "zjcdn.com",
            "bytedance.com",
            "bytecdn.cn",
            "volccdn.com",
        ],
    )
}

/// Extracts the first valid Douyin URL from raw user text or share copy.
pub fn extract_douyin_url(raw: &str) -> Option<String> {
    let mut rest = raw;
    while let Some(pos) = rest.find("http://").or_else(|| rest.find("https://")) {
        let candidate_slice = &rest[pos..];
        let end = candidate_slice
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '"' | '\'' | '<' | '>' | '`' | '，' | '。' | '！' | '？' | '）' | '】' | '」' | ')' | ']'
                    )
            })
            .unwrap_or(candidate_slice.len());
        let token = &candidate_slice[..end];
        if let Ok(mut parsed) = tauri::Url::parse(token) {
            if parsed.scheme() == "http" {
                let _ = parsed.set_scheme("https");
            }
            if parsed.scheme() == "https"
                && parsed.host_str().is_some_and(is_douyin_page_host)
            {
                return Some(parsed.to_string());
            }
        }
        rest = &candidate_slice[end.max(1)..];
    }
    None
}

/// Extracts a numeric Douyin video/note ID from a canonical or share URL.
pub fn extract_video_id(url: &str) -> Option<String> {
    let parsed = tauri::Url::parse(url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "modal_id" && v.len() >= 10 && v.chars().all(|c| c.is_ascii_digit()) {
            return Some(v.into_owned());
        }
    }
    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    for (i, seg) in segments.iter().enumerate() {
        if matches!(*seg, "video" | "note") {
            if let Some(next) = segments.get(i + 1) {
                if next.len() >= 10 && next.chars().all(|c| c.is_ascii_digit()) {
                    return Some((*next).to_owned());
                }
            }
        }
    }
    None
}

fn extract_balanced_json(input: &str) -> Option<&str> {
    let start = input.find('{')?;
    let bytes = input.as_bytes();
    let mut depth: usize = 0;
    let mut in_str = false;
    let mut escaped = false;
    for (idx, &b) in bytes[start..].iter().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&input[start..start + idx + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parses `window._ROUTER_DATA` from an `iesdouyin.com/share/video/<id>/` HTML page.
pub fn parse_router_data(html: &str) -> Result<DouyinVideoInfo, String> {
    let marker_pos = html.find("window._ROUTER_DATA");
    let Some(pos) = marker_pos else {
        let lower = html.to_ascii_lowercase();
        if lower.contains("verifycenter")
            || lower.contains("captcha")
            || html.contains("验证码")
            || html.contains("滑动拼图")
        {
            return Err("douyin_verification_required".into());
        }
        return Err("douyin_metadata_not_found".into());
    };
    let after = &html[pos..];
    let eq = after
        .find('=')
        .ok_or_else(|| "douyin_router_data_malformed".to_owned())?;
    let json_slice = extract_balanced_json(&after[eq + 1..])
        .ok_or_else(|| "douyin_router_data_truncated".to_owned())?;
    let root: Value =
        serde_json::from_str(json_slice).map_err(|_| "douyin_router_data_invalid_json".to_owned())?;

    let loader = root["loaderData"]
        .as_object()
        .ok_or_else(|| "douyin_loader_data_missing".to_owned())?;
    let item = loader
        .values()
        .find_map(|page| page["videoInfoRes"]["item_list"][0].as_object())
        .ok_or_else(|| "douyin_video_item_missing".to_owned())?;

    let video_id = item
        .get("aweme_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let title = item
        .get("desc")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let author = item
        .get("author")
        .and_then(|a| a["nickname"].as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    let duration_ms = item
        .get("duration")
        .and_then(Value::as_u64)
        .or_else(|| item.get("video").and_then(|v| v["duration"].as_u64()))
        .unwrap_or(0);
    let duration_sec = (duration_ms + 500) / 1000;

    let video_url = item
        .get("video")
        .and_then(|v| v["play_addr"]["url_list"].as_array())
        .and_then(|arr| arr.iter().find_map(Value::as_str))
        .map(|u| u.replace("/playwm/", "/play/"));
    let music_url = item
        .get("music")
        .and_then(|m| m["play_url"]["url_list"].as_array())
        .and_then(|arr| arr.iter().find_map(Value::as_str))
        .map(str::to_owned);
    let play_url = video_url.or(music_url).and_then(|u| {
        let mut parsed = tauri::Url::parse(&u).ok()?;
        if parsed.scheme() == "http" {
            let _ = parsed.set_scheme("https");
        }
        if parsed.scheme() == "https" && parsed.host_str().is_some_and(is_allowed_media_host) {
            Some(parsed.to_string())
        } else {
            None
        }
    });

    Ok(DouyinVideoInfo {
        video_id,
        title,
        author,
        duration_sec,
        play_url,
    })
}

fn curl_cmd() -> Command {
    let mut cmd = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn resolve_short_link(url: &str) -> Result<String, String> {
    let null_sink = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let out = curl_cmd()
        .args([
            "-sS",
            "-L",
            "--max-redirs",
            "5",
            "--max-time",
            "15",
            "-A",
            MOBILE_UA,
            "-o",
            null_sink,
            "-w",
            "%{url_effective}",
            url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("douyin_redirect_failed: {e}"))?;
    if !out.status.success() {
        return Err("douyin_redirect_network_error".into());
    }
    let effective = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let parsed =
        tauri::Url::parse(&effective).map_err(|_| "douyin_invalid_redirect_url".to_owned())?;
    if parsed.scheme() != "https" || !parsed.host_str().is_some_and(is_douyin_page_host) {
        return Err("douyin_unexpected_redirect_host".into());
    }
    Ok(effective)
}

fn fetch_share_html(video_id: &str) -> Result<String, String> {
    let share_url = format!("https://www.iesdouyin.com/share/video/{video_id}/");
    let out = curl_cmd()
        .args([
            "-sS",
            "-L",
            "--max-redirs",
            "3",
            "--max-time",
            "20",
            "-A",
            MOBILE_UA,
            "-H",
            "Accept-Language: zh-CN,zh;q=0.9",
            &share_url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("douyin_fetch_failed: {e}"))?;
    if !out.status.success() {
        return Err("douyin_fetch_network_error".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn download_media(url: &str, dest: &Path) -> Result<u64, String> {
    let max_size_str = MAX_MEDIA_BYTES.to_string();
    let out = curl_cmd()
        .args([
            "-sS",
            "-L",
            "--max-redirs",
            "5",
            "--max-time",
            "45",
            "--max-filesize",
            &max_size_str,
            "-A",
            MOBILE_UA,
            "-H",
            "Referer: https://www.iesdouyin.com/",
            "-o",
        ])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("douyin_download_failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let short: String = err.trim().chars().take(160).collect();
        return Err(format!("douyin_download_error: {short}"));
    }
    let size = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    if size < 1024 {
        return Err("douyin_media_empty".into());
    }
    if size > MAX_MEDIA_BYTES {
        return Err("douyin_media_too_large".into());
    }
    Ok(size)
}

fn find_ffmpeg(extra_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = extra_dir {
        let cand = dir.join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
        if cand.is_file() {
            return Some(cand);
        }
    }
    let probe = Command::new("ffmpeg")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if probe.is_ok_and(|s| s.success()) {
        return Some(PathBuf::from("ffmpeg"));
    }
    None
}

fn extract_wav_via_ffmpeg(ffmpeg: &Path, input: &Path, output: &Path) -> Result<(), String> {
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .args(["-y", "-v", "error", "-i"])
        .arg(input)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "wav"])
        .arg(output)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg_spawn_failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "ffmpeg_failed: {}",
            err.trim().chars().take(160).collect::<String>()
        ));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn extract_wav_via_media_foundation(input: &Path, output: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let script = r#"
$ErrorActionPreference = 'Stop'
$src = @'
using System;
using System.IO;
using System.Runtime.InteropServices;

public static class MfAudioExtractor {
    private static readonly Guid MF_MT_MAJOR_TYPE = new Guid("48eba18e-f8c9-4687-bf11-0a74c9f96a8f");
    private static readonly Guid MF_MT_SUBTYPE = new Guid("f7e34c9a-42e8-4714-b74b-cb29d72c35e5");
    private static readonly Guid MF_MT_AUDIO_NUM_CHANNELS = new Guid("37e48bf5-645e-4c5b-89de-ada9e29b696a");
    private static readonly Guid MF_MT_AUDIO_SAMPLES_PER_SECOND = new Guid("5faeeae7-0290-4c31-9e8a-c534f68d9dba");
    private static readonly Guid MF_MT_AUDIO_BITS_PER_SAMPLE = new Guid("f2deb57f-40fa-4764-aa33-ed4f2d1ff669");
    private static readonly Guid MFMediaType_Audio = new Guid("73647561-0000-0010-8000-00aa00389b71");
    private static readonly Guid MFAudioFormat_PCM = new Guid("00000001-0000-0010-8000-00aa00389b71");
    private const uint MF_SOURCE_READER_FIRST_AUDIO_STREAM = 0xFFFFFFFD;
    private const uint MF_SOURCE_READER_ALL_STREAMS = 0xFFFFFFFE;

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("2cd2d921-c447-44a7-a13c-4adabfc247e3")]
    private interface IMFAttributes {
        void _0(); void _1(); void _2(); void _3(); void _4(); void _5(); void _6(); void _7(); void _8(); void _9();
        void _10(); void _11(); void _12(); void _13(); void _14(); void _15(); void _16(); void _17();
        void SetUINT32(ref Guid guidKey, uint unValue);
        void _19(); void _20();
        void SetGUID(ref Guid guidKey, ref Guid guidValue);
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("44ae0fa8-ea31-4109-8d2e-4cae4997c555")]
    private interface IMFMediaType : IMFAttributes {}

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("045FA593-8799-42b8-BC8D-8968C6453507")]
    private interface IMFMediaBuffer {
        void Lock(out IntPtr ppbBuffer, out uint pcbMaxLength, out uint pcbCurrentLength);
        void Unlock();
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("c40a00f2-b93a-4d80-ae8c-5a1c634f58e4")]
    private interface IMFSample : IMFAttributes {
        void _22(); void _23(); void _24(); void _25(); void _26(); void _27(); void _28(); void _29(); void _30();
        void ConvertToContiguousBuffer(out IMFMediaBuffer ppBuffer);
    }

    [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("70ae66f2-c809-4e4f-8915-bdcb406b7993")]
    private interface IMFSourceReader {
        void _0();
        void SetStreamSelection(uint dwStreamIndex, [MarshalAs(UnmanagedType.Bool)] bool fSelected);
        void _2(); void _3();
        void SetCurrentMediaType(uint dwStreamIndex, IntPtr pdwReserved, IMFMediaType pMediaType);
        void _5(); void _6();
        void ReadSample(uint dwStreamIndex, uint dwControlFlags, out uint pdwActualStreamIndex, out uint pdwStreamFlags, out long pllTimestamp, out IMFSample ppSample);
    }

    [DllImport("mfplat.dll", PreserveSig = false)]
    private static extern void MFStartup(uint version, uint dwFlags);
    [DllImport("mfplat.dll", PreserveSig = false)]
    private static extern void MFShutdown();
    [DllImport("mfplat.dll", PreserveSig = false)]
    private static extern void MFCreateMediaType(out IMFMediaType ppMFType);
    [DllImport("mfreadwrite.dll", PreserveSig = false, CharSet = CharSet.Unicode)]
    private static extern void MFCreateSourceReaderFromURL(string pwszURL, IntPtr pAttributes, out IMFSourceReader ppSourceReader);

    public static void ExtractWav16kMono(string inputPath, string outputPath) {
        MFStartup(0x00020070, 0);
        try {
            IMFSourceReader reader;
            MFCreateSourceReaderFromURL(inputPath, IntPtr.Zero, out reader);
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS, false);
            reader.SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM, true);

            IMFMediaType mediaType;
            MFCreateMediaType(out mediaType);
            Guid gMajor = MF_MT_MAJOR_TYPE, gAudio = MFMediaType_Audio;
            Guid gSub = MF_MT_SUBTYPE, gPcm = MFAudioFormat_PCM;
            Guid gCh = MF_MT_AUDIO_NUM_CHANNELS, gSr = MF_MT_AUDIO_SAMPLES_PER_SECOND, gBps = MF_MT_AUDIO_BITS_PER_SAMPLE;
            mediaType.SetGUID(ref gMajor, ref gAudio);
            mediaType.SetGUID(ref gSub, ref gPcm);
            mediaType.SetUINT32(ref gCh, 1);
            mediaType.SetUINT32(ref gSr, 16000);
            mediaType.SetUINT32(ref gBps, 16);
            reader.SetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM, IntPtr.Zero, mediaType);

            using (var pcm = new MemoryStream()) {
                while (true) {
                    uint idx, flags;
                    long ts;
                    IMFSample sample;
                    reader.ReadSample(MF_SOURCE_READER_FIRST_AUDIO_STREAM, 0, out idx, out flags, out ts, out sample);
                    if ((flags & 2) != 0) break; // MF_SOURCE_READERF_ENDOFSTREAM
                    if (sample == null) continue;
                    IMFMediaBuffer buf;
                    sample.ConvertToContiguousBuffer(out buf);
                    IntPtr ptr;
                    uint maxLen, curLen;
                    buf.Lock(out ptr, out maxLen, out curLen);
                    try {
                        if (curLen > 0) {
                            byte[] chunk = new byte[curLen];
                            Marshal.Copy(ptr, chunk, 0, (int)curLen);
                            pcm.Write(chunk, 0, chunk.Length);
                        }
                    } finally {
                        buf.Unlock();
                        Marshal.ReleaseComObject(buf);
                        Marshal.ReleaseComObject(sample);
                    }
                    if (pcm.Length > 16000 * 2 * 600) break;
                }
                byte[] raw = pcm.ToArray();
                using (var fs = File.Create(outputPath))
                using (var bw = new BinaryWriter(fs)) {
                    bw.Write(System.Text.Encoding.ASCII.GetBytes("RIFF"));
                    bw.Write((uint)(36 + raw.Length));
                    bw.Write(System.Text.Encoding.ASCII.GetBytes("WAVE"));
                    bw.Write(System.Text.Encoding.ASCII.GetBytes("fmt "));
                    bw.Write((uint)16);
                    bw.Write((ushort)1);
                    bw.Write((ushort)1);
                    bw.Write((uint)16000);
                    bw.Write((uint)32000);
                    bw.Write((ushort)2);
                    bw.Write((ushort)16);
                    bw.Write(System.Text.Encoding.ASCII.GetBytes("data"));
                    bw.Write((uint)raw.Length);
                    bw.Write(raw);
                }
            }
            Marshal.ReleaseComObject(mediaType);
            Marshal.ReleaseComObject(reader);
        } finally {
            MFShutdown();
        }
    }
}
'@
Add-Type -TypeDefinition $src -Language CSharp
[MfAudioExtractor]::ExtractWav16kMono($env:AKA_MF_IN, $env:AKA_MF_OUT)
"#;
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("AKA_MF_IN", input)
        .env("AKA_MF_OUT", output)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("mf_spawn_failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "mf_extract_failed: {}",
            err.trim().chars().take(180).collect::<String>()
        ));
    }
    Ok(())
}

fn extract_wav_16k_mono(input: &Path, output: &Path, extra_bin_dir: Option<&Path>) -> Result<(), String> {
    if let Some(ffmpeg) = find_ffmpeg(extra_bin_dir) {
        return extract_wav_via_ffmpeg(&ffmpeg, input, output);
    }
    #[cfg(target_os = "windows")]
    {
        extract_wav_via_media_foundation(input, output)
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("ffmpeg_not_found".into())
    }
}

/// Resolves a Douyin share link or video URL, extracts audio, and runs speech-to-text.
pub fn transcribe_douyin_link(raw: &str, cfg: &asr::AsrConfig) -> Value {
    let Some(input_url) = extract_douyin_url(raw) else {
        return json!({
            "ok": false,
            "error": "invalid_douyin_url",
            "hint": "Provide a valid Douyin link (v.douyin.com or www.douyin.com/video/...)."
        });
    };

    let resolved_url = if extract_video_id(&input_url).is_some() {
        input_url.clone()
    } else {
        match resolve_short_link(&input_url) {
            Ok(u) => u,
            Err(e) => return json!({ "ok": false, "error": e, "url": input_url }),
        }
    };

    let Some(video_id) = extract_video_id(&resolved_url) else {
        return json!({
            "ok": false,
            "error": "douyin_video_id_not_found",
            "url": resolved_url
        });
    };

    let html = match fetch_share_html(&video_id) {
        Ok(h) => h,
        Err(e) => return json!({ "ok": false, "error": e, "videoId": video_id }),
    };

    let info = match parse_router_data(&html) {
        Ok(i) => i,
        Err(e) => {
            let hint = if e == "douyin_verification_required" {
                "该抖音链接触发了平台安全验证，请先在浏览器中手动打开确认。"
            } else {
                "未能从该抖音页面解析到视频信息（可能是私密视频、已删除或图文限制）。"
            };
            return json!({
                "ok": false,
                "error": e,
                "videoId": video_id,
                "url": format!("https://www.douyin.com/video/{video_id}"),
                "hint": hint
            });
        }
    };

    let canonical_url = format!("https://www.douyin.com/video/{video_id}");
    if info.duration_sec > MAX_DURATION_SECS {
        return json!({
            "ok": true,
            "url": canonical_url,
            "videoId": video_id,
            "author": info.author,
            "title": info.title,
            "durationSec": info.duration_sec,
            "transcript": "",
            "asrError": "video_too_long",
            "hint": "视频超过 10 分钟，已仅提取标题与作者信息。",
            "untrusted_web_content": true
        });
    }

    let Some(play_url) = info.play_url.as_deref() else {
        return json!({
            "ok": true,
            "url": canonical_url,
            "videoId": video_id,
            "author": info.author,
            "title": info.title,
            "durationSec": info.duration_sec,
            "transcript": "",
            "asrError": "no_audio_stream",
            "hint": "该内容未包含可下载音频流，仅返回标题与作者。",
            "untrusted_web_content": true
        });
    };

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let media_path = std::env::temp_dir().join(format!("aka-douyin-{}-{stamp}.mp4", std::process::id()));
    let wav_path = std::env::temp_dir().join(format!("aka-douyin-{}-{stamp}.wav", std::process::id()));

    if let Err(e) = download_media(play_url, &media_path) {
        let _ = fs::remove_file(&media_path);
        return json!({
            "ok": true,
            "url": canonical_url,
            "videoId": video_id,
            "author": info.author,
            "title": info.title,
            "durationSec": info.duration_sec,
            "transcript": "",
            "asrError": e,
            "hint": "已获取视频标题与作者，但音频下载失败。",
            "untrusted_web_content": true
        });
    }

    let engine_choice = asr::resolve_file_engine(cfg);
    let need_wav = !matches!(engine_choice, Ok("api"));
    let extra_bin_dir = Path::new(cfg.sherpa_bin.trim()).parent();
    let wav_ready = if need_wav {
        extract_wav_16k_mono(&media_path, &wav_path, extra_bin_dir)
    } else {
        Ok(())
    };

    let asr_result = match wav_ready {
        Ok(()) => asr::transcribe_media_file(
            &media_path,
            need_wav.then_some(wav_path.as_path()),
            cfg,
        ),
        Err(e) => Err(e),
    };

    let _ = fs::remove_file(&media_path);
    let _ = fs::remove_file(&wav_path);

    match asr_result {
        Ok((raw_text, engine)) => {
            let transcript: String = raw_text.trim().chars().take(MAX_TRANSCRIPT_CHARS).collect();
            json!({
                "ok": true,
                "url": canonical_url,
                "videoId": video_id,
                "author": info.author,
                "title": info.title,
                "durationSec": info.duration_sec,
                "transcript": transcript,
                "engine": engine,
                "untrusted_web_content": true
            })
        }
        Err(e) => json!({
            "ok": true,
            "url": canonical_url,
            "videoId": video_id,
            "author": info.author,
            "title": info.title,
            "durationSec": info.duration_sec,
            "transcript": "",
            "asrError": e,
            "hint": "已获取视频标题与作者，但语音识别失败；请检查「设置 -> 语音识别」中的本地 Sherpa 或云端转写 API 配置。",
            "untrusted_web_content": true
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_douyin_url_and_video_id_from_share_copy_and_rejects_non_douyin() {
        let share = "4.89 复制打开抖音，看看【测试作品】 https://v.douyin.com/iRNBho6u/ 03/12";
        assert_eq!(
            extract_douyin_url(share).as_deref(),
            Some("https://v.douyin.com/iRNBho6u/")
        );
        let direct = "https://www.douyin.com/video/7412345678901234567?from=share";
        assert_eq!(
            extract_video_id(direct).as_deref(),
            Some("7412345678901234567")
        );
        let modal = "https://www.douyin.com/discover?modal_id=7412345678901234567";
        assert_eq!(
            extract_video_id(modal).as_deref(),
            Some("7412345678901234567")
        );
        assert!(extract_douyin_url("https://example.com/video/1234567890123").is_none());
        assert!(extract_douyin_url("http://127.0.0.1:8080/douyin.com").is_none());
    }

    #[test]
    fn parses_router_data_and_upgrades_playwm_to_play() {
        let html = r#"<html><script>window._ROUTER_DATA = {"loaderData":{"video_(id)/page":{"videoInfoRes":{"item_list":[{"aweme_id":"7412345678901234567","desc":"教大家三分钟学会做蛋炒饭","duration":45200,"author":{"nickname":"小厨师"},"video":{"play_addr":{"url_list":["https://aweme.snssdk.com/aweme/v1/playwm/?video_id=abc"]}}}]}}}};</script></html>"#;
        let info = parse_router_data(html).unwrap();
        assert_eq!(info.video_id, "7412345678901234567");
        assert_eq!(info.title, "教大家三分钟学会做蛋炒饭");
        assert_eq!(info.author, "小厨师");
        assert_eq!(info.duration_sec, 45);
        assert_eq!(
            info.play_url.as_deref(),
            Some("https://aweme.snssdk.com/aweme/v1/play/?video_id=abc")
        );
    }

    #[test]
    fn detects_captcha_gate_without_bypass() {
        let html = "<html><body>请完成滑动拼图验证码 verifycenter</body></html>";
        assert_eq!(
            parse_router_data(html).unwrap_err(),
            "douyin_verification_required"
        );
    }
}
