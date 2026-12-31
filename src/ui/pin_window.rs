use egui::{
    Color32, ColorImage, Key, Pos2, Rect, Rounding, Sense, Stroke, TextureHandle, TextureOptions,
    Vec2, ViewportBuilder, ViewportCommand, ViewportId,
};
use image::RgbaImage;

use crate::ui::theme;

#[derive(Debug)]
pub enum PinAction {
    CopyImage(RgbaImage),
    SaveAs(RgbaImage),
    Close,
}

pub struct PinnedWindow {
    pub id: u64,
    pub image: RgbaImage,
    texture: Option<TextureHandle>,
    pub zoom: f32,
    pub opacity: f32,
    base_size: Vec2,
    pending_resize: bool,
    initial_pos: Pos2,
}

impl PinnedWindow {
    pub fn new(id: u64, image: RgbaImage, offset_index: usize) -> Self {
        let w = image.width().max(32) as f32;
        let h = image.height().max(32) as f32;
        // Fit very large captures to a sensible initial floating size while allowing zoom up to 300%
        let scale = (640.0 / w.max(h)).min(1.0);
        let shift = (offset_index % 6) as f32 * 28.0;
        Self {
            id,
            image,
            texture: None,
            zoom: scale,
            opacity: 1.0,
            base_size: Vec2::new(w, h),
            pending_resize: false,
            initial_pos: Pos2::new(120.0 + shift, 120.0 + shift),
        }
    }

    pub fn viewport_id(&self) -> ViewportId {
        ViewportId::from_hash_of(format!("quickcap_pin_window_{}", self.id))
    }

    fn ensure_texture(&mut self, ctx: &egui::Context) -> &TextureHandle {
        if self.texture.is_none() {
            let color_image = ColorImage::from_rgba_unmultiplied(
                [self.image.width() as usize, self.image.height() as usize],
                self.image.as_raw(),
            );
            let tex = ctx.load_texture(
                format!("quickcap_pin_tex_{}", self.id),
                color_image,
                TextureOptions::LINEAR,
            );
            self.texture = Some(tex);
        }
        self.texture.as_ref().expect("pin texture initialized")
    }

    pub fn show(&mut self, root_ctx: &egui::Context) -> Option<PinAction> {
        let target_size = (self.base_size * self.zoom).max(Vec2::new(64.0, 48.0));
        let builder = ViewportBuilder::default()
            .with_title(format!("QuickCap Pin #{}", self.id))
            .with_position(self.initial_pos)
            .with_inner_size(target_size)
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_resizable(true);

        let mut action = None;
        let vid = self.viewport_id();

        root_ctx.show_viewport_immediate(vid, builder, |ctx, _class| {
            theme::apply_theme(ctx);
            if ctx.input(|i| i.viewport().close_requested()) {
                action = Some(PinAction::Close);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                action = Some(PinAction::Close);
                return;
            }

            // Scroll zooms (25%–300%), Ctrl+Scroll adjusts opacity (30%–100%).
            let (scroll_y, ctrl_down) = ctx.input(|i| (i.raw_scroll_delta.y, i.modifiers.ctrl));
            if scroll_y.abs() > 0.1 {
                if ctrl_down {
                    self.opacity = (self.opacity + scroll_y * 0.0015).clamp(0.30, 1.0);
                } else {
                    let factor = if scroll_y > 0.0 { 1.1 } else { 0.91 };
                    self.zoom = (self.zoom * factor).clamp(0.25, 3.0);
                    self.pending_resize = true;
                }
            }

            if self.pending_resize {
                let next_size = (self.base_size * self.zoom).max(Vec2::new(64.0, 48.0));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(next_size));
                self.pending_resize = false;
            }

            let tex_id = self.ensure_texture(ctx).id();
            let alpha = (self.opacity * 255.0).round() as u8;
            let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);

            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(ctx, |ui| {
                    let full = ui.max_rect();
                    let resp = ui.allocate_rect(full, Sense::click_and_drag());
                    ui.painter().image(
                        tex_id,
                        full,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        tint,
                    );
                    ui.painter().rect_stroke(
                        full,
                        Rounding::ZERO,
                        Stroke::new(1.5_f32, theme::ACCENT.linear_multiply(self.opacity)),
                    );

                    // Drag anywhere on the pinned image to move the floating window
                    if resp.drag_started() {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }

                    // Show compact zoom/opacity pill while hovered
                    if resp.hovered() {
                        let badge = format!(
                            "{}% • {}%",
                            (self.zoom * 100.0).round() as u32,
                            (self.opacity * 100.0).round() as u32
                        );
                        let badge_rect = Rect::from_min_size(
                            Pos2::new(full.left() + 6.0, full.top() + 6.0),
                            Vec2::new(92.0, 22.0),
                        );
                        ui.painter().rect_filled(
                            badge_rect,
                            theme::button_rounding(),
                            Color32::from_rgba_unmultiplied(15, 23, 42, 220),
                        );
                        ui.painter().text(
                            badge_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            badge,
                            egui::FontId::monospace(10.5),
                            theme::TEXT_PRIMARY,
                        );
                    }

                    resp.context_menu(|ui| {
                        if ui.button("Copy Image").clicked() {
                            action = Some(PinAction::CopyImage(self.image.clone()));
                            ui.close_menu();
                        }
                        if ui.button("Save As...").clicked() {
                            action = Some(PinAction::SaveAs(self.image.clone()));
                            ui.close_menu();
                        }
                        if ui.button("Reset Zoom (100%)").clicked() {
                            self.zoom = 1.0;
                            self.opacity = 1.0;
                            self.pending_resize = true;
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Close (Esc)").clicked() {
                            action = Some(PinAction::Close);
                            ui.close_menu();
                        }
                    });
                });
        });

        action
    }
}
