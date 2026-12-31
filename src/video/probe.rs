use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::config::EncoderPreference;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeResult {
    pub ffmpeg_path: Option<PathBuf>,
    pub ffmpeg_version: Option<String>,
    pub available_encoders: Vec<String>,
    pub active_encoder: String,
    pub audio_devices: Vec<String>,
    pub loopback_device: Option<String>,
    pub probed: bool,
}

impl ProbeResult {
    pub fn is_ffmpeg_available(&self) -> bool {
        self.ffmpeg_path.is_some()
    }

    pub fn resolve_encoder(&self, pref: EncoderPreference) -> &'static str {
        let has = |name: &str| self.available_encoders.iter().any(|e| e == name);
        match pref {
            EncoderPreference::Auto => {
                if has("h264_nvenc") {
                    "h264_nvenc"
                } else if has("h264_amf") {
                    "h264_amf"
                } else if has("h264_qsv") {
                    "h264_qsv"
                } else {
                    "libx264"
                }
            }
            EncoderPreference::Nvenc if has("h264_nvenc") => "h264_nvenc",
            EncoderPreference::Amf if has("h264_amf") => "h264_amf",
            EncoderPreference::Qsv if has("h264_qsv") => "h264_qsv",
            EncoderPreference::CpuX264 => "libx264",
            // Fall back safely if user selected a hardware encoder not available on this GPU.
            _ => "libx264",
        }
    }
}

pub fn apply_no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Discovers FFmpeg, tests available H.264 GPU encoders, and enumerates DirectShow audio devices.
pub fn probe_system(ffmpeg_override: Option<&Path>) -> ProbeResult {
    let Some(ffmpeg_path) = find_ffmpeg(ffmpeg_override) else {
        return ProbeResult {
            active_encoder: "libx264".to_string(),
            probed: true,
            ..Default::default()
        };
    };

    let version = probe_version(&ffmpeg_path);
    let listed = list_encoders(&ffmpeg_path);
    let mut available_encoders = Vec::new();

    for candidate in ["h264_nvenc", "h264_amf", "h264_qsv"] {
        if listed.iter().any(|e| e == candidate) && test_encoder_usable(&ffmpeg_path, candidate) {
            available_encoders.push(candidate.to_string());
        }
    }
    if listed.iter().any(|e| e == "libx264") || available_encoders.is_empty() {
        available_encoders.push("libx264".to_string());
    }

    let audio_devices = list_audio_devices(&ffmpeg_path);
    let loopback_device = detect_loopback_device(&audio_devices);

    let mut result = ProbeResult {
        ffmpeg_path: Some(ffmpeg_path),
        ffmpeg_version: version,
        available_encoders,
        active_encoder: "libx264".to_string(),
        audio_devices,
        loopback_device,
        probed: true,
    };
    result.active_encoder = result.resolve_encoder(EncoderPreference::Auto).to_string();
    result
}

pub fn find_ffmpeg(ffmpeg_override: Option<&Path>) -> Option<PathBuf> {
    if let Some(custom) = ffmpeg_override {
        if !custom.as_os_str().is_empty() && custom.exists() && check_ffmpeg_binary(custom) {
            return Some(custom.to_path_buf());
        }
    }
    let path_bin = Path::new("ffmpeg");
    if check_ffmpeg_binary(path_bin) {
        return Some(PathBuf::from("ffmpeg"));
    }
    #[cfg(windows)]
    {
        let exe_bin = Path::new("ffmpeg.exe");
        if check_ffmpeg_binary(exe_bin) {
            return Some(PathBuf::from("ffmpeg.exe"));
        }
    }
    None
}

fn check_ffmpeg_binary(bin: &Path) -> bool {
    let mut cmd = Command::new(bin);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    apply_no_window(&mut cmd);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

fn probe_version(ffmpeg: &Path) -> Option<String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    apply_no_window(&mut cmd);
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().next().map(|l| l.trim().to_string())
}

fn list_encoders(ffmpeg: &Path) -> Vec<String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    apply_no_window(&mut cmd);
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    parse_encoder_list(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_encoder_list(stdout: &str) -> Vec<String> {
    let mut encoders = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        let mut parts = trimmed.split_whitespace();
        let Some(flags) = parts.next() else {
            continue;
        };
        if flags.len() == 6 && flags.starts_with('V') {
            if let Some(name) = parts.next() {
                if matches!(name, "h264_nvenc" | "h264_amf" | "h264_qsv" | "libx264") {
                    encoders.push(name.to_string());
                }
            }
        }
    }
    encoders
}

