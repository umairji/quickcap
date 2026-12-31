use std::time::Instant;

use egui::{Color32, FontId, Pos2, Rounding, Stroke, Vec2, ViewportBuilder, ViewportId};

use crate::events::ScreenRect;
use crate::ui::theme;
use crate::win32;

const HUD_PILL_TITLE: &str = "QuickCap Recording HUD";
const HUD_BORDER_TITLE: &str = "QuickCap Recording Border";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecHudAction {
    TogglePause,
    ToggleMute,
    Stop,
    Cancel,
}

pub struct RecordingHudState {
    pub started_at: Instant,
    pub paused: bool,
    pub muted: bool,
    pub has_audio: bool,
    pub encoder: String,
    pub region: Option<ScreenRect>,
    pill_win32_configured: bool,
    border_win32_configured: bool,
    accumulated_secs: u64,
    last_resume: Option<Instant>,
}

impl RecordingHudState {
    pub fn new(encoder: String, has_audio: bool, region: Option<ScreenRect>) -> Self {
        let now = Instant::now();
        Self {
            started_at: now,
            paused: false,
            muted: false,
            has_audio,
            encoder,
            region,
            pill_win32_configured: false,
            border_win32_configured: false,
            accumulated_secs: 0,
            last_resume: Some(now),
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        if paused && !self.paused {
            if let Some(resumed) = self.last_resume.take() {
                self.accumulated_secs += resumed.elapsed().as_secs();
            }
            self.paused = true;
        } else if !paused && self.paused {
            self.last_resume = Some(Instant::now());
            self.paused = false;
        }
    }

    pub fn elapsed_secs(&self) -> u64 {
        let cur = self.last_resume.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        self.accumulated_secs + cur
    }

    pub fn show(&mut self, root_ctx: &egui::Context) -> Option<RecHudAction> {
        let mut action = None;
        let ppp = root_ctx.pixels_per_point().max(1.0);

        // 1. Floating Recording Control Pill (top-center, WDA_EXCLUDEFROMCAPTURE)
        let work = win32::get_primary_work_area();
        let pill_w = if self.has_audio { 370.0 } else { 310.0 };
        let pill_h = 46.0;
        let pill_x = (work.x as f32 + work.width as f32 * 0.5) / ppp - pill_w * 0.5;
        let pill_y = work.y as f32 / ppp + 14.0;

        let pill_builder = ViewportBuilder::default()
            .with_title(HUD_PILL_TITLE)
            .with_position(Pos2::new(pill_x.max(8.0), pill_y.max(4.0)))
            .with_inner_size(Vec2::new(pill_w, pill_h))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false);

        root_ctx.show_viewport_immediate(
            ViewportId::from_hash_of("quickcap_rec_hud_pill"),
            pill_builder,
            |ctx, _class| {
                theme::apply_theme(ctx);
                if !self.pill_win32_configured
                    && win32::configure_overlay_window_by_title(HUD_PILL_TITLE, true, false, true)
                {
                    self.pill_win32_configured = true;
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(200));

                let elapsed = self.elapsed_secs();
                let mm = elapsed / 60;
                let ss = elapsed % 60;
                let pulse_on =
                    !self.paused && (self.started_at.elapsed().as_millis() / 500).is_multiple_of(2);

                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(15, 23, 42, 240))
                            .stroke(Stroke::new(
                                1.5_f32,
                                if self.paused {
                                    theme::WARNING
                                } else {
                                    theme::DANGER
                                },
                            ))
                            .rounding(theme::pill_rounding())
                            .inner_margin(egui::Margin::symmetric(12.0, 8.0)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal_centered(|ui| {
                            let (dot_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                            let dot_color = if self.paused {
                                theme::WARNING
                            } else if pulse_on {
                                theme::DANGER
                            } else {
                                Color32::from_rgb(127, 29, 29)
                            };
                            ui.painter()
                                .circle_filled(dot_rect.center(), 5.0, dot_color);

                            ui.label(
                                egui::RichText::new(format!("{mm:02}:{ss:02}"))
                                    .font(FontId::monospace(14.5))
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            )
                            .on_hover_text(format!("Encoder: {}", self.encoder));

                            ui.separator();

                            let pause_lbl = if self.paused { "Resume" } else { "Pause" };
                            if ui.small_button(pause_lbl).clicked() {
                                action = Some(RecHudAction::TogglePause);
                            }

                            if self.has_audio {
                                let mute_lbl = if self.muted { "Unmute" } else { "Mute" };
                                if ui.small_button(mute_lbl).clicked() {
                                    action = Some(RecHudAction::ToggleMute);
                                }
                            }

                            let stop_btn = egui::Button::new(
                                egui::RichText::new("Stop").color(Color32::WHITE).strong(),
                            )
                            .fill(theme::DANGER)
                            .rounding(theme::button_rounding());
                            if ui.add(stop_btn).clicked() {
                                action = Some(RecHudAction::Stop);
                            }

                            if ui
                                .small_button("×")
                                .on_hover_text("Cancel & discard")
                                .clicked()
                            {
                                action = Some(RecHudAction::Cancel);
                            }
                        });
                    });
            },
        );

        // 2. Non-interactive 2px red border around custom recording region
        if let Some(region) = self.region {
            let border_pos =
                Pos2::new((region.x as f32 - 3.0) / ppp, (region.y as f32 - 3.0) / ppp);
            let border_size = Vec2::new(
                (region.width as f32 + 6.0) / ppp,
                (region.height as f32 + 6.0) / ppp,
            );
            let border_builder = ViewportBuilder::default()
                .with_title(HUD_BORDER_TITLE)
                .with_position(border_pos)
                .with_inner_size(border_size)
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(false)
                .with_always_on_top()
                .with_mouse_passthrough(true)
                .with_taskbar(false)
                .with_active(false);

            root_ctx.show_viewport_immediate(
                ViewportId::from_hash_of("quickcap_rec_region_border"),
                border_builder,
                |ctx, _class| {
                    if !self.border_win32_configured
                        && win32::configure_overlay_window_by_title(
                            HUD_BORDER_TITLE,
                            true,
                            true,
                            true,
                        )
                    {
                        self.border_win32_configured = true;
                    }
                    egui::CentralPanel::default()
                        .frame(egui::Frame::none())
                        .show(ctx, |ui| {
                            let rect = ui.max_rect().shrink(1.0);
                            let stroke_color = if self.paused {
                                theme::WARNING
                            } else {
                                theme::DANGER
                            };
                            ui.painter().rect_stroke(
                                rect,
                                Rounding::ZERO,
                                Stroke::new(2.0_f32, stroke_color),
                            );
                        });
                },
            );
        }

        action
    }
}
