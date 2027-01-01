use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use image::{codecs::jpeg::JpegEncoder, ImageEncoder, RgbaImage};
use muda::MenuEvent;
use tray_icon::{MouseButton, TrayIconEvent};

use crate::capture::{clipboard, ocr, screen};
use crate::config::{self, AppConfig, ImageFormat};
use crate::events::{
    forward_wake_event, AppEvent, CaptureKind, HotkeyAction, MainThreadWakeEvent,
    ToastNotification, ToastPayloadKind, TrayVisualState, WorkerCommand,
};
use crate::history::{make_entry_id, CaptureHistory, HistoryEntry};
use crate::hotkeys::HotkeyManager;
use crate::tray::{SystemTray, TrayCommand};
use crate::ui::overlay::{OverlayAction, OverlayMode, OverlayState};
use crate::ui::pin_window::{PinAction, PinnedWindow};
use crate::ui::rec_hud::{RecHudAction, RecordingHudState};
use crate::ui::settings::{SettingsAction, SettingsState, SettingsTab};
use crate::ui::theme;
use crate::ui::toast::{ActiveToast, ToastAction};
use crate::video::gif;
use crate::video::probe::{probe_system, ProbeResult};
use crate::video::recorder::{ActiveRecorder, RecordingSpec};
use crate::video::replay::ReplayBuffer;
use crate::win32;

struct CountdownState {
    target_time: Instant,
    total_secs: u32,
}

pub struct QuickCapApp {
    config: AppConfig,
    history: CaptureHistory,
    probe: ProbeResult,
    hotkeys: Option<HotkeyManager>,
    tray: Option<SystemTray>,

    root_hwnd: Arc<AtomicIsize>,
    root_initialized: bool,
    toast_needs_wake: bool,
    screenshots_dir: Arc<RwLock<PathBuf>>,

    cmd_tx: Sender<WorkerCommand>,
    event_rx: Receiver<AppEvent>,
    wake_rx: Receiver<MainThreadWakeEvent>,
    worker_handle: Option<JoinHandle<()>>,

    overlay: Option<OverlayState>,
    pins: Vec<PinnedWindow>,
    toast: Option<ActiveToast>,
    rec_hud: Option<RecordingHudState>,
    countdown: Option<CountdownState>,
    settings_open: bool,
    settings: SettingsState,

    replay_active: bool,
    next_id: u64,
    last_ocr_text: Option<String>,
    shutting_down: bool,
    _mutex_guard: Option<win32::MutexGuard>,
}