/// Runs a fast 1-frame null encode to verify hardware driver availability (e.g., NVENC/AMF/QSV).
fn test_encoder_usable(ffmpeg: &Path, encoder: &str) -> bool {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=256x256:r=30",
        "-frames:v",
        "1",
        "-c:v",
        encoder,
        "-f",
        "null",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    apply_no_window(&mut cmd);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

fn list_audio_devices(ffmpeg: &Path) -> Vec<String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-list_devices",
        "true",
        "-f",
        "dshow",
        "-i",
        "dummy",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null());
    apply_no_window(&mut cmd);
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    parse_dshow_audio_devices(&String::from_utf8_lossy(&out.stderr))
}

/// Parses FFmpeg DirectShow stderr output (supports both FFmpeg 5/6/7 inline `(audio)` tags
/// and legacy `"DirectShow audio devices"` sections).
pub fn parse_dshow_audio_devices(stderr: &str) -> Vec<String> {
    let mut devices = Vec::new();
    let mut in_audio_section = false;

    for line in stderr.lines() {
        if line.contains("Alternative name") {
            continue;
        }
        if line.contains("DirectShow audio devices") {
            in_audio_section = true;
            continue;
        }
        if line.contains("DirectShow video devices") {
            in_audio_section = false;
            continue;
        }

        let is_inline_audio = line.contains("(audio)");
        if (in_audio_section || is_inline_audio) && line.contains('"') {
            if let Some(first_q) = line.find('"') {
                let rest = &line[first_q + 1..];
                if let Some(second_q) = rest.find('"') {
                    let name = rest[..second_q].trim();
                    if !name.is_empty() && !devices.iter().any(|d| d == name) {
                        devices.push(name.to_string());
                    }
                }
            }
        }
    }
    devices
}

pub fn detect_loopback_device(devices: &[String]) -> Option<String> {
    let keywords = [
        "virtual-audio-capturer",
        "stereo mix",
        "loopback",
        "cable output",
        "what u hear",
    ];
    for kw in keywords {
        if let Some(found) = devices.iter().find(|d| d.to_ascii_lowercase().contains(kw)) {
            return Some(found.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_dshow_audio_devices_modern_and_legacy() {
        let modern = r#"
[dshow @ 0000] "Integrated Webcam" (video)
[dshow @ 0000]   Alternative name "@device_pnp_foo"
[dshow @ 0000] "Microphone Array (Realtek(R) Audio)" (audio)
[dshow @ 0000]   Alternative name "@device_cm_bar"
[dshow @ 0000] "Stereo Mix (Realtek(R) Audio)" (audio)
"#;
        let devs = parse_dshow_audio_devices(modern);
        assert_eq!(
            devs,
            vec![
                "Microphone Array (Realtek(R) Audio)".to_string(),
                "Stereo Mix (Realtek(R) Audio)".to_string(),
            ]
        );
        assert_eq!(
            detect_loopback_device(&devs).as_deref(),
            Some("Stereo Mix (Realtek(R) Audio)")
        );

        let legacy = r#"
DirectShow video devices
 "OBS Virtual Camera"
DirectShow audio devices
 "USB Condenser Mic"
 "virtual-audio-capturer"
"#;
        let devs_legacy = parse_dshow_audio_devices(legacy);
        assert_eq!(devs_legacy.len(), 2);
        assert_eq!(
            detect_loopback_device(&devs_legacy).as_deref(),
            Some("virtual-audio-capturer")
        );
    }

    #[test]
    fn parse_encoder_list_extracts_h264_encoders() {
        let output = r#"
 V....D libx264              libx264 H.264 / AVC
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder
 V....D h264_qsv             H.264 / AVC / Intel Quick Sync Video
 A....D aac                  AAC
"#;
        let parsed = parse_encoder_list(output);
        assert_eq!(parsed, vec!["libx264", "h264_nvenc", "h264_qsv"]);
    }

    #[test]
    fn resolve_encoder_priority_and_fallback() {
        let mut probe = ProbeResult {
            ffmpeg_path: Some(PathBuf::from("ffmpeg")),
            available_encoders: vec!["h264_qsv".to_string(), "libx264".to_string()],
            ..Default::default()
        };
        assert_eq!(probe.resolve_encoder(EncoderPreference::Auto), "h264_qsv");
        assert_eq!(probe.resolve_encoder(EncoderPreference::Nvenc), "libx264");
        probe.available_encoders.push("h264_amf".to_string());
        assert_eq!(probe.resolve_encoder(EncoderPreference::Auto), "h264_amf");
        probe.available_encoders.push("h264_nvenc".to_string());
        assert_eq!(probe.resolve_encoder(EncoderPreference::Auto), "h264_nvenc");
    }
}
