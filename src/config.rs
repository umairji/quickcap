use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Local;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub hotkeys: HotkeyConfig,
    pub capture: CaptureConfig,
    pub video: VideoConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub start_with_windows: bool,
    pub show_toast_notifications: bool,
    pub toast_duration_secs: f32,
    pub max_history_items: usize,
    pub save_dir_screenshots: PathBuf,
    pub save_dir_videos: PathBuf,
    pub filename_template: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub fullscreen: String,
    pub region: String,
    pub record_toggle: String,
    pub record_region: String,
    pub ocr_region: String,
    pub active_window: String,
    pub delayed_region: String,
    pub save_replay: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG (Lossless)",
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP",
        }
    }

    pub fn all() -> &'static [Self] {
        &[Self::Png, Self::Jpeg, Self::Webp]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureConfig {
    pub default_format: ImageFormat,
    pub jpeg_quality: u8,
    pub auto_copy_to_clipboard: bool,
    pub auto_save_to_disk: bool,
    pub delay_seconds: u32,
    pub show_magnifier: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncoderPreference {
    Auto,
    Nvenc,
    Amf,
    Qsv,
    CpuX264,
}

impl EncoderPreference {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Best GPU -> x264)",
            Self::Nvenc => "NVIDIA NVENC (h264_nvenc)",
            Self::Amf => "AMD AMF (h264_amf)",
            Self::Qsv => "Intel QSV (h264_qsv)",
            Self::CpuX264 => "CPU Software (libx264)",
        }
    }

    pub fn all() -> &'static [Self] {
        &[Self::Auto, Self::Nvenc, Self::Amf, Self::Qsv, Self::CpuX264]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityPreset {
    Fast,
    Balanced,
    High,
}

impl QualityPreset {
    pub fn cq_value(self) -> u32 {
        match self {
            Self::Fast => 28,
            Self::Balanced => 23,
            Self::High => 18,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast => "Fast (Smaller files)",
            Self::Balanced => "Balanced",
            Self::High => "High (Crisp text)",
        }
    }

    pub fn all() -> &'static [Self] {
        &[Self::Fast, Self::Balanced, Self::High]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoConfig {
    pub ffmpeg_path: Option<PathBuf>,
    pub fps: u32,
    pub encoder: EncoderPreference,
    pub quality_preset: QualityPreset,
    pub record_system_audio: bool,
    pub record_microphone: bool,
    pub mic_device_name: Option<String>,
    pub replay_enabled: bool,
    pub replay_duration_secs: u32,
    pub gif_fps: u32,
    pub gif_max_width: u32,
    pub export_after_record_gif: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        let screenshots = dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("QuickCap");
        let videos = dirs::video_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("QuickCap");

        Self {
            start_with_windows: false,
            show_toast_notifications: true,
            toast_duration_secs: 4.0,
            max_history_items: 50,
            save_dir_screenshots: screenshots,
            save_dir_videos: videos,
            filename_template: "capture_{year}{month}{day}_{hour}{min}{sec}".to_string(),
        }
    }
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            fullscreen: "Ctrl+Shift+1".to_string(),
            region: "Ctrl+Shift+2".to_string(),
            record_toggle: "Ctrl+Shift+3".to_string(),
            record_region: "Ctrl+Shift+4".to_string(),
            ocr_region: "Ctrl+Shift+5".to_string(),
            active_window: "Ctrl+Shift+6".to_string(),
            delayed_region: "Ctrl+Shift+7".to_string(),
            save_replay: "Ctrl+Shift+8".to_string(),
        }
    }
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            default_format: ImageFormat::Png,
            jpeg_quality: 90,
            auto_copy_to_clipboard: true,
            auto_save_to_disk: true,
            delay_seconds: 3,
            show_magnifier: true,
        }
    }
}

