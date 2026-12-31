use std::collections::HashMap;
use std::path::PathBuf;

use egui::{
    Color32, ColorImage, Key, Pos2, Rect, ScrollArea, Stroke, TextureHandle, TextureOptions, Vec2,
    ViewportBuilder, ViewportId,
};

use crate::config::{self, AppConfig, EncoderPreference, ImageFormat, QualityPreset};
use crate::events::CaptureKind;
use crate::history::{CaptureHistory, HistoryEntry};
use crate::hotkeys::{self, format_egui_hotkey};
use crate::ui::theme;
use crate::video::probe::ProbeResult;
use crate::win32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    History,
    Hotkeys,
    Capture,
    Video,
    General,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryFilter {
    All,
    Screenshots,
    Videos,
    Gifs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HotkeySlot {
    Fullscreen,
    Region,
    RecordToggle,
    RecordRegion,
    OcrRegion,
    ActiveWindow,
    DelayedRegion,
    SaveReplay,
}

#[derive(Debug)]
pub enum SettingsAction {
    SaveConfig(Box<AppConfig>),
    RebindHotkeys,
    ReprobeFfmpeg(Option<PathBuf>),
    SetStartWithWindows(bool),
    ToggleReplay(bool),
    RecopyEntry(HistoryEntry),
    PinEntry(HistoryEntry),
    OpenEntry(PathBuf),
    DeleteEntry(HistoryEntry),
    ExportGifFromEntry(PathBuf),
    ExportWebpFromEntry(PathBuf),
    ResetDefaults,
    TriggerCaptureRegion,
    Close,
}

pub struct SettingsState {
    pub active_tab: SettingsTab,
    filter: HistoryFilter,
    capturing_hotkey: Option<HotkeySlot>,
    pub hotkey_warnings: Vec<String>,
    thumb_cache: HashMap<String, Option<TextureHandle>>,
    ffmpeg_path_text: String,
}

impl SettingsState {
    pub fn new(cfg: &AppConfig) -> Self {
        Self {
            active_tab: SettingsTab::History,
            filter: HistoryFilter::All,
            capturing_hotkey: None,
            hotkey_warnings: Vec::new(),
            thumb_cache: HashMap::new(),
            ffmpeg_path_text: cfg
                .video
                .ffmpeg_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    pub fn sync_ffmpeg_text(&mut self, cfg: &AppConfig) {
        self.ffmpeg_path_text = cfg
            .video
            .ffmpeg_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
    }

    pub fn viewport_id() -> ViewportId {
        ViewportId::from_hash_of("quickcap_settings_window")
    }

    fn load_thumbnail(
        &mut self,
        ctx: &egui::Context,
        entry: &HistoryEntry,
    ) -> Option<egui::TextureId> {
        if !matches!(entry.kind, CaptureKind::Screenshot) {
            return None;
        }
        if !self.thumb_cache.contains_key(&entry.id) {
            let loaded = image::open(&entry.path).ok().map(|img| {
                let thumb = img.thumbnail(220, 140).to_rgba8();
                let ci = ColorImage::from_rgba_unmultiplied(
                    [thumb.width() as usize, thumb.height() as usize],
                    thumb.as_raw(),
                );
                ctx.load_texture(
                    format!("hist_thumb_{}", entry.id),
                    ci,
                    TextureOptions::LINEAR,
                )
            });
            self.thumb_cache.insert(entry.id.clone(), loaded);
        }
        self.thumb_cache
            .get(&entry.id)
            .and_then(|opt| opt.as_ref().map(|t| t.id()))
    }

    pub fn show(
        &mut self,
        root_ctx: &egui::Context,
        cfg: &mut AppConfig,
        history: &CaptureHistory,
        probe: &ProbeResult,
        replay_active: bool,
    ) -> Vec<SettingsAction> {
        let mut actions = Vec::new();
        let builder = ViewportBuilder::default()
            .with_title("QuickCap — History & Settings")
            .with_inner_size(Vec2::new(860.0, 620.0))
            .with_min_inner_size(Vec2::new(680.0, 480.0))
            .with_resizable(true);

        root_ctx.show_viewport_immediate(Self::viewport_id(), builder, |ctx, _class| {
            theme::apply_theme(ctx);
            if ctx.input(|i| i.viewport().close_requested()) {
                actions.push(SettingsAction::Close);
                return;
            }

            // Header bar with tab navigation
            egui::TopBottomPanel::top("settings_top")
                .frame(
                    egui::Frame::none()
                        .fill(theme::PANEL_BG)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("QuickCap")
                                .size(19.0)
                                .strong()
                                .color(theme::ACCENT),
                        );
                        ui.label(
                            egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .size(12.0)
                                .color(theme::TEXT_SECONDARY),
                        );
                        ui.add_space(20.0);

                        for (tab, label) in [
                            (SettingsTab::History, "History"),
                            (SettingsTab::Hotkeys, "Hotkeys"),
                            (SettingsTab::Capture, "Capture"),
                            (SettingsTab::Video, "Video & Audio"),
                            (SettingsTab::General, "General"),
                        ] {
                            let selected = self.active_tab == tab;
                            let btn = egui::Button::new(
                                egui::RichText::new(label)
                                    .color(if selected {
                                        theme::SURFACE_BG
                                    } else {
                                        theme::TEXT_PRIMARY
                                    })
                                    .strong(),
                            )
                            .fill(if selected {
                                theme::ACCENT
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if selected {
                                    theme::ACCENT
                                } else {
                                    theme::BORDER
                                },
                            ))
                            .rounding(theme::button_rounding());
                            if ui.add(btn).clicked() {
                                self.active_tab = tab;
                                self.capturing_hotkey = None;
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("New Region Capture").clicked() {
                                actions.push(SettingsAction::TriggerCaptureRegion);
                            }
                        });
                    });
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::none()
                        .fill(theme::SURFACE_BG)
                        .inner_margin(egui::Margin::same(18.0)),
                )
                .show(ctx, |ui| {
                    ScrollArea::vertical().show(ui, |ui| match self.active_tab {
                        SettingsTab::History => {
                            self.render_history_tab(ctx, ui, history, probe, &mut actions)
                        }
                        SettingsTab::Hotkeys => self.render_hotkeys_tab(ctx, ui, cfg, &mut actions),
                        SettingsTab::Capture => self.render_capture_tab(ui, cfg, &mut actions),
                        SettingsTab::Video => {
                            self.render_video_tab(ui, cfg, probe, replay_active, &mut actions)
                        }
                        SettingsTab::General => self.render_general_tab(ui, cfg, &mut actions),
                    });
                });
        });

        actions
    }

    fn render_history_tab(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        history: &CaptureHistory,
        probe: &ProbeResult,
        actions: &mut Vec<SettingsAction>,
    ) {
        ui.horizontal(|ui| {
            ui.heading("Recent Captures");
            ui.add_space(12.0);
            for (f, lbl) in [
                (HistoryFilter::All, "All"),
                (HistoryFilter::Screenshots, "Screenshots"),
                (HistoryFilter::Videos, "Videos"),
                (HistoryFilter::Gifs, "GIFs / WebP"),
            ] {
                if ui.selectable_label(self.filter == f, lbl).clicked() {
                    self.filter = f;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("{} items", history.entries.len()))
                        .color(theme::TEXT_SECONDARY),
                );
            });
        });
        ui.add_space(10.0);

        let filtered: Vec<&HistoryEntry> = history
            .entries
            .iter()
            .filter(|e| match self.filter {
                HistoryFilter::All => true,
                HistoryFilter::Screenshots => e.kind == CaptureKind::Screenshot,
                HistoryFilter::Videos => {
                    matches!(e.kind, CaptureKind::Video | CaptureKind::Replay)
                }
                HistoryFilter::Gifs => matches!(e.kind, CaptureKind::Gif | CaptureKind::Webp),
            })
            .collect();

        if filtered.is_empty() {
            egui::Frame::none()
                .fill(theme::PANEL_BG)
                .stroke(Stroke::new(1.0_f32, theme::BORDER))
                .rounding(theme::card_rounding())
                .inner_margin(egui::Margin::same(28.0))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("No captures yet")
                                .size(16.0)
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new("Press Ctrl+Shift+2 to take a region screenshot or Ctrl+Shift+3 to record.")
                                .color(theme::TEXT_SECONDARY),
                        );
                    });
                });
            return;
        }

        let avail_w = ui.available_width();
        let cols = ((avail_w / 260.0).floor() as usize).max(1);
        let card_w = ((avail_w - (cols as f32 - 1.0) * 12.0) / cols as f32).max(210.0);

        for row in filtered.chunks(cols) {
            ui.horizontal(|ui| {
                for entry in row {
                    let thumb_id = self.load_thumbnail(ctx, entry);
                    egui::Frame::none()
                        .fill(theme::PANEL_BG)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .rounding(theme::card_rounding())
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.set_width(card_w - 20.0);
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(card_w - 20.0, 120.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                rect,
                                theme::button_rounding(),
                                theme::SURFACE_BG,
                            );
                            if let Some(tid) = thumb_id {
                                ui.painter().image(
                                    tid,
                                    rect.shrink(2.0),
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                let badge_color = match entry.kind {
                                    CaptureKind::Video | CaptureKind::Replay => theme::DANGER,
                                    CaptureKind::Gif | CaptureKind::Webp => theme::SUCCESS,
                                    _ => theme::ACCENT,
                                };
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    entry.kind.label(),
                                    egui::FontId::proportional(16.0),
                                    badge_color,
                                );
                            }
                            ui.add_space(6.0);
                            let fname = entry
                                .path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("capture");
                            ui.label(egui::RichText::new(fname).strong().size(12.5));
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} • {} • {}",
                                    entry.timestamp.format("%Y-%m-%d %H:%M"),
                                    CaptureHistory::format_size(entry.file_size),
                                    entry.mode
                                ))
                                .size(11.0)
                                .color(theme::TEXT_SECONDARY),
                            );
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if entry.kind == CaptureKind::Screenshot {
                                    if ui.small_button("Copy").clicked() {
                                        actions.push(SettingsAction::RecopyEntry((*entry).clone()));
                                    }
                                    if ui.small_button("Pin").clicked() {
                                        actions.push(SettingsAction::PinEntry((*entry).clone()));
                                    }
                                } else if matches!(
                                    entry.kind,
                                    CaptureKind::Video | CaptureKind::Replay
                                ) && probe.is_ffmpeg_available()
                                {
                                    if ui.small_button("Export GIF").clicked() {
                                        actions.push(SettingsAction::ExportGifFromEntry(
                                            entry.path.clone(),
                                        ));
                                    }
                                    if ui.small_button("WebP").clicked() {
                                        actions.push(SettingsAction::ExportWebpFromEntry(
                                            entry.path.clone(),
                                        ));
                                    }
                                }
                                if ui.small_button("Open").clicked() {
                                    actions.push(SettingsAction::OpenEntry(entry.path.clone()));
                                }
                                if ui.small_button("Delete").clicked() {
                                    actions.push(SettingsAction::DeleteEntry((*entry).clone()));
                                }
                            });
                        });
                }
            });
            ui.add_space(10.0);
        }
    }

    fn render_hotkeys_tab(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        actions: &mut Vec<SettingsAction>,
    ) {
        ui.heading("Global Hotkeys");
        ui.label(
            egui::RichText::new(
                "Click any shortcut button, then press your desired key combination. Press Esc to cancel recording.",
            )
            .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(12.0);

        // Capture live keystroke if waiting for a hotkey slot
        if let Some(slot) = self.capturing_hotkey {
            let mut captured = None;
            let mut cancel = false;
            ctx.input(|i| {
                if i.key_pressed(Key::Escape) {
                    cancel = true;
                    return;
                }
                for event in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } = event
                    {
                        if let Some(combo) = format_egui_hotkey(*modifiers, *key) {
                            captured = Some(combo);
                            break;
                        }
                    }
                }
            });
            if cancel {
                self.capturing_hotkey = None;
            } else if let Some(combo) = captured {
                if hotkeys::parse_hotkey(&combo).is_ok() {
                    let target = match slot {
                        HotkeySlot::Fullscreen => &mut cfg.hotkeys.fullscreen,
                        HotkeySlot::Region => &mut cfg.hotkeys.region,
                        HotkeySlot::RecordToggle => &mut cfg.hotkeys.record_toggle,
                        HotkeySlot::RecordRegion => &mut cfg.hotkeys.record_region,
                        HotkeySlot::OcrRegion => &mut cfg.hotkeys.ocr_region,
                        HotkeySlot::ActiveWindow => &mut cfg.hotkeys.active_window,
                        HotkeySlot::DelayedRegion => &mut cfg.hotkeys.delayed_region,
                        HotkeySlot::SaveReplay => &mut cfg.hotkeys.save_replay,
                    };
                    *target = combo;
                    self.capturing_hotkey = None;
                    actions.push(SettingsAction::SaveConfig(Box::new(cfg.clone())));
                    actions.push(SettingsAction::RebindHotkeys);
                }
            }
        }

        let rows = [
            (
                HotkeySlot::Fullscreen,
                "Fullscreen Capture",
                &cfg.hotkeys.fullscreen,
            ),
            (
                HotkeySlot::Region,
                "Region Capture (Freeze Overlay)",
                &cfg.hotkeys.region,
            ),
            (
                HotkeySlot::ActiveWindow,
                "Active Window Capture",
                &cfg.hotkeys.active_window,
            ),
            (
                HotkeySlot::DelayedRegion,
                "Delayed Region Capture",
                &cfg.hotkeys.delayed_region,
            ),
            (
                HotkeySlot::OcrRegion,
                "Instant OCR Region",
                &cfg.hotkeys.ocr_region,
            ),
            (
                HotkeySlot::RecordToggle,
                "Start / Stop Recording",
                &cfg.hotkeys.record_toggle,
            ),
            (
                HotkeySlot::RecordRegion,
                "Record Custom Region",
                &cfg.hotkeys.record_region,
            ),
            (
                HotkeySlot::SaveReplay,
                "Save Instant Replay",
                &cfg.hotkeys.save_replay,
            ),
        ];

        egui::Frame::none()
            .fill(theme::PANEL_BG)
            .stroke(Stroke::new(1.0_f32, theme::BORDER))
            .rounding(theme::card_rounding())
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                egui::Grid::new("hotkeys_grid")
                    .num_columns(2)
                    .spacing(Vec2::new(24.0, 12.0))
                    .show(ui, |ui| {
                        for (slot, label, current) in rows {
                            ui.label(label);
                            let is_active = self.capturing_hotkey == Some(slot);
                            let text = if is_active {
                                "Press shortcut...".to_string()
                            } else {
                                current.clone()
                            };
                            let btn = egui::Button::new(
                                egui::RichText::new(text).monospace().color(if is_active {
                                    theme::SURFACE_BG
                                } else {
                                    theme::TEXT_PRIMARY
                                }),
                            )
                            .min_size(Vec2::new(190.0, 28.0))
                            .fill(if is_active {
                                theme::ACCENT
                            } else {
                                theme::SURFACE_BG
                            });
                            if ui.add(btn).clicked() {
                                self.capturing_hotkey = Some(slot);
                            }
                            ui.end_row();
                        }
                    });
            });

        if !self.hotkey_warnings.is_empty() {
            ui.add_space(12.0);
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(239, 68, 68, 35))
                .stroke(Stroke::new(1.0_f32, theme::DANGER))
                .rounding(theme::card_rounding())
                .inner_margin(egui::Margin::same(12.0))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("Hotkey Conflicts Detected")
                            .strong()
                            .color(theme::DANGER),
                    );
                    for w in &self.hotkey_warnings {
                        ui.label(egui::RichText::new(format!("• {w}")).size(12.0));
                    }
                });
        }
    }

    fn render_capture_tab(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        actions: &mut Vec<SettingsAction>,
    ) {
        ui.heading("Capture Settings");
        ui.add_space(10.0);
        let mut changed = false;

        card(ui, |ui| {
            ui.label(egui::RichText::new("Output Directories").strong());
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label("Screenshots:");
                ui.label(
                    egui::RichText::new(cfg.general.save_dir_screenshots.to_string_lossy())
                        .monospace()
                        .color(theme::TEXT_SECONDARY),
                );
                if ui.small_button("Browse...").clicked() {
                    if let Some(dir) = win32::pick_folder(Some(&cfg.general.save_dir_screenshots)) {
                        cfg.general.save_dir_screenshots = dir;
                        changed = true;
                    }
                }
                if ui.small_button("Open").clicked() {
                    let _ = open::that(&cfg.general.save_dir_screenshots);
                }
            });

            ui.horizontal(|ui| {
                ui.label("Videos / GIFs:");
                ui.label(
                    egui::RichText::new(cfg.general.save_dir_videos.to_string_lossy())
                        .monospace()
                        .color(theme::TEXT_SECONDARY),
                );
                if ui.small_button("Browse...").clicked() {
                    if let Some(dir) = win32::pick_folder(Some(&cfg.general.save_dir_videos)) {
                        cfg.general.save_dir_videos = dir;
                        changed = true;
                    }
                }
                if ui.small_button("Open").clicked() {
                    let _ = open::that(&cfg.general.save_dir_videos);
                }
            });

            ui.add_space(10.0);
            ui.label("Filename template tokens: {year} {month} {day} {hour} {min} {sec} {mode}");
            if ui
                .text_edit_singleline(&mut cfg.general.filename_template)
                .changed()
            {
                changed = true;
            }
            let preview = config::render_filename(
                &cfg.general.filename_template,
                "region",
                cfg.capture.default_format.extension(),
            );
            ui.label(
                egui::RichText::new(format!("Preview: {preview}"))
                    .monospace()
                    .color(theme::ACCENT),
            );
        });

        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new("Format & Behavior").strong());
            ui.add_space(6.0);

            egui::ComboBox::from_label("Default Image Format")
                .selected_text(cfg.capture.default_format.label())
                .show_ui(ui, |ui| {
                    for fmt in ImageFormat::all() {
                        if ui
                            .selectable_value(&mut cfg.capture.default_format, *fmt, fmt.label())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });

            if cfg.capture.default_format == ImageFormat::Jpeg
                && ui
                    .add(
                        egui::Slider::new(&mut cfg.capture.jpeg_quality, 50..=100)
                            .text("JPEG Quality"),
                    )
                    .changed()
            {
                changed = true;
            }

            changed |= ui
                .checkbox(
                    &mut cfg.capture.auto_copy_to_clipboard,
                    "Auto-copy captures to clipboard",
                )
                .changed();
            changed |= ui
                .checkbox(
                    &mut cfg.capture.auto_save_to_disk,
                    "Auto-save captures to disk",
                )
                .changed();
            changed |= ui
                .checkbox(
                    &mut cfg.capture.show_magnifier,
                    "Show 8x pixel magnifier loupe & hex picker",
                )
                .changed();
            changed |= ui
                .add(
                    egui::Slider::new(&mut cfg.capture.delay_seconds, 1..=15)
                        .text("Delayed Capture timer (seconds)"),
                )
                .changed();
        });

        if changed {
            config::sanitize_config(cfg);
            actions.push(SettingsAction::SaveConfig(Box::new(cfg.clone())));
        }
    }

    fn render_video_tab(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        probe: &ProbeResult,
        replay_active: bool,
        actions: &mut Vec<SettingsAction>,
    ) {
        ui.heading("Video, Audio & Instant Replay");
        ui.add_space(10.0);
        let mut changed = false;

        // FFmpeg Probe Status Banner
        let status_color = if probe.is_ffmpeg_available() {
            theme::SUCCESS
        } else {
            theme::DANGER
        };
        egui::Frame::none()
            .fill(theme::PANEL_BG)
            .stroke(Stroke::new(1.0_f32, status_color))
            .rounding(theme::card_rounding())
            .inner_margin(egui::Margin::same(14.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let msg = if let Some(ref path) = probe.ffmpeg_path {
                        format!(
                            "FFmpeg Ready ({}) • Active Encoder: {}",
                            path.display(),
                            probe.resolve_encoder(cfg.video.encoder)
                        )
                    } else {
                        "FFmpeg Not Detected — Install FFmpeg in PATH or set executable path below."
                            .to_string()
                    };
                    ui.label(egui::RichText::new(msg).strong().color(status_color));
                });
                if !probe.available_encoders.is_empty() {
                    ui.label(
                        egui::RichText::new(format!(
                            "Probed encoders: {}",
                            probe.available_encoders.join(", ")
                        ))
                        .size(12.0)
                        .color(theme::TEXT_SECONDARY),
                    );
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Custom FFmpeg path:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ffmpeg_path_text)
                            .desired_width(340.0)
                            .hint_text("Leave blank to auto-detect in PATH"),
                    );
                    if ui.button("Apply & Re-probe").clicked() {
                        let trimmed = self.ffmpeg_path_text.trim();
                        cfg.video.ffmpeg_path = if trimmed.is_empty() {
                            None
                        } else {
                            Some(PathBuf::from(trimmed))
                        };
                        actions.push(SettingsAction::SaveConfig(Box::new(cfg.clone())));
                        actions.push(SettingsAction::ReprobeFfmpeg(cfg.video.ffmpeg_path.clone()));
                    }
                });
            });

        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new("Encoder & Quality").strong());
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label("Frame Rate:");
                changed |= ui
                    .selectable_value(&mut cfg.video.fps, 30, "30 FPS")
                    .changed();
                changed |= ui
                    .selectable_value(&mut cfg.video.fps, 60, "60 FPS")
                    .changed();
            });

            egui::ComboBox::from_label("Encoder Preference")
                .selected_text(cfg.video.encoder.label())
                .show_ui(ui, |ui| {
                    for enc in EncoderPreference::all() {
                        changed |= ui
                            .selectable_value(&mut cfg.video.encoder, *enc, enc.label())
                            .changed();
                    }
                });

            egui::ComboBox::from_label("Quality Preset")
                .selected_text(cfg.video.quality_preset.label())
                .show_ui(ui, |ui| {
                    for q in QualityPreset::all() {
                        changed |= ui
                            .selectable_value(&mut cfg.video.quality_preset, *q, q.label())
                            .changed();
                    }
                });
        });

        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new("Audio Capture (DirectShow)").strong());
            ui.add_space(6.0);

            let sys_label = if let Some(ref dev) = probe.loopback_device {
                format!("Record System Audio ({dev})")
            } else {
                "Record System Audio (no loopback device detected — enable Stereo Mix or virtual-audio-capturer)"
                    .to_string()
            };
            changed |= ui
                .checkbox(&mut cfg.video.record_system_audio, sys_label)
                .changed();

            changed |= ui
                .checkbox(&mut cfg.video.record_microphone, "Record Microphone")
                .changed();

            if cfg.video.record_microphone {
                let selected_name = cfg
                    .video
                    .mic_device_name
                    .as_deref()
                    .unwrap_or("Default (first detected)");
                egui::ComboBox::from_label("Microphone Device")
                    .selected_text(selected_name)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(&mut cfg.video.mic_device_name, None, "Default")
                            .changed()
                        {
                            changed = true;
                        }
                        for dev in &probe.audio_devices {
                            if ui
                                .selectable_value(
                                    &mut cfg.video.mic_device_name,
                                    Some(dev.clone()),
                                    dev,
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            }
        });

        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new("Instant Replay & GIF Export").strong());
            ui.add_space(6.0);

            let mut replay_toggle = cfg.video.replay_enabled;
            if ui
                .checkbox(
                    &mut replay_toggle,
                    format!(
                        "Enable Instant Replay rolling buffer ({})",
                        if replay_active { "Running" } else { "Stopped" }
                    ),
                )
                .changed()
            {
                cfg.video.replay_enabled = replay_toggle;
                changed = true;
                actions.push(SettingsAction::ToggleReplay(replay_toggle));
            }
            changed |= ui
                .add(
                    egui::Slider::new(&mut cfg.video.replay_duration_secs, 15..=60)
                        .text("Replay Duration (seconds)"),
                )
                .changed();

            ui.separator();
            changed |= ui
                .checkbox(
                    &mut cfg.video.export_after_record_gif,
                    "Auto-export recording to GIF (two-pass palettegen)",
                )
                .changed();
            changed |= ui
                .add(egui::Slider::new(&mut cfg.video.gif_fps, 5..=30).text("GIF / WebP FPS"))
                .changed();
            changed |= ui
                .add(
                    egui::Slider::new(&mut cfg.video.gif_max_width, 320..=1920)
                        .text("GIF / WebP Max Width (px)"),
                )
                .changed();
        });

        if changed {
            config::sanitize_config(cfg);
            actions.push(SettingsAction::SaveConfig(Box::new(cfg.clone())));
        }
    }

    fn render_general_tab(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        actions: &mut Vec<SettingsAction>,
    ) {
        ui.heading("General & About");
        ui.add_space(10.0);
        let mut changed = false;

        card(ui, |ui| {
            let mut startup = cfg.general.start_with_windows;
            if ui
                .checkbox(&mut startup, "Start QuickCap automatically with Windows")
                .changed()
            {
                cfg.general.start_with_windows = startup;
                changed = true;
                actions.push(SettingsAction::SetStartWithWindows(startup));
            }
            changed |= ui
                .checkbox(
                    &mut cfg.general.show_toast_notifications,
                    "Show floating toast notification after captures",
                )
                .changed();
            changed |= ui
                .add(
                    egui::Slider::new(&mut cfg.general.toast_duration_secs, 2.0..=10.0)
                        .text("Toast duration (seconds)"),
                )
                .changed();
            changed |= ui
                .add(
                    egui::Slider::new(&mut cfg.general.max_history_items, 10..=200)
                        .text("Max history items"),
                )
                .changed();

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Open Config Directory").clicked() {
                    let _ = open::that(config::app_data_dir());
                }
                if ui.button("Reset All Settings to Defaults").clicked() {
                    actions.push(SettingsAction::ResetDefaults);
                }
            });
        });

        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(egui::RichText::new("About QuickCap").strong());
            ui.label(
                egui::RichText::new(
                    "Lightweight, native Windows screenshot, annotation, OCR, and hardware-accelerated video recording utility built in Rust.",
                )
                .color(theme::TEXT_SECONDARY),
            );
            ui.label(
                egui::RichText::new(format!("Config path: {}", config::config_path().display()))
                    .monospace()
                    .size(11.5)
                    .color(theme::TEXT_SECONDARY),
            );
        });

        if changed {
            config::sanitize_config(cfg);
            actions.push(SettingsAction::SaveConfig(Box::new(cfg.clone())));
        }
    }
}

fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(theme::PANEL_BG)
        .stroke(Stroke::new(1.0_f32, theme::BORDER))
        .rounding(theme::card_rounding())
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, add_contents);
}
