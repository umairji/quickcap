use std::path::PathBuf;

use image::RgbaImage;
use serde::{Deserialize, Serialize};

use crate::config::{AppConfig, ImageFormat};
use crate::video::probe::ProbeResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    Fullscreen,
    Region,
    RecordToggle,
    RecordRegion,
    OcrRegion,
    ActiveWindow,
    DelayedRegion,
    SaveReplay,
}

impl HotkeyAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fullscreen => "Capture Fullscreen",
            Self::Region => "Capture Region",
            Self::RecordToggle => "Start / Stop Recording",
            Self::RecordRegion => "Record Region",
            Self::OcrRegion => "Extract Text (OCR)",
            Self::ActiveWindow => "Capture Active Window",
            Self::DelayedRegion => "Delayed Region Capture",
            Self::SaveReplay => "Save Instant Replay",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureKind {
    Screenshot,
    Video,
    Gif,
    Webp,
    Replay,
}

impl CaptureKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot",
            Self::Video => "Video",
            Self::Gif => "GIF",
            Self::Webp => "WebP",
            Self::Replay => "Replay",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayVisualState {
    Idle,
    Recording,
    ReplayActive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    /// Normalizes a rectangle from two arbitrary corner points (handles dragging in any direction).
    pub fn from_points(ax: i32, ay: i32, bx: i32, by: i32) -> Self {
        let min_x = ax.min(bx);
        let min_y = ay.min(by);
        let max_x = ax.max(bx);
        let max_y = ay.max(by);
        Self {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(0) as u32,
            height: (max_y - min_y).max(0) as u32,
        }
    }

    /// Clamps this rectangle into a bounding area `[0, 0, max_w, max_h]` relative to local origin.
    pub fn clamp_to_bounds(self, max_w: u32, max_h: u32) -> Self {
        let x0 = self.x.clamp(0, max_w as i32);
        let y0 = self.y.clamp(0, max_h as i32);
        let x1 = (self.x.saturating_add(self.width as i32)).clamp(x0, max_w as i32);
        let y1 = (self.y.saturating_add(self.height as i32)).clamp(y0, max_h as i32);
        Self {
            x: x0,
            y: y0,
            width: (x1 - x0) as u32,
            height: (y1 - y0) as u32,
        }
    }

    /// Rounds width and height down to even numbers (minimum 2) required by yuv420p H.264 encoders.
    pub fn with_even_dimensions(self) -> Self {
        let w = (self.width & !1).max(2);
        let h = (self.height & !1).max(2);
        Self {
            x: self.x,
            y: self.y,
            width: w,
            height: h,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ToastPayloadKind {
    Image { thumbnail: RgbaImage },
    Ocr,
    Video,
    Info,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastNotification {
    pub id: u64,
    pub title: String,
    pub subtitle: String,
    pub file_path: Option<PathBuf>,
    pub history_id: Option<String>,
    pub image_for_actions: Option<RgbaImage>,
    pub kind: ToastPayloadKind,
}

#[derive(Debug)]
pub enum WorkerCommand {
    ProbeSystem {
        ffmpeg_override: Option<PathBuf>,
    },
    SaveImage {
        image: RgbaImage,
        mode: String,
        kind: CaptureKind,
        format: ImageFormat,
        jpeg_quality: u8,
        save_dir: PathBuf,
        template: String,
        auto_copy: bool,
        auto_save: bool,
        pin_after: bool,
    },
    CopyImage {
        image: RgbaImage,
    },
    CopyText {
        text: String,
        label: String,
    },
    RunOcr {
        image: RgbaImage,
    },
    StartRecording {
        config: Box<AppConfig>,
        probe: ProbeResult,
        region: Option<ScreenRect>,
        output_path: PathBuf,
        export_gif_after: bool,
    },
    TogglePauseRecording,
    ToggleMuteRecording,
    StopRecording,
    CancelRecording,
    ExportGif {
        input_path: PathBuf,
        output_path: PathBuf,
        fps: u32,
        max_width: u32,
        ffmpeg_path: PathBuf,
    },
    ExportWebp {
        input_path: PathBuf,
        output_path: PathBuf,
        fps: u32,
        max_width: u32,
        ffmpeg_path: PathBuf,
    },
    StartReplay {
        config: Box<AppConfig>,
        probe: ProbeResult,
    },
    StopReplay,
    SaveReplay {
        output_path: PathBuf,
        ffmpeg_path: PathBuf,
    },
    LoadThumbnail {
        entry_id: String,
        path: PathBuf,
    },
    Shutdown,
}

#[derive(Debug)]
pub enum AppEvent {
    ProbeComplete(ProbeResult),
    CaptureSaved {
        path: Option<PathBuf>,
        image: RgbaImage,
        kind: CaptureKind,
        mode: String,
        copied: bool,
        pin_after: bool,
        file_size: u64,
    },
    TextCopied {
        label: String,
    },
    OcrComplete {
        text: String,
        char_count: usize,
    },
    OcrEmpty,
    RecordingStarted {
        region: Option<ScreenRect>,
        encoder: String,
        has_audio: bool,
    },
    RecordingPauseChanged {
        paused: bool,
    },
    RecordingMuteChanged {
        muted: bool,
    },
    RecordingStopped {
        output_path: PathBuf,
        duration_secs: u64,
        file_size: u64,
        export_gif_after: bool,
    },
    RecordingCancelled,
    ClipExported {
        output_path: PathBuf,
        kind: CaptureKind,
        file_size: u64,
    },
    ReplayStateChanged {
        active: bool,
    },
    ReplaySaved {
        output_path: PathBuf,
        file_size: u64,
    },
    ThumbnailReady {
        entry_id: String,
        image: Option<RgbaImage>,
    },
    ErrorNotification {
        title: String,
        message: String,
    },
}

/// System hotkey and tray events forwarded from the dedicated background listener thread
/// so the main `eframe` UI thread wakes on demand without timer-polling starvation.
#[derive(Debug)]
pub enum MainThreadWakeEvent {
    Hotkey(global_hotkey::GlobalHotKeyEvent),
    TrayMenu(muda::MenuEvent),
    TrayIcon(tray_icon::TrayIconEvent),
}

/// Sends an event through a channel and invokes `on_wake` if delivery succeeded.
/// Returns `false` when the receiver has been dropped so listener threads can exit cleanly.
pub fn forward_wake_event<T, F>(tx: &crossbeam_channel::Sender<T>, event: T, on_wake: F) -> bool
where
    F: FnOnce(),
{
    if tx.send(event).is_err() {
        return false;
    }
    on_wake();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_rect_normalization() {
        let rect = ScreenRect::from_points(500, 400, 100, 50);
        assert_eq!(rect.x, 100);
        assert_eq!(rect.y, 50);
        assert_eq!(rect.width, 400);
        assert_eq!(rect.height, 350);
    }

    #[test]
    fn screen_rect_clamp_to_bounds() {
        let rect = ScreenRect {
            x: -20,
            y: 100,
            width: 500,
            height: 400,
        };
        let clamped = rect.clamp_to_bounds(400, 300);
        assert_eq!(clamped.x, 0);
        assert_eq!(clamped.y, 100);
        assert_eq!(clamped.width, 400);
        assert_eq!(clamped.height, 200);
    }

    #[test]
    fn screen_rect_even_dimensions() {
        let odd = ScreenRect {
            x: 11,
            y: 13,
            width: 1279,
            height: 719,
        };
        let even = odd.with_even_dimensions();
        assert_eq!(even.width, 1278);
        assert_eq!(even.height, 718);

        let tiny = ScreenRect {
            x: 0,
            y: 0,
            width: 1,
            height: 0,
        }
        .with_even_dimensions();
        assert_eq!(tiny.width, 2);
        assert_eq!(tiny.height, 2);
    }

    #[test]
    fn forward_wake_event_delivers_and_wakes() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut woke = false;
        let ok = forward_wake_event(&tx, 42u32, || woke = true);
        assert!(ok);
        assert!(woke);
        assert_eq!(rx.try_recv().ok(), Some(42));
    }

    #[test]
    fn forward_wake_event_returns_false_when_closed() {
        let (tx, rx) = crossbeam_channel::unbounded::<u32>();
        drop(rx);
        let mut woke = false;
        let ok = forward_wake_event(&tx, 7u32, || woke = true);
        assert!(!ok);
        assert!(!woke);
    }
}