impl QuickCapApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: AppConfig,
        mutex_guard: Option<win32::MutexGuard>,
    ) -> Self {
        theme::apply_theme(&cc.egui_ctx);
        let history = CaptureHistory::load_from(&config::history_path());
        let root_hwnd = Arc::new(AtomicIsize::new(0));
        let screenshots_dir = Arc::new(RwLock::new(config.general.save_dir_screenshots.clone()));

        let (cmd_tx, cmd_rx) = unbounded::<WorkerCommand>();
        let (event_tx, event_rx) = unbounded::<AppEvent>();
        let worker_ctx = cc.egui_ctx.clone();
        let worker_root_hwnd = Arc::clone(&root_hwnd);
        let worker_handle = std::thread::Builder::new()
            .name("quickcap-worker".to_string())
            .spawn(move || worker_loop(cmd_rx, event_tx, worker_ctx, worker_root_hwnd))
            .ok();

        let mut settings = SettingsState::new(&config);
        let hotkeys = match HotkeyManager::new() {
            Ok(mut mgr) => {
                settings.hotkey_warnings = mgr.apply_config(&config.hotkeys);
                Some(mgr)
            }
            Err(err) => {
                tracing::error!("Failed to initialize global hotkeys: {err}");
                settings.hotkey_warnings = vec![format!("Hotkey init failed: {err}")];
                None
            }
        };

        let tray = match SystemTray::new(&config.hotkeys) {
            Ok(t) => Some(t),
            Err(err) => {
                tracing::error!("Failed to initialize system tray: {err}");
                None
            }
        };
        let open_folder_id = tray.as_ref().map(SystemTray::open_folder_menu_id);

        // Dedicated blocking event listener invalidates QuickCapRootHost, posts WM_NULL, and
        // requests an egui repaint on demand. "Open Captures Folder" runs directly here so
        // Explorer launches instantaneously without waiting for the UI thread.
        let (wake_tx, wake_rx) = unbounded::<MainThreadWakeEvent>();
        let pump_ctx = cc.egui_ctx.clone();
        let pump_root_hwnd = Arc::clone(&root_hwnd);
        let pump_screenshots_dir = Arc::clone(&screenshots_dir);
        std::thread::Builder::new()
            .name("quickcap-event-pump".into())
            .spawn(move || {
                let hk_rx = GlobalHotKeyEvent::receiver();
                let menu_rx = MenuEvent::receiver();
                let tray_rx = TrayIconEvent::receiver();

                let wake_main = || {
                    win32::wake_window_message_loop(pump_root_hwnd.load(Ordering::Acquire));
                    pump_ctx.request_repaint();
                };

                loop {
                    crossbeam_channel::select! {
                        recv(hk_rx) -> msg => {
                            match msg {
                                Ok(ev) => {
                                    tracing::info!(
                                        event_id = ev.id,
                                        state = ?ev.state,
                                        "Event pump received hotkey event"
                                    );
                                    if !forward_wake_event(&wake_tx, MainThreadWakeEvent::Hotkey(ev), wake_main) {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        recv(menu_rx) -> msg => {
                            match msg {
                                Ok(ev) => {
                                    if open_folder_id.as_ref().is_some_and(|id| *id == ev.id) {
                                        let dir = pump_screenshots_dir
                                            .read()
                                            .map(|p| p.clone())
                                            .unwrap_or_else(|e| e.into_inner().clone());
                                        tracing::info!(
                                            menu_id = ?ev.id,
                                            dir = %dir.display(),
                                            "Opening captures folder directly from event pump"
                                        );
                                        win32::open_folder_detached(dir);
                                        continue;
                                    }
                                    tracing::info!(
                                        menu_id = ?ev.id,
                                        "Event pump received tray menu event"
                                    );
                                    if !forward_wake_event(&wake_tx, MainThreadWakeEvent::TrayMenu(ev), wake_main) {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        recv(tray_rx) -> msg => {
                            match msg {
                                Ok(ev) => {
                                    if !forward_wake_event(&wake_tx, MainThreadWakeEvent::TrayIcon(ev), wake_main) {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
            })
            .expect("failed to spawn quickcap-event-pump thread");

        let _ = cmd_tx.send(WorkerCommand::ProbeSystem {
            ffmpeg_override: config.video.ffmpeg_path.clone(),
        });

        Self {
            config,
            history,
            probe: ProbeResult::default(),
            hotkeys,
            tray,
            root_hwnd,
            root_initialized: false,
            toast_needs_wake: false,
            screenshots_dir,
            cmd_tx,
            event_rx,
            wake_rx,
            worker_handle,
            overlay: None,
            pins: Vec::new(),
            toast: None,
            rec_hud: None,
            countdown: None,
            settings_open: false,
            settings,
            replay_active: false,
            next_id: 1,
            last_ocr_text: None,
            shutting_down: false,
            _mutex_guard: mutex_guard,
        }
    }

    fn next_uid(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn show_toast(&mut self, mut notif: ToastNotification) {
        if !self.config.general.show_toast_notifications
            && !matches!(notif.kind, ToastPayloadKind::Error)
        {
            return;
        }
        notif.id = self.next_uid();
        self.toast = Some(ActiveToast::new(
            notif,
            self.config.general.toast_duration_secs,
        ));
        self.toast_needs_wake = true;
    }

    fn show_error(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.show_toast(ToastNotification {
            id: 0,
            title: title.into(),
            subtitle: message.into(),
            file_path: None,
            history_id: None,
            image_for_actions: None,
            kind: ToastPayloadKind::Error,
        });
    }

    fn show_info(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.show_toast(ToastNotification {
            id: 0,
            title: title.into(),
            subtitle: message.into(),
            file_path: None,
            history_id: None,
            image_for_actions: None,
            kind: ToastPayloadKind::Info,
        });
    }

    fn sync_tray_state(&mut self) {
        let state = if self.rec_hud.is_some() {
            TrayVisualState::Recording
        } else if self.replay_active {
            TrayVisualState::ReplayActive
        } else {
            TrayVisualState::Idle
        };
        if let Some(ref mut tray) = self.tray {
            tray.set_state(state, &self.config.hotkeys);
        }
    }

    fn open_settings(&mut self, ctx: &egui::Context, tab: Option<SettingsTab>) {
        self.settings_open = true;
        if let Some(t) = tab {
            self.settings.active_tab = t;
        }
        self.settings.request_focus();
        let vid = SettingsState::viewport_id();
        ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Focus);
        ctx.request_repaint_of(vid);
        ctx.request_repaint();
    }

    fn trigger_hotkey(&mut self, ctx: &egui::Context, action: HotkeyAction) {
        match action {
            HotkeyAction::Fullscreen => self.capture_fullscreen(),
            HotkeyAction::Region => self.open_overlay(ctx, OverlayMode::Screenshot),
            HotkeyAction::ActiveWindow => self.capture_active_window(),
            HotkeyAction::DelayedRegion => self.start_delayed_region(),
            HotkeyAction::OcrRegion => self.open_overlay(ctx, OverlayMode::OcrRegion),
            HotkeyAction::RecordToggle => self.toggle_recording_fullscreen(ctx),
            HotkeyAction::RecordRegion => self.begin_record_region(ctx),
            HotkeyAction::SaveReplay => self.save_instant_replay(),
        }
    }

    fn capture_fullscreen(&mut self) {
        match screen::capture_active_monitor() {
            Ok(frame) => {
                let _ = self.cmd_tx.send(WorkerCommand::SaveImage {
                    image: frame.image,
                    mode: "full".to_string(),
                    kind: CaptureKind::Screenshot,
                    format: self.config.capture.default_format,
                    jpeg_quality: self.config.capture.jpeg_quality,
                    save_dir: self.config.general.save_dir_screenshots.clone(),
                    template: self.config.general.filename_template.clone(),
                    auto_copy: self.config.capture.auto_copy_to_clipboard,
                    auto_save: self.config.capture.auto_save_to_disk,
                    pin_after: false,
                });
            }
            Err(err) => self.show_error("Fullscreen Capture Failed", err.to_string()),
        }
    }

    fn capture_active_window(&mut self) {
        match screen::capture_active_window() {
            Ok(frame) => {
                let _ = self.cmd_tx.send(WorkerCommand::SaveImage {
                    image: frame.image,
                    mode: "window".to_string(),
                    kind: CaptureKind::Screenshot,
                    format: self.config.capture.default_format,
                    jpeg_quality: self.config.capture.jpeg_quality,
                    save_dir: self.config.general.save_dir_screenshots.clone(),
                    template: self.config.general.filename_template.clone(),
                    auto_copy: self.config.capture.auto_copy_to_clipboard,
                    auto_save: self.config.capture.auto_save_to_disk,
                    pin_after: false,
                });
            }
            Err(err) => self.show_error("Active Window Capture Failed", err.to_string()),
        }
    }

    fn open_overlay(&mut self, ctx: &egui::Context, mode: OverlayMode) {
        // Freeze the screen BEFORE opening the overlay window so moving content stops instantaneously.
        match screen::capture_virtual_desktop() {
            Ok(frame) => {
                self.overlay = Some(OverlayState::new(
                    mode,
                    frame,
                    self.config.capture.show_magnifier,
                ));
                let vid = OverlayState::viewport_id();
                ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Focus);
                ctx.request_repaint_of(vid);
                ctx.request_repaint();
            }
            Err(err) => self.show_error("Screen Freeze Failed", err.to_string()),
        }
    }

    fn start_delayed_region(&mut self) {
        let secs = self.config.capture.delay_seconds.max(1);
        self.countdown = Some(CountdownState {
            target_time: Instant::now() + Duration::from_secs(secs as u64),
            total_secs: secs,
        });
    }

    fn toggle_recording_fullscreen(&mut self, ctx: &egui::Context) {
        if self.rec_hud.is_some() {
            let _ = self.cmd_tx.send(WorkerCommand::StopRecording);
            return;
        }
        if !self.probe.is_ffmpeg_available() {
            self.show_error(
                "FFmpeg Not Found",
                "Install FFmpeg in PATH or set its path in Settings -> Video & Audio.",
            );
            self.open_settings(ctx, Some(SettingsTab::Video));
            return;
        }
        let filename =
            config::render_filename(&self.config.general.filename_template, "video", "mp4");
        let output_path =
            config::unique_output_path(&self.config.general.save_dir_videos, &filename);
        let _ = self.cmd_tx.send(WorkerCommand::StartRecording {
            config: Box::new(self.config.clone()),
            probe: self.probe.clone(),
            region: None,
            output_path,
            export_gif_after: self.config.video.export_after_record_gif,
        });
    }

    fn begin_record_region(&mut self, ctx: &egui::Context) {
        if self.rec_hud.is_some() {
            let _ = self.cmd_tx.send(WorkerCommand::StopRecording);
            return;
        }
        if !self.probe.is_ffmpeg_available() {
            self.show_error(
                "FFmpeg Not Found",
                "Install FFmpeg in PATH or set its path in Settings -> Video & Audio.",
            );
            self.open_settings(ctx, Some(SettingsTab::Video));
            return;
        }
        self.open_overlay(ctx, OverlayMode::RecordRegion);
    }

    fn save_instant_replay(&mut self) {
        if !self.replay_active {
            self.show_info(
                "Instant Replay Inactive",
                "Enable Instant Replay in Settings -> Video & Audio first.",
            );
            return;
        }
        let Some(ffmpeg_path) = self.probe.ffmpeg_path.clone() else {
            self.show_error(
                "FFmpeg Not Found",
                "FFmpeg is required to save Instant Replay.",
            );
            return;
        };
        let filename =
            config::render_filename(&self.config.general.filename_template, "replay", "mp4");
        let output_path =
            config::unique_output_path(&self.config.general.save_dir_videos, &filename);
        let _ = self.cmd_tx.send(WorkerCommand::SaveReplay {
            output_path,
            ffmpeg_path,
        });
    }

    fn add_history_entry(
        &mut self,
        path: PathBuf,
        kind: CaptureKind,
        mode: String,
        width: u32,
        height: u32,
        file_size: u64,
    ) -> String {
        let id = make_entry_id();
        let entry = HistoryEntry {
            id: id.clone(),
            path,
            kind,
            mode,
            width,
            height,
            file_size,
            timestamp: chrono::Local::now(),
        };
        self.history
            .add_entry(entry, self.config.general.max_history_items);
        if let Err(err) = self.history.save_to(&config::history_path()) {
            tracing::warn!("Failed to persist history: {err}");
        }
        id
    }

    fn poll_system_events(&mut self, ctx: &egui::Context) {
        // Drain hotkey & tray events forwarded by the dedicated background listener thread.
        while let Ok(wake_ev) = self.wake_rx.try_recv() {
            match wake_ev {
                MainThreadWakeEvent::Hotkey(event) => {
                    if event.state == HotKeyState::Pressed {
                        if let Some(action) = self
                            .hotkeys
                            .as_ref()
                            .and_then(|mgr| mgr.lookup_action(event.id))
                        {
                            tracing::info!(
                                event_id = event.id,
                                action = ?action,
                                "Dispatching hotkey event on main thread"
                            );
                            self.trigger_hotkey(ctx, action);
                        } else {
                            tracing::info!(
                                event_id = event.id,
                                "Ignoring unregistered hotkey event on main thread"
                            );
                        }
                    }
                }
                MainThreadWakeEvent::TrayMenu(event) => {
                    let cmd = self
                        .tray
                        .as_ref()
                        .and_then(|t| t.resolve_menu_id(&event.id));
                    if let Some(cmd) = cmd {
                        tracing::info!(
                            menu_id = ?event.id,
                            command = ?cmd,
                            "Dispatching tray menu command on main thread"
                        );
                        match cmd {
                            TrayCommand::CaptureFullscreen => self.capture_fullscreen(),
                            TrayCommand::CaptureRegion => {
                                self.open_overlay(ctx, OverlayMode::Screenshot)
                            }
                            TrayCommand::CaptureActiveWindow => self.capture_active_window(),
                            TrayCommand::CaptureDelayedRegion => self.start_delayed_region(),
                            TrayCommand::OcrRegion => {
                                self.open_overlay(ctx, OverlayMode::OcrRegion)
                            }
                            TrayCommand::ToggleRecording => self.toggle_recording_fullscreen(ctx),
                            TrayCommand::RecordRegion => self.begin_record_region(ctx),
                            TrayCommand::SaveReplay => self.save_instant_replay(),
                            TrayCommand::OpenSettings => {
                                self.open_settings(ctx, None);
                            }
                            TrayCommand::OpenCapturesFolder => {
                                win32::open_folder_detached(
                                    self.config.general.save_dir_screenshots.clone(),
                                );
                            }
                            TrayCommand::Quit => {
                                self.shutdown_cleanly(ctx);
                            }
                        }
                    } else {
                        tracing::info!(
                            menu_id = ?event.id,
                            "Ignoring unknown tray menu event on main thread"
                        );
                    }
                }
                MainThreadWakeEvent::TrayIcon(event) => {
                    if let TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } = event
                    {
                        self.open_settings(ctx, None);
                    }
                }
            }
        }

        // 4. Background worker responses
        while let Ok(ev) = self.event_rx.try_recv() {
            match ev {
                AppEvent::ProbeComplete(result) => {
                    let should_start_replay = self.config.video.replay_enabled
                        && result.is_ffmpeg_available()
                        && !self.replay_active;
                    self.probe = result;
                    if should_start_replay {
                        let _ = self.cmd_tx.send(WorkerCommand::StartReplay {
                            config: Box::new(self.config.clone()),
                            probe: self.probe.clone(),
                        });
                    }
                }
                AppEvent::CaptureSaved {
                    path,
                    image,
                    kind,
                    mode,
                    copied,
                    pin_after,
                    file_size,
                } => {
                    let w = image.width();
                    let h = image.height();
                    if pin_after {
                        let pid = self.next_uid();
                        let offset = self.pins.len();
                        self.pins
                            .push(PinnedWindow::new(pid, image.clone(), offset));
                    }
                    let history_id = path
                        .as_ref()
                        .map(|p| self.add_history_entry(p.clone(), kind, mode, w, h, file_size));
                    let title = match (path.is_some(), copied) {
                        (true, true) => "Screenshot Saved & Copied",
                        (true, false) => "Screenshot Saved",
                        (false, true) => "Screenshot Copied",
                        (false, false) => "Screenshot Ready",
                    };
                    let subtitle = if file_size > 0 {
                        format!("{w}×{h} • {}", CaptureHistory::format_size(file_size))
                    } else {
                        format!("{w}×{h} px")
                    };
                    let thumbnail = make_thumbnail(&image, 128);
                    self.show_toast(ToastNotification {
                        id: 0,
                        title: title.to_string(),
                        subtitle,
                        file_path: path,
                        history_id,
                        image_for_actions: Some(image),
                        kind: ToastPayloadKind::Image { thumbnail },
                    });
                }
                AppEvent::TextCopied { label } => {
                    self.show_info("Copied to Clipboard", label);
                }
                AppEvent::OcrComplete { text, char_count } => {
                    let preview: String =
                        text.lines().next().unwrap_or("").chars().take(48).collect();
                    self.last_ocr_text = Some(text);
                    self.show_toast(ToastNotification {
                        id: 0,
                        title: format!("Copied {char_count} chars via OCR"),
                        subtitle: preview,
                        file_path: None,
                        history_id: None,
                        image_for_actions: None,
                        kind: ToastPayloadKind::Ocr,
                    });
                }
                AppEvent::OcrEmpty => {
                    self.show_info("OCR Complete", "No text detected in selected region.");
                }
                AppEvent::RecordingStarted {
                    region,
                    encoder,
                    has_audio,
                } => {
                    self.rec_hud = Some(RecordingHudState::new(encoder, has_audio, region));
                    let pill_vid = RecordingHudState::pill_viewport_id();
                    ctx.send_viewport_cmd_to(pill_vid, egui::ViewportCommand::Visible(true));
                    ctx.request_repaint_of(pill_vid);
                    if region.is_some() {
                        let border_vid = RecordingHudState::border_viewport_id();
                        ctx.send_viewport_cmd_to(border_vid, egui::ViewportCommand::Visible(true));
                        ctx.request_repaint_of(border_vid);
                    }
                    ctx.request_repaint();
                    self.sync_tray_state();
                }
                AppEvent::RecordingPauseChanged { paused } => {
                    if let Some(ref mut hud) = self.rec_hud {
                        hud.set_paused(paused);
                    }
                }
                AppEvent::RecordingMuteChanged { muted } => {
                    if let Some(ref mut hud) = self.rec_hud {
                        hud.muted = muted;
                    }
                }
                AppEvent::RecordingStopped {
                    output_path,
                    duration_secs,
                    file_size,
                    export_gif_after,
                } => {
                    self.rec_hud = None;
                    self.sync_tray_state();
                    let history_id = self.add_history_entry(
                        output_path.clone(),
                        CaptureKind::Video,
                        "video".to_string(),
                        0,
                        0,
                        file_size,
                    );
                    self.show_toast(ToastNotification {
                        id: 0,
                        title: "Recording Saved".to_string(),
                        subtitle: format!(
                            "{}s • {}",
                            duration_secs,
                            CaptureHistory::format_size(file_size)
                        ),
                        file_path: Some(output_path.clone()),
                        history_id: Some(history_id),
                        image_for_actions: None,
                        kind: ToastPayloadKind::Video,
                    });
                    if export_gif_after {
                        if let Some(ffmpeg) = self.probe.ffmpeg_path.clone() {
                            let gif_path = output_path.with_extension("gif");
                            let _ = self.cmd_tx.send(WorkerCommand::ExportGif {
                                input_path: output_path,
                                output_path: gif_path,
                                fps: self.config.video.gif_fps,
                                max_width: self.config.video.gif_max_width,
                                ffmpeg_path: ffmpeg,
                            });
                        }
                    }
                }
                AppEvent::RecordingCancelled => {
                    self.rec_hud = None;
                    self.sync_tray_state();
                    self.show_info("Recording Cancelled", "Temporary clip was discarded.");
                }
                AppEvent::ClipExported {
                    output_path,
                    kind,
                    file_size,
                } => {
                    let history_id = self.add_history_entry(
                        output_path.clone(),
                        kind,
                        kind.label().to_ascii_lowercase(),
                        0,
                        0,
                        file_size,
                    );
                    self.show_toast(ToastNotification {
                        id: 0,
                        title: format!("{} Exported", kind.label()),
                        subtitle: CaptureHistory::format_size(file_size),
                        file_path: Some(output_path),
                        history_id: Some(history_id),
                        image_for_actions: None,
                        kind: ToastPayloadKind::Video,
                    });
                }
                AppEvent::ReplayStateChanged { active } => {
                    self.replay_active = active;
                    self.sync_tray_state();
                }
                AppEvent::ReplaySaved {
                    output_path,
                    file_size,
                } => {
                    let history_id = self.add_history_entry(
                        output_path.clone(),
                        CaptureKind::Replay,
                        "replay".to_string(),
                        0,
                        0,
                        file_size,
                    );
                    self.show_toast(ToastNotification {
                        id: 0,
                        title: "Instant Replay Saved".to_string(),
                        subtitle: CaptureHistory::format_size(file_size),
                        file_path: Some(output_path),
                        history_id: Some(history_id),
                        image_for_actions: None,
                        kind: ToastPayloadKind::Video,
                    });
                }
                AppEvent::ThumbnailReady { entry_id, image } => {
                    self.settings.set_thumbnail(ctx, entry_id, image);
                    if self.settings_open {
                        ctx.request_repaint_of(SettingsState::viewport_id());
                    }
                }
                AppEvent::ErrorNotification { title, message } => self.show_error(title, message),
            }
        }
    }

    fn shutdown_cleanly(&mut self, ctx: &egui::Context) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.root_hwnd.store(0, Ordering::Release);
        let _ = self.cmd_tx.send(WorkerCommand::Shutdown);
        if let Some(handle) = self.worker_handle.take() {
            let _ = handle.join();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn show_countdown_viewport(&mut self, ctx: &egui::Context) {
        let Some(ref cd) = self.countdown else {
            return;
        };
        let now = Instant::now();
        if now >= cd.target_time {
            self.countdown = None;
            self.open_overlay(ctx, OverlayMode::Screenshot);
            return;
        }

        let remaining = (cd.target_time - now).as_secs_f32().ceil() as u32;
        let work = win32::get_primary_work_area();
        let ppp = ctx.pixels_per_point().max(1.0);
        let size = egui::vec2(170.0, 96.0);
        let pos = egui::pos2(
            (work.x as f32 + work.width as f32 * 0.5) / ppp - size.x * 0.5,
            (work.y as f32 + 60.0) / ppp,
        );
        let builder = egui::ViewportBuilder::default()
            .with_title("QuickCap Countdown")
            .with_position(pos)
            .with_inner_size(size)
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false);

        let mut cancel = false;
        let total = cd.total_secs;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("quickcap_countdown"),
            builder,
            |vctx, _| {
                theme::apply_theme(vctx);
                vctx.request_repaint_after(Duration::from_millis(80));
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgba_unmultiplied(15, 23, 42, 240))
                            .stroke(egui::Stroke::new(1.5_f32, theme::ACCENT))
                            .rounding(theme::pill_rounding())
                            .inner_margin(egui::Margin::same(12.0)),
                    )
                    .show(vctx, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(format!("{remaining}"))
                                    .size(34.0)
                                    .strong()
                                    .color(theme::ACCENT),
                            );
                            ui.label(
                                egui::RichText::new(format!("Capturing in {total}s..."))
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                            );
                            if ui.small_button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });
            },
        );
        if cancel {
            self.countdown = None;
        }
    }

    fn handle_settings_actions(&mut self, ctx: &egui::Context, actions: Vec<SettingsAction>) {
        for act in actions {
            match act {
                SettingsAction::SaveConfig(new_cfg) => {
                    self.config = *new_cfg;
                    {
                        let mut dir = self
                            .screenshots_dir
                            .write()
                            .unwrap_or_else(|e| e.into_inner());
                        *dir = self.config.general.save_dir_screenshots.clone();
                    }
                    if let Err(err) = config::save_config(&self.config) {
                        self.show_error("Config Save Failed", err.to_string());
                    }
                    let _ = config::ensure_dirs(&self.config);
                }
                SettingsAction::RebindHotkeys => {
                    if let Some(ref mut mgr) = self.hotkeys {
                        self.settings.hotkey_warnings = mgr.apply_config(&self.config.hotkeys);
                    }
                }
                SettingsAction::ReprobeFfmpeg(override_path) => {
                    let _ = self.cmd_tx.send(WorkerCommand::ProbeSystem {
                        ffmpeg_override: override_path,
                    });
                }
                SettingsAction::SetStartWithWindows(enabled) => {
                    if let Ok(exe) = std::env::current_exe() {
                        if let Err(err) = win32::set_start_with_windows(enabled, &exe) {
                            self.show_error("Startup Setting Failed", err.to_string());
                        }
                    }
                }
                SettingsAction::ToggleReplay(enabled) => {
                    if enabled {
                        if self.probe.is_ffmpeg_available() {
                            let _ = self.cmd_tx.send(WorkerCommand::StartReplay {
                                config: Box::new(self.config.clone()),
                                probe: self.probe.clone(),
                            });
                        } else {
                            self.config.video.replay_enabled = false;
                            self.show_error(
                                "FFmpeg Required",
                                "FFmpeg is needed for Instant Replay.",
                            );
                        }
                    } else {
                        let _ = self.cmd_tx.send(WorkerCommand::StopReplay);
                    }
                }
                SettingsAction::RecopyEntry(entry) => match image::open(&entry.path) {
                    Ok(img) => {
                        let _ = self.cmd_tx.send(WorkerCommand::CopyImage {
                            image: img.to_rgba8(),
                        });
                        self.show_info("Copied", "Image copied back to clipboard.");
                    }
                    Err(err) => self.show_error("Copy Failed", err.to_string()),
                },
                SettingsAction::PinEntry(entry) => match image::open(&entry.path) {
                    Ok(img) => {
                        let pid = self.next_uid();
                        let offset = self.pins.len();
                        self.pins
                            .push(PinnedWindow::new(pid, img.to_rgba8(), offset));
                    }
                    Err(err) => self.show_error("Pin Failed", err.to_string()),
                },
                SettingsAction::OpenEntry(path) => win32::reveal_file_in_explorer_detached(path),
                SettingsAction::DeleteEntry(entry) => {
                    let _ = std::fs::remove_file(&entry.path);
                    self.history.remove_by_id(&entry.id);
                    self.settings.remove_thumbnail(&entry.id);
                    let _ = self.history.save_to(&config::history_path());
                }
                SettingsAction::ExportGifFromEntry(video_path) => {
                    if let Some(ffmpeg) = self.probe.ffmpeg_path.clone() {
                        let out = video_path.with_extension("gif");
                        let _ = self.cmd_tx.send(WorkerCommand::ExportGif {
                            input_path: video_path,
                            output_path: out,
                            fps: self.config.video.gif_fps,
                            max_width: self.config.video.gif_max_width,
                            ffmpeg_path: ffmpeg,
                        });
                    }
                }
                SettingsAction::ExportWebpFromEntry(video_path) => {
                    if let Some(ffmpeg) = self.probe.ffmpeg_path.clone() {
                        let out = video_path.with_extension("webp");
                        let _ = self.cmd_tx.send(WorkerCommand::ExportWebp {
                            input_path: video_path,
                            output_path: out,
                            fps: self.config.video.gif_fps,
                            max_width: self.config.video.gif_max_width,
                            ffmpeg_path: ffmpeg,
                        });
                    }
                }
                SettingsAction::RequestThumbnail { entry_id, path } => {
                    let _ = self
                        .cmd_tx
                        .send(WorkerCommand::LoadThumbnail { entry_id, path });
                }
                SettingsAction::ResetDefaults => {
                    self.config = AppConfig::default();
                    {
                        let mut dir = self
                            .screenshots_dir
                            .write()
                            .unwrap_or_else(|e| e.into_inner());
                        *dir = self.config.general.save_dir_screenshots.clone();
                    }
                    self.settings.sync_ffmpeg_text(&self.config);
                    let _ = config::save_config(&self.config);
                    if let Some(ref mut mgr) = self.hotkeys {
                        self.settings.hotkey_warnings = mgr.apply_config(&self.config.hotkeys);
                    }
                    self.show_info("Settings Reset", "Restored QuickCap default configuration.");
                }
                SettingsAction::TriggerCaptureRegion => {
                    self.open_overlay(ctx, OverlayMode::Screenshot);
                }
                SettingsAction::Close => {
                    self.settings_open = false;
                }
            }
        }
    }
}

impl eframe::App for QuickCapApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.root_initialized {
            #[cfg(windows)]
            {
                if let Some(hwnd) = win32::configure_root_host_window(win32::ROOT_WINDOW_TITLE) {
                    self.root_hwnd.store(hwnd, Ordering::Release);
                    self.root_initialized = true;
                    tracing::info!(
                        hwnd = format_args!("0x{hwnd:x}"),
                        "Configured {} with stealth flags and WDA_EXCLUDEFROMCAPTURE",
                        win32::ROOT_WINDOW_TITLE
                    );
                } else {
                    tracing::warn!(
                        "Could not locate {} window on startup frame; will retry",
                        win32::ROOT_WINDOW_TITLE
                    );
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
            }
            #[cfg(not(windows))]
            {
                self.root_initialized = true;
            }
        }

        self.poll_system_events(ctx);
        if self.shutting_down {
            return;
        }

        // Countdown viewport for delayed capture
        self.show_countdown_viewport(ctx);

        // Frozen-screen region selector & annotation overlay
        if let Some(mut overlay) = self.overlay.take() {
            match overlay.show(ctx) {
                Some(OverlayAction::Cancel) => {}
                Some(OverlayAction::CopyHex(hex)) => {
                    let _ = self.cmd_tx.send(WorkerCommand::CopyText {
                        label: format!("Color {hex} copied"),
                        text: hex,
                    });
                    self.overlay = Some(overlay);
                }
                Some(OverlayAction::ConfirmScreenshot { image, pin_after }) => {
                    let _ = self.cmd_tx.send(WorkerCommand::SaveImage {
                        image,
                        mode: "region".to_string(),
                        kind: CaptureKind::Screenshot,
                        format: self.config.capture.default_format,
                        jpeg_quality: self.config.capture.jpeg_quality,
                        save_dir: self.config.general.save_dir_screenshots.clone(),
                        template: self.config.general.filename_template.clone(),
                        auto_copy: self.config.capture.auto_copy_to_clipboard,
                        auto_save: self.config.capture.auto_save_to_disk,
                        pin_after,
                    });
                }
                Some(OverlayAction::ConfirmOcr { image }) => {
                    let _ = self.cmd_tx.send(WorkerCommand::RunOcr { image });
                }
                Some(OverlayAction::ConfirmRecordRegion { global_rect }) => {
                    let filename = config::render_filename(
                        &self.config.general.filename_template,
                        "video",
                        "mp4",
                    );
                    let output_path =
                        config::unique_output_path(&self.config.general.save_dir_videos, &filename);
                    let _ = self.cmd_tx.send(WorkerCommand::StartRecording {
                        config: Box::new(self.config.clone()),
                        probe: self.probe.clone(),
                        region: Some(global_rect),
                        output_path,
                        export_gif_after: self.config.video.export_after_record_gif,
                    });
                }
                None => {
                    self.overlay = Some(overlay);
                }
            }
        }

        // Pinned always-on-top screenshot windows
        let mut keep_pins = Vec::with_capacity(self.pins.len());
        let mut pin_actions = Vec::new();
        for mut pin in self.pins.drain(..) {
            match pin.show(ctx) {
                Some(PinAction::Close) => {}
                Some(act) => {
                    pin_actions.push(act);
                    keep_pins.push(pin);
                }
                None => keep_pins.push(pin),
            }
        }
        self.pins = keep_pins;
        for act in pin_actions {
            match act {
                PinAction::CopyImage(img) => {
                    let _ = self.cmd_tx.send(WorkerCommand::CopyImage { image: img });
                }
                PinAction::SaveAs(img) => {
                    let default_name = config::render_filename(
                        &self.config.general.filename_template,
                        "pin",
                        self.config.capture.default_format.extension(),
                    );
                    if let Some(target) = win32::save_image_dialog(
                        &self.config.general.save_dir_screenshots,
                        &default_name,
                    ) {
                        if let Err(err) =
                            save_rgba_to_path(&img, &target, self.config.capture.jpeg_quality)
                        {
                            self.show_error("Save Failed", err.to_string());
                        } else {
                            self.show_info("Saved", format!("Saved to {}", target.display()));
                        }
                    }
                }
                PinAction::Close => {}
            }
        }

        // Floating recording HUD & region border
        if let Some(ref mut hud) = self.rec_hud {
            if let Some(act) = hud.show(ctx) {
                match act {
                    RecHudAction::TogglePause => {
                        let _ = self.cmd_tx.send(WorkerCommand::TogglePauseRecording);
                    }
                    RecHudAction::ToggleMute => {
                        let _ = self.cmd_tx.send(WorkerCommand::ToggleMuteRecording);
                    }
                    RecHudAction::Stop => {
                        let _ = self.cmd_tx.send(WorkerCommand::StopRecording);
                    }
                    RecHudAction::Cancel => {
                        let _ = self.cmd_tx.send(WorkerCommand::CancelRecording);
                    }
                }
            }
        }

        // Floating Toast notification
        if self.toast_needs_wake && self.toast.is_some() {
            let vid = ActiveToast::viewport_id();
            ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Visible(true));
            ctx.request_repaint_of(vid);
            self.toast_needs_wake = false;
        }
        if let Some(mut toast) = self.toast.take() {
            match toast.show(ctx) {
                Some(ToastAction::Dismiss) => {}
                Some(ToastAction::Copy) => {
                    if let Some(img) = toast.notification.image_for_actions.clone() {
                        let _ = self.cmd_tx.send(WorkerCommand::CopyImage { image: img });
                    } else if let Some(text) = self.last_ocr_text.clone() {
                        let _ = self.cmd_tx.send(WorkerCommand::CopyText {
                            text,
                            label: "OCR text copied".to_string(),
                        });
                    }
                }
                Some(ToastAction::Pin) => {
                    if let Some(img) = toast.notification.image_for_actions.clone() {
                        let pid = self.next_uid();
                        let offset = self.pins.len();
                        self.pins.push(PinnedWindow::new(pid, img, offset));
                    }
                }
                Some(ToastAction::OpenFolder(path)) => {
                    win32::reveal_file_in_explorer_detached(path)
                }
                Some(ToastAction::Delete { path, history_id }) => {
                    if let Some(p) = path {
                        let _ = std::fs::remove_file(&p);
                        self.history.remove_by_path(&p);
                    }
                    if let Some(id) = history_id {
                        self.history.remove_by_id(&id);
                        self.settings.remove_thumbnail(&id);
                    }
                    let _ = self.history.save_to(&config::history_path());
                }
                None => self.toast = Some(toast),
            }
        }

        // Tabbed History & Settings window
        if self.settings_open {
            let actions = self.settings.show(
                ctx,
                &mut self.config,
                &self.history,
                &self.probe,
                self.replay_active,
            );
            self.handle_settings_actions(ctx, actions);
            if self.toast_needs_wake && self.toast.is_some() {
                let vid = ActiveToast::viewport_id();
                ctx.send_viewport_cmd_to(vid, egui::ViewportCommand::Visible(true));
                ctx.request_repaint_of(vid);
                ctx.request_repaint();
                self.toast_needs_wake = false;
            }
        }

        // Event-driven wakeup is handled by `quickcap-event-pump` and `worker_loop`.
        // Keep a low-frequency fallback only while active timers are ticking.
        let has_active_timers =
            self.toast.is_some() || self.rec_hud.is_some() || self.countdown.is_some();
        if has_active_timers {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.shutting_down {
            self.shutting_down = true;
            self.root_hwnd.store(0, Ordering::Release);
            let _ = self.cmd_tx.send(WorkerCommand::Shutdown);
            if let Some(handle) = self.worker_handle.take() {
                let _ = handle.join();
            }
        }
    }
}

fn worker_loop(
    cmd_rx: Receiver<WorkerCommand>,
    event_tx: Sender<AppEvent>,
    egui_ctx: egui::Context,
    root_hwnd: Arc<AtomicIsize>,
) {
    let send_event = |ev: AppEvent| {
        if event_tx.send(ev).is_ok() {
            win32::wake_window_message_loop(root_hwnd.load(Ordering::Acquire));
            egui_ctx.request_repaint();
        }
    };
    let mut recorder: Option<ActiveRecorder> = None;
    let mut replay: Option<ReplayBuffer> = None;

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            WorkerCommand::ProbeSystem { ffmpeg_override } => {
                let result = probe_system(ffmpeg_override.as_deref());
                send_event(AppEvent::ProbeComplete(result));
            }
            WorkerCommand::SaveImage {
                image,
                mode,
                kind,
                format,
                jpeg_quality,
                save_dir,
                template,
                auto_copy,
                auto_save,
                pin_after,
            } => {
                let mut copied = false;
                if auto_copy {
                    match clipboard::copy_image_to_clipboard(&image) {
                        Ok(()) => copied = true,
                        Err(err) => {
                            send_event(AppEvent::ErrorNotification {
                                title: "Clipboard Copy Failed".to_string(),
                                message: err.to_string(),
                            });
                        }
                    }
                }

                let mut saved_path = None;
                let mut file_size = 0u64;
                if auto_save {
                    let filename = config::render_filename(&template, &mode, format.extension());
                    let path = config::unique_output_path(&save_dir, &filename);
                    match save_image_with_format(&image, &path, format, jpeg_quality) {
                        Ok(sz) => {
                            saved_path = Some(path);
                            file_size = sz;
                        }
                        Err(err) => {
                            send_event(AppEvent::ErrorNotification {
                                title: "Save Failed".to_string(),
                                message: err.to_string(),
                            });
                        }
                    }
                }

                send_event(AppEvent::CaptureSaved {
                    path: saved_path,
                    image,
                    kind,
                    mode,
                    copied,
                    pin_after,
                    file_size,
                });
            }
            WorkerCommand::CopyImage { image } => {
                if let Err(err) = clipboard::copy_image_to_clipboard(&image) {
                    send_event(AppEvent::ErrorNotification {
                        title: "Clipboard Copy Failed".to_string(),
                        message: err.to_string(),
                    });
                }
            }
            WorkerCommand::CopyText { text, label } => {
                match clipboard::copy_text_to_clipboard(&text) {
                    Ok(()) => {
                        send_event(AppEvent::TextCopied { label });
                    }
                    Err(err) => {
                        send_event(AppEvent::ErrorNotification {
                            title: "Clipboard Copy Failed".to_string(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            WorkerCommand::RunOcr { image } => match ocr::extract_text_from_image(&image) {
                Ok(text) if text.trim().is_empty() => {
                    send_event(AppEvent::OcrEmpty);
                }
                Ok(text) => {
                    let char_count = text.chars().count();
                    let _ = clipboard::copy_text_to_clipboard(&text);
                    send_event(AppEvent::OcrComplete { text, char_count });
                }
                Err(err) => {
                    send_event(AppEvent::ErrorNotification {
                        title: "OCR Failed".to_string(),
                        message: err.to_string(),
                    });
                }
            },
            WorkerCommand::StartRecording {
                config,
                probe,
                region,
                output_path,
                export_gif_after,
            } => {
                if recorder.is_some() {
                    continue;
                }
                match RecordingSpec::from_config(
                    &config.video,
                    &probe,
                    region,
                    output_path.clone(),
                    export_gif_after,
                )
                .and_then(ActiveRecorder::start)
                {
                    Ok(active) => {
                        let encoder = active.spec.encoder.clone();
                        let has_audio = active.spec.has_audio();
                        let rec_region = active.spec.region;
                        recorder = Some(active);
                        send_event(AppEvent::RecordingStarted {
                            region: rec_region,
                            encoder,
                            has_audio,
                        });
                    }
                    Err(err) => {
                        send_event(AppEvent::ErrorNotification {
                            title: "Recording Failed".to_string(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            WorkerCommand::TogglePauseRecording => {
                if let Some(ref mut rec) = recorder {
                    match rec.toggle_pause() {
                        Ok(paused) => {
                            send_event(AppEvent::RecordingPauseChanged { paused });
                        }
                        Err(err) => {
                            send_event(AppEvent::ErrorNotification {
                                title: "Pause Toggle Failed".to_string(),
                                message: err.to_string(),
                            });
                        }
                    }
                }
            }
            WorkerCommand::ToggleMuteRecording => {
                if let Some(ref mut rec) = recorder {
                    match rec.toggle_mute() {
                        Ok(muted) => {
                            send_event(AppEvent::RecordingMuteChanged { muted });
                        }
                        Err(err) => {
                            send_event(AppEvent::ErrorNotification {
                                title: "Mute Toggle Failed".to_string(),
                                message: err.to_string(),
                            });
                        }
                    }
                }
            }
            WorkerCommand::StopRecording => {
                if let Some(rec) = recorder.take() {
                    match rec.stop() {
                        Ok((output_path, duration_secs, file_size, export_gif_after)) => {
                            send_event(AppEvent::RecordingStopped {
                                output_path,
                                duration_secs,
                                file_size,
                                export_gif_after,
                            });
                        }
                        Err(err) => {
                            send_event(AppEvent::RecordingCancelled);
                            send_event(AppEvent::ErrorNotification {
                                title: "Recording Finalization Failed".to_string(),
                                message: err.to_string(),
                            });
                        }
                    }
                }
            }
            WorkerCommand::CancelRecording => {
                if let Some(rec) = recorder.take() {
                    rec.cancel();
                    send_event(AppEvent::RecordingCancelled);
                }
            }
            WorkerCommand::ExportGif {
                input_path,
                output_path,
                fps,
                max_width,
                ffmpeg_path,
            } => match gif::export_gif(&ffmpeg_path, &input_path, &output_path, fps, max_width) {
                Ok((path, file_size)) => {
                    send_event(AppEvent::ClipExported {
                        output_path: path,
                        kind: CaptureKind::Gif,
                        file_size,
                    });
                }
                Err(err) => {
                    send_event(AppEvent::ErrorNotification {
                        title: "GIF Export Failed".to_string(),
                        message: err.to_string(),
                    });
                }
            },
            WorkerCommand::ExportWebp {
                input_path,
                output_path,
                fps,
                max_width,
                ffmpeg_path,
            } => match gif::export_webp(&ffmpeg_path, &input_path, &output_path, fps, max_width) {
                Ok((path, file_size)) => {
                    send_event(AppEvent::ClipExported {
                        output_path: path,
                        kind: CaptureKind::Webp,
                        file_size,
                    });
                }
                Err(err) => {
                    send_event(AppEvent::ErrorNotification {
                        title: "WebP Export Failed".to_string(),
                        message: err.to_string(),
                    });
                }
            },
            WorkerCommand::StartReplay { config, probe } => {
                if let Some(existing) = replay.take() {
                    existing.stop();
                }
                match ReplayBuffer::start(&config.video, &probe) {
                    Ok(buf) => {
                        replay = Some(buf);
                        send_event(AppEvent::ReplayStateChanged { active: true });
                    }
                    Err(err) => {
                        send_event(AppEvent::ReplayStateChanged { active: false });
                        send_event(AppEvent::ErrorNotification {
                            title: "Instant Replay Failed".to_string(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            WorkerCommand::StopReplay => {
                if let Some(buf) = replay.take() {
                    buf.stop();
                }
                send_event(AppEvent::ReplayStateChanged { active: false });
            }
            WorkerCommand::SaveReplay {
                output_path,
                ffmpeg_path,
            } => {
                if let Some(ref buf) = replay {
                    match buf.save_snapshot(&ffmpeg_path, &output_path) {
                        Ok((path, file_size)) => {
                            send_event(AppEvent::ReplaySaved {
                                output_path: path,
                                file_size,
                            });
                        }
                        Err(err) => {
                            send_event(AppEvent::ErrorNotification {
                                title: "Save Replay Failed".to_string(),
                                message: err.to_string(),
                            });
                        }
                    }
                } else {
                    send_event(AppEvent::ErrorNotification {
                        title: "Instant Replay Inactive".to_string(),
                        message: "Start Instant Replay in Settings first.".to_string(),
                    });
                }
            }
            WorkerCommand::LoadThumbnail { entry_id, path } => {
                let image = image::open(&path)
                    .ok()
                    .map(|img| make_thumbnail_fit(&img.to_rgba8(), 320, 180));
                send_event(AppEvent::ThumbnailReady { entry_id, image });
            }
            WorkerCommand::Shutdown => {
                if let Some(rec) = recorder.take() {
                    let _ = rec.stop();
                }
                if let Some(buf) = replay.take() {
                    buf.stop();
                }
                break;
            }
        }
    }
}

fn save_image_with_format(
    img: &RgbaImage,
    path: &Path,
    format: ImageFormat,
    jpeg_quality: u8,
) -> Result<u64> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("Failed to create output directory")?;
    }
    match format {
        ImageFormat::Png => {
            img.save_with_format(path, image::ImageFormat::Png)
                .context("Failed to encode PNG")?;
        }
        ImageFormat::Jpeg => {
            let rgb = image::DynamicImage::ImageRgba8(img.clone()).into_rgb8();
            let file = std::fs::File::create(path).context("Failed to create JPEG file")?;
            let encoder = JpegEncoder::new_with_quality(file, jpeg_quality.clamp(1, 100));
            encoder
                .write_image(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )
                .context("Failed to encode JPEG")?;
        }
        ImageFormat::Webp => {
            img.save_with_format(path, image::ImageFormat::WebP)
                .context("Failed to encode WebP")?;
        }
    }
    Ok(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
}

fn save_rgba_to_path(img: &RgbaImage, path: &Path, jpeg_quality: u8) -> Result<u64> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let format = match ext.as_str() {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::Webp,
        _ => ImageFormat::Png,
    };
    save_image_with_format(img, path, format, jpeg_quality)
}

fn make_thumbnail(img: &RgbaImage, max_dim: u32) -> RgbaImage {
    make_thumbnail_fit(img, max_dim, max_dim)
}

fn make_thumbnail_fit(img: &RgbaImage, max_w: u32, max_h: u32) -> RgbaImage {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 || max_w == 0 || max_h == 0 {
        return RgbaImage::new(64, 64);
    }
    let scale = (max_w as f32 / w as f32)
        .min(max_h as f32 / h as f32)
        .min(1.0);
    let tw = (w as f32 * scale).round().max(1.0) as u32;
    let th = (h as f32 * scale).round().max(1.0) as u32;
    if tw == w && th == h {
        return img.clone();
    }
    image::imageops::resize(img, tw, th, image::imageops::FilterType::Triangle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn make_thumbnail_fit_bounds_landscape_and_portrait_without_upscaling() {
        let landscape = RgbaImage::new(1920, 1080);
        let thumb_l = make_thumbnail_fit(&landscape, 320, 180);
        assert_eq!((thumb_l.width(), thumb_l.height()), (320, 180));

        let portrait = RgbaImage::new(600, 900);
        let thumb_p = make_thumbnail_fit(&portrait, 320, 180);
        assert_eq!((thumb_p.width(), thumb_p.height()), (120, 180));

        let small = RgbaImage::new(100, 50);
        let thumb_s = make_thumbnail_fit(&small, 320, 180);
        assert_eq!((thumb_s.width(), thumb_s.height()), (100, 50));

        let empty = RgbaImage::new(0, 0);
        let thumb_e = make_thumbnail_fit(&empty, 320, 180);
        assert_eq!((thumb_e.width(), thumb_e.height()), (64, 64));
    }
}
