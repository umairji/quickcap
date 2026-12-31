use std::path::PathBuf;
use std::time::Instant;

use egui::{
    Align2, Color32, ColorImage, FontId, Pos2, Rect, Rounding, Stroke, TextureHandle,
    TextureOptions, Vec2, ViewportBuilder, ViewportId,
};

use crate::events::{ToastNotification, ToastPayloadKind};
use crate::ui::theme;
use crate::win32;

const TOAST_WINDOW_TITLE: &str = "QuickCap Toast Notification";
const TOAST_WIDTH: f32 = 340.0;
const TOAST_HEIGHT: f32 = 104.0;

#[derive(Debug)]
pub enum ToastAction {
    Copy,
    Pin,
    OpenFolder(PathBuf),
    Delete {
        path: Option<PathBuf>,
        history_id: Option<String>,
    },
    Dismiss,
}

pub struct ActiveToast {
    pub notification: ToastNotification,
    thumb_texture: Option<TextureHandle>,
    remaining_secs: f32,
    last_tick: Instant,
    win32_configured: bool,
}

impl ActiveToast {
    pub fn new(notification: ToastNotification, duration_secs: f32) -> Self {
        Self {
            notification,
            thumb_texture: None,
            remaining_secs: duration_secs.max(1.0),
            last_tick: Instant::now(),
            win32_configured: false,
        }
    }

    pub fn viewport_id() -> ViewportId {
        ViewportId::from_hash_of("quickcap_toast_notification")
    }

    fn ensure_thumbnail(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if self.thumb_texture.is_none() {
            if let ToastPayloadKind::Image { ref thumbnail } = self.notification.kind {
                let ci = ColorImage::from_rgba_unmultiplied(
                    [thumbnail.width() as usize, thumbnail.height() as usize],
                    thumbnail.as_raw(),
                );
                let tex = ctx.load_texture(
                    format!("quickcap_toast_thumb_{}", self.notification.id),
                    ci,
                    TextureOptions::LINEAR,
                );
                self.thumb_texture = Some(tex);
            }
        }
        self.thumb_texture.as_ref().map(|t| t.id())
    }

    pub fn show(&mut self, root_ctx: &egui::Context) -> Option<ToastAction> {
        let ppp = root_ctx.pixels_per_point().max(1.0);
        let work = win32::get_primary_work_area();
        let pos_x = (work.x + work.width as i32) as f32 / ppp - TOAST_WIDTH - 16.0;
        let pos_y = (work.y + work.height as i32) as f32 / ppp - TOAST_HEIGHT - 16.0;

        let builder = ViewportBuilder::default()
            .with_title(TOAST_WINDOW_TITLE)
            .with_position(Pos2::new(pos_x.max(8.0), pos_y.max(8.0)))
            .with_inner_size(Vec2::new(TOAST_WIDTH, TOAST_HEIGHT))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false);

        let mut action = None;

        root_ctx.show_viewport_immediate(Self::viewport_id(), builder, |ctx, _class| {
            theme::apply_theme(ctx);
            if !self.win32_configured
                && win32::configure_overlay_window_by_title(TOAST_WINDOW_TITLE, true, false, true)
            {
                self.win32_configured = true;
            }

            let hovered = ctx.input(|i| i.pointer.hover_pos().is_some());
            let now = Instant::now();
            let dt = (now - self.last_tick).as_secs_f32().min(0.25);
            self.last_tick = now;
            if !hovered {
                self.remaining_secs -= dt;
                if self.remaining_secs <= 0.0 {
                    action = Some(ToastAction::Dismiss);
                    return;
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(50));

            let thumb_id = self.ensure_thumbnail(ctx);
            let accent = match self.notification.kind {
                ToastPayloadKind::Error => theme::DANGER,
                ToastPayloadKind::Ocr => theme::SUCCESS,
                ToastPayloadKind::Video => theme::DANGER,
                _ => theme::ACCENT,
            };

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(15, 23, 42, 245))
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .rounding(theme::pill_rounding())
                        .inner_margin(egui::Margin::same(10.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        // Thumbnail / badge icon
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(64.0), egui::Sense::hover());
                        ui.painter().rect_filled(
                            icon_rect,
                            theme::card_rounding(),
                            theme::PANEL_BG,
                        );
                        if let Some(tid) = thumb_id {
                            ui.painter().image(
                                tid,
                                icon_rect.shrink(2.0),
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        } else {
                            let badge = match self.notification.kind {
                                ToastPayloadKind::Ocr => "OCR",
                                ToastPayloadKind::Video => "REC",
                                ToastPayloadKind::Error => "ERR",
                                _ => "QC",
                            };
                            ui.painter().text(
                                icon_rect.center(),
                                Align2::CENTER_CENTER,
                                badge,
                                FontId::proportional(16.0),
                                accent,
                            );
                        }
                        ui.painter().rect_stroke(
                            icon_rect,
                            theme::card_rounding(),
                            Stroke::new(1.0_f32, accent),
                        );

                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&self.notification.title)
                                        .strong()
                                        .color(theme::TEXT_PRIMARY)
                                        .size(13.0),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("×").on_hover_text("Dismiss").clicked()
                                        {
                                            action = Some(ToastAction::Dismiss);
                                        }
                                    },
                                );
                            });
                            ui.label(
                                egui::RichText::new(&self.notification.subtitle)
                                    .size(11.5)
                                    .color(theme::TEXT_SECONDARY),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if (self.notification.image_for_actions.is_some()
                                    || matches!(self.notification.kind, ToastPayloadKind::Ocr))
                                    && ui.small_button("Copy").clicked()
                                {
                                    action = Some(ToastAction::Copy);
                                }
                                if self.notification.image_for_actions.is_some()
                                    && ui.small_button("Pin").clicked()
                                {
                                    action = Some(ToastAction::Pin);
                                }
                                if let Some(ref p) = self.notification.file_path {
                                    if ui.small_button("Open").clicked() {
                                        action = Some(ToastAction::OpenFolder(p.clone()));
                                    }
                                    if ui.small_button("Delete").clicked() {
                                        action = Some(ToastAction::Delete {
                                            path: Some(p.clone()),
                                            history_id: self.notification.history_id.clone(),
                                        });
                                    }
                                }
                            });
                        });
                    });

                    // Subtle bottom countdown bar
                    let bar_rect = ui.max_rect();
                    let frac = (self.remaining_secs / 4.0).clamp(0.0, 1.0);
                    let progress = Rect::from_min_size(
                        Pos2::new(bar_rect.left(), bar_rect.bottom() - 2.0),
                        Vec2::new(bar_rect.width() * frac, 2.0),
                    );
                    ui.painter()
                        .rect_filled(progress, Rounding::same(1.0), accent);
                });
        });

        action
    }
}