impl Default for VideoConfig {
    fn default() -> Self {
        Self {
            ffmpeg_path: None,
            fps: 60,
            encoder: EncoderPreference::Auto,
            quality_preset: QualityPreset::Balanced,
            record_system_audio: false,
            record_microphone: false,
            mic_device_name: None,
            replay_enabled: false,
            replay_duration_secs: 30,
            gif_fps: 15,
            gif_max_width: 800,
            export_after_record_gif: false,
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("QuickCap")
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

pub fn log_path() -> PathBuf {
    app_data_dir().join("quickcap.log")
}

pub fn history_path() -> PathBuf {
    app_data_dir().join("history.json")
}

pub fn ensure_dirs(cfg: &AppConfig) -> Result<()> {
    std::fs::create_dir_all(app_data_dir())
        .context("Failed to create QuickCap config directory")?;
    std::fs::create_dir_all(&cfg.general.save_dir_screenshots)
        .context("Failed to create screenshots directory")?;
    std::fs::create_dir_all(&cfg.general.save_dir_videos)
        .context("Failed to create videos directory")?;
    Ok(())
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    load_config_from(&path)
}

pub fn load_config_from(path: &Path) -> AppConfig {
    match std::fs::read_to_string(path) {
        Ok(contents) => match toml::from_str::<AppConfig>(&contents) {
            Ok(mut cfg) => {
                sanitize_config(&mut cfg);
                cfg
            }
            Err(err) => {
                tracing::warn!(
                    "Failed to parse config at {:?}: {err}; using defaults",
                    path
                );
                AppConfig::default()
            }
        },
        Err(_) => {
            let cfg = AppConfig::default();
            if let Err(err) = save_config_to(path, &cfg) {
                tracing::warn!(
                    "Failed to write initial default config to {:?}: {err}",
                    path
                );
            }
            cfg
        }
    }
}

pub fn sanitize_config(cfg: &mut AppConfig) {
    cfg.general.toast_duration_secs = cfg.general.toast_duration_secs.clamp(1.0, 30.0);
    cfg.general.max_history_items = cfg.general.max_history_items.clamp(1, 500);
    if cfg.general.filename_template.trim().is_empty() {
        cfg.general.filename_template = "capture_{year}{month}{day}_{hour}{min}{sec}".to_string();
    }
    cfg.capture.jpeg_quality = cfg.capture.jpeg_quality.clamp(1, 100);
    cfg.capture.delay_seconds = cfg.capture.delay_seconds.clamp(1, 30);
    cfg.video.fps = match cfg.video.fps {
        0..=45 => 30,
        _ => 60,
    };
    cfg.video.replay_duration_secs = cfg.video.replay_duration_secs.clamp(10, 120);
    cfg.video.gif_fps = cfg.video.gif_fps.clamp(5, 30);
    cfg.video.gif_max_width = cfg.video.gif_max_width.clamp(160, 1920);
}

pub fn save_config(cfg: &AppConfig) -> Result<()> {
    save_config_to(&config_path(), cfg)
}

/// Atomically writes configuration to disk via a temp file + rename so crashes never corrupt TOML.
pub fn save_config_to(path: &Path, cfg: &AppConfig) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("Failed to create config parent directory")?;
    }
    let serialized = toml::to_string_pretty(cfg).context("Failed to serialize config as TOML")?;
    let tmp_path = path.with_extension("toml.tmp");
    std::fs::write(&tmp_path, serialized).context("Failed to write temporary config file")?;
    if path.exists() {
        // On Windows, fs::rename may fail if destination exists on older filesystems; remove after temp write.
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp_path, path).context("Failed to replace config file atomically")?;
    Ok(())
}

/// Replaces illegal Windows filename characters and trims trailing spaces/dots.
pub fn sanitize_filename_component(input: &str) -> String {
    let sanitized: String = input
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect();
    let trimmed = sanitized.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        "capture".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn render_filename(template: &str, mode: &str, ext: &str) -> String {
    let now = Local::now();
    render_filename_with_parts(
        template,
        &now.format("%Y").to_string(),
        &now.format("%m").to_string(),
        &now.format("%d").to_string(),
        &now.format("%H").to_string(),
        &now.format("%M").to_string(),
        &now.format("%S").to_string(),
        mode,
        ext,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_filename_with_parts(
    template: &str,
    year: &str,
    month: &str,
    day: &str,
    hour: &str,
    min: &str,
    sec: &str,
    mode: &str,
    ext: &str,
) -> String {
    let raw = template
        .replace("{year}", year)
        .replace("{month}", month)
        .replace("{day}", day)
        .replace("{hour}", hour)
        .replace("{min}", min)
        .replace("{sec}", sec)
        .replace("{mode}", mode);
    let stem = sanitize_filename_component(&raw);
    let clean_ext = sanitize_filename_component(ext.trim_start_matches('.'));
    format!("{stem}.{clean_ext}")
}

/// Returns a collision-free output path inside `dir`.
pub fn unique_output_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("capture");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("bin");
    for idx in 1..10000 {
        let next = dir.join(format!("{stem}_{idx}.{ext}"));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!(
        "{stem}_{}.{ext}",
        chrono::Local::now().timestamp_millis()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip_toml() {
        let dir = std::env::temp_dir().join(format!(
            "quickcap_cfg_test_{}_{}",
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let path = dir.join("config.toml");
        let mut cfg = AppConfig::default();
        cfg.hotkeys.region = "Alt+Shift+S".to_string();
        cfg.capture.default_format = ImageFormat::Webp;
        cfg.video.fps = 30;
        cfg.video.encoder = EncoderPreference::Nvenc;

        save_config_to(&path, &cfg).expect("save config");
        let loaded = load_config_from(&path);

        assert_eq!(loaded.hotkeys.region, "Alt+Shift+S");
        assert_eq!(loaded.capture.default_format, ImageFormat::Webp);
        assert_eq!(loaded.video.fps, 30);
        assert_eq!(loaded.video.encoder, EncoderPreference::Nvenc);
        assert!(!path.with_extension("toml.tmp").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn filename_template_rendering_and_sanitization() {
        let rendered = render_filename_with_parts(
            "QC_{year}-{month}-{day}_{hour}:{min}:{sec}/{mode}*<>\"|?",
            "2026",
            "12",
            "31",
            "09",
            "05",
            "42",
            "region",
            "png",
        );
        assert_eq!(rendered, "QC_2026-12-31_09_05_42_region______.png");
        assert!(!rendered.contains(':'));
        assert!(!rendered.contains('/'));
        assert!(!rendered.contains('*'));
        assert!(!rendered.contains('<'));
        assert!(!rendered.contains('>'));
        assert!(!rendered.contains('"'));
        assert!(!rendered.contains('|'));
        assert!(!rendered.contains('?'));
    }

    #[test]
    fn sanitize_filename_handles_empty_and_dots() {
        assert_eq!(sanitize_filename_component("   ...  "), "capture");
        assert_eq!(sanitize_filename_component("clip.name."), "clip.name");
    }

    #[test]
    fn sanitize_config_clamps_bounds() {
        let mut cfg = AppConfig::default();
        cfg.general.toast_duration_secs = 999.0;
        cfg.general.max_history_items = 0;
        cfg.capture.jpeg_quality = 250;
        cfg.video.fps = 120;
        cfg.video.gif_fps = 1;
        cfg.video.gif_max_width = 50;
        sanitize_config(&mut cfg);

        assert_eq!(cfg.general.toast_duration_secs, 30.0);
        assert_eq!(cfg.general.max_history_items, 1);
        assert_eq!(cfg.capture.jpeg_quality, 100);
        assert_eq!(cfg.video.fps, 60);
        assert_eq!(cfg.video.gif_fps, 5);
        assert_eq!(cfg.video.gif_max_width, 160);
    }
}
