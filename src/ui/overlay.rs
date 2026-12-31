use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, ColorImage, CursorIcon, FontId, Id, Key, Order, Painter, Pos2, Rect, Rounding,
    Sense, Stroke, TextureHandle, TextureOptions, Vec2, ViewportBuilder, ViewportId,
};
use image::RgbaImage;

use crate::annotation::model::{Annotation, AnnotationTool, PointF, RgbaColor, UndoStack};
use crate::annotation::render::bake_annotations;
use crate::capture::screen::CapturedFrame;
use crate::events::ScreenRect;
use crate::ui::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayMode {
    Screenshot,
    RecordRegion,
    OcrRegion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    Move,
}

#[derive(Debug)]
pub enum OverlayAction {
    ConfirmScreenshot { image: RgbaImage, pin_after: bool },
    ConfirmOcr { image: RgbaImage },
    ConfirmRecordRegion { global_rect: ScreenRect },
    CopyHex(String),
    Cancel,
}

pub struct OverlayState {
    pub mode: OverlayMode,
    pub frame: CapturedFrame,
    pub show_magnifier: bool,
    texture: Option<TextureHandle>,
    loupe_texture: Option<TextureHandle>,
    last_loupe_px: Option<(i32, i32)>,
    selection: Option<ScreenRect>,
    creating_from: Option<PointF>,
    active_handle: Option<ResizeHandle>,
    drag_start_px: PointF,
    drag_initial_rect: ScreenRect,
    tool: AnnotationTool,
    color: RgbaColor,
    stroke_width: f32,
    undo_stack: UndoStack,
    draft_annotation: Option<Annotation>,
    copied_hex_feedback: Option<(String, Instant)>,
    initialized_focus: bool,
}

impl OverlayState {
    pub fn new(mode: OverlayMode, frame: CapturedFrame, show_magnifier: bool) -> Self {
        Self {
            mode,
            frame,
            show_magnifier,
            texture: None,
            loupe_texture: None,
            last_loupe_px: None,
            selection: None,
            creating_from: None,
            active_handle: None,
            drag_start_px: PointF::new(0.0, 0.0),
            drag_initial_rect: ScreenRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            tool: AnnotationTool::Select,
            color: RgbaColor::rgb(239, 68, 68),
            stroke_width: 4.0,
            undo_stack: UndoStack::default(),
            draft_annotation: None,
            copied_hex_feedback: None,
            initialized_focus: false,
        }
    }

    pub fn viewport_id() -> ViewportId {
        ViewportId::from_hash_of("quickcap_region_overlay")
    }

    fn ensure_texture(&mut self, ctx: &egui::Context) -> &TextureHandle {
        if self.texture.is_none() {
            let color_image = ColorImage::from_rgba_unmultiplied(
                [self.frame.width as usize, self.frame.height as usize],
                self.frame.image.as_raw(),
            );
            let tex =
                ctx.load_texture("quickcap_frozen_frame", color_image, TextureOptions::LINEAR);
            self.texture = Some(tex);
        }
        self.texture.as_ref().expect("texture initialized")
    }

    fn update_loupe_texture(&mut self, ctx: &egui::Context, cx: i32, cy: i32) -> &TextureHandle {
        const PATCH: i32 = 15;
        const HALF: i32 = PATCH / 2;

        if self.last_loupe_px != Some((cx, cy)) || self.loupe_texture.is_none() {
            let mut pixels = vec![0u8; (PATCH * PATCH * 4) as usize];
            for py in 0..PATCH {
                for px in 0..PATCH {
                    let sx = cx + px - HALF;
                    let sy = cy + py - HALF;
                    let dst = ((py * PATCH + px) * 4) as usize;
                    if sx >= 0
                        && sy >= 0
                        && sx < self.frame.width as i32
                        && sy < self.frame.height as i32
                    {
                        let p = self.frame.image.get_pixel(sx as u32, sy as u32);
                        pixels[dst] = p[0];
                        pixels[dst + 1] = p[1];
                        pixels[dst + 2] = p[2];
                        pixels[dst + 3] = 255;
                    } else {
                        pixels[dst] = 15;
                        pixels[dst + 1] = 23;
                        pixels[dst + 2] = 42;
                        pixels[dst + 3] = 255;
                    }
                }
            }
            let image =
                ColorImage::from_rgba_unmultiplied([PATCH as usize, PATCH as usize], &pixels);
            self.loupe_texture =
                Some(ctx.load_texture("quickcap_loupe_patch", image, TextureOptions::NEAREST));
            self.last_loupe_px = Some((cx, cy));
        }
        self.loupe_texture
            .as_ref()
            .expect("loupe texture initialized")
    }

    fn build_final_crop(&self, rect: ScreenRect) -> Option<RgbaImage> {
        let clamped = rect.clamp_to_bounds(self.frame.width, self.frame.height);
        let mut cropped = self.frame.crop_rect(clamped)?;
        if self.mode == OverlayMode::Screenshot && !self.undo_stack.items().is_empty() {
            bake_annotations(
                &mut cropped,
                self.undo_stack.items(),
                clamped.x as f32,
                clamped.y as f32,
            );
        }
        Some(cropped)
    }

    pub fn show(&mut self, root_ctx: &egui::Context) -> Option<OverlayAction> {
        let ppp = root_ctx.pixels_per_point().max(1.0);
        let win_pos = Pos2::new(
            self.frame.origin_x as f32 / ppp,
            self.frame.origin_y as f32 / ppp,
        );
        let win_size = Vec2::new(
            self.frame.width as f32 / ppp,
            self.frame.height as f32 / ppp,
        );

        let builder = ViewportBuilder::default()
            .with_title("QuickCap Region Overlay")
            .with_position(win_pos)
            .with_inner_size(win_size)
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(true);

        let mut action: Option<OverlayAction> = None;

        root_ctx.show_viewport_immediate(Self::viewport_id(), builder, |ctx, _class| {
            theme::apply_theme(ctx);
            if !self.initialized_focus {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.initialized_focus = true;
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                action = Some(OverlayAction::Cancel);
                return;
            }

            let cur_ppp = ctx.pixels_per_point().max(1.0);
            let accent = match self.mode {
                OverlayMode::RecordRegion => theme::DANGER,
                _ => theme::ACCENT,
            };

            // Keyboard shortcuts
            let mut key_copy_hex = false;
            ctx.input(|i| {
                if i.key_pressed(Key::Escape) {
                    action = Some(OverlayAction::Cancel);
                }
                if i.modifiers.ctrl && i.key_pressed(Key::Z) {
                    if i.modifiers.shift {
                        self.undo_stack.redo();
                    } else {
                        self.undo_stack.undo();
                    }
                }
                if i.modifiers.ctrl && i.key_pressed(Key::Y) {
                    self.undo_stack.redo();
                }
                if i.key_pressed(Key::C) && !i.modifiers.ctrl {
                    key_copy_hex = true;
                }
                if let Some(ref mut sel) = self.selection {
                    let step = if i.modifiers.shift { 10 } else { 1 };
                    if i.key_pressed(Key::ArrowLeft) {
                        sel.x = (sel.x - step).max(0);
                    }
                    if i.key_pressed(Key::ArrowRight) {
                        sel.x =
                            (sel.x + step).min(self.frame.width.saturating_sub(sel.width) as i32);
                    }
                    if i.key_pressed(Key::ArrowUp) {
                        sel.y = (sel.y - step).max(0);
                    }
                    if i.key_pressed(Key::ArrowDown) {
                        sel.y =
                            (sel.y + step).min(self.frame.height.saturating_sub(sel.height) as i32);
                    }
                }
                if i.key_pressed(Key::Enter) {
                    if let Some(sel) = self.selection {
                        action = self.confirm_selection(sel, false);
                    }
                }
                if self.mode == OverlayMode::Screenshot
                    && !i.modifiers.ctrl
                    && i.key_pressed(Key::P)
                {
                    if let Some(sel) = self.selection {
                        action = self.confirm_selection(sel, true);
                    }
                }
                if self.mode == OverlayMode::Screenshot
                    && !i.modifiers.ctrl
                    && i.key_pressed(Key::T)
                {
                    if let Some(sel) = self.selection {
                        if let Some(crop) = self.build_final_crop(sel) {
                            action = Some(OverlayAction::ConfirmOcr { image: crop });
                        }
                    }
                }
            });

            if action.is_some() {
                return;
            }

            let tex_id = self.ensure_texture(ctx).id();
            let screen_rect = ctx.screen_rect();

            let mut toolbar_rect: Option<Rect> = None;

            // Central interactive full-screen frozen canvas
            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(ctx, |ui| {
                    let response = ui.allocate_rect(screen_rect, Sense::click_and_drag());
                    let painter = ui.painter();

                    // 1. Frozen desktop background
                    painter.image(
                        tex_id,
                        screen_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );

                    // 2. Dark scrim outside selection box (keeping selection crisp & un-dimmed)
                    let sel_logical = self.selection.map(|s| rect_phys_to_logical(s, cur_ppp));
                    if let Some(sr) = sel_logical {
                        draw_outside_scrim(painter, screen_rect, sr);
                    } else {
                        painter.rect_filled(screen_rect, Rounding::ZERO, theme::SCRIM);
                    }

                    // 3. Render committed annotations + active draft preview
                    if self.mode == OverlayMode::Screenshot {
                        for item in self.undo_stack.items() {
                            draw_annotation_preview(painter, item, cur_ppp);
                        }
                        if let Some(ref draft) = self.draft_annotation {
                            draw_annotation_preview(painter, draft, cur_ppp);
                        }
                    }

                    // 4. Selection border, handles, dimension pill
                    if let Some(sel) = self.selection {
                        let sr = rect_phys_to_logical(sel, cur_ppp);
                        painter.rect_stroke(sr, Rounding::ZERO, Stroke::new(1.5_f32, accent));
                        draw_resize_handles(painter, sr, accent);
                        draw_dimension_pill(painter, sr, sel, screen_rect, accent);
                    } else {
                        // Subtle top-center mode banner before user drags
                        let banner = match self.mode {
                            OverlayMode::Screenshot => {
                                "Drag to select region  •  [C] Copy Hex  •  [Esc] Cancel"
                            }
                            OverlayMode::RecordRegion => {
                                "Drag to select recording area  •  [Enter] Start  •  [Esc] Cancel"
                            }
                            OverlayMode::OcrRegion => {
                                "Drag over text to extract via OCR  •  [Esc] Cancel"
                            }
                        };
                        let pill_pos = Pos2::new(screen_rect.center().x, screen_rect.top() + 36.0);
                        let galley = painter.layout_no_wrap(
                            banner.to_string(),
                            FontId::proportional(13.5),
                            theme::TEXT_PRIMARY,
                        );
                        let pill_rect =
                            Rect::from_center_size(pill_pos, galley.size() + Vec2::new(28.0, 14.0));
                        painter.rect_filled(
                            pill_rect,
                            theme::pill_rounding(),
                            Color32::from_rgba_unmultiplied(15, 23, 42, 235),
                        );
                        painter.rect_stroke(
                            pill_rect,
                            theme::pill_rounding(),
                            Stroke::new(1.0_f32, accent),
                        );
                        painter.galley(
                            Pos2::new(
                                pill_rect.center().x - galley.size().x * 0.5,
                                pill_rect.center().y - galley.size().y * 0.5,
                            ),
                            galley,
                            theme::TEXT_PRIMARY,
                        );
                    }

                    // 5. Floating toolbar when selection is finished (not actively dragging a new box)
                    if let Some(sel) = self.selection {
                        if self.creating_from.is_none() && sel.width >= 8 && sel.height >= 8 {
                            let sr = rect_phys_to_logical(sel, cur_ppp);
                            let tb_action = self.draw_floating_toolbar(
                                ctx,
                                sr,
                                screen_rect,
                                sel,
                                &mut toolbar_rect,
                            );
                            if tb_action.is_some() {
                                action = tb_action;
                            }
                        }
                    }

                    // 6. Pointer interaction (ignore events inside toolbar)
                    let pointer_pos =
                        ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
                    let over_toolbar = pointer_pos
                        .zip(toolbar_rect)
                        .is_some_and(|(p, r)| r.contains(p));

                    if !over_toolbar && action.is_none() {
                        self.handle_pointer(ctx, &response, cur_ppp, &mut action);
                    }

                    // 7. Copy hex color on 'C'
                    if key_copy_hex {
                        if let Some(pos) = pointer_pos {
                            let px = (pos.x * cur_ppp).round() as i32;
                            let py = (pos.y * cur_ppp).round() as i32;
                            if let Some((_, _, _, hex)) = self.frame.pixel_hex(px, py) {
                                self.copied_hex_feedback = Some((hex.clone(), Instant::now()));
                                action = Some(OverlayAction::CopyHex(hex));
                            }
                        }
                    }

                    // 8. 8x Pixel Magnifier Loupe
                    let should_show_loupe = self.show_magnifier
                        && !over_toolbar
                        && (self.selection.is_none()
                            || self.creating_from.is_some()
                            || self.active_handle.is_some());
                    if should_show_loupe {
                        if let Some(pos) = pointer_pos {
                            let cx = (pos.x * cur_ppp)
                                .round()
                                .clamp(0.0, self.frame.width.saturating_sub(1) as f32)
                                as i32;
                            let cy = (pos.y * cur_ppp)
                                .round()
                                .clamp(0.0, self.frame.height.saturating_sub(1) as f32)
                                as i32;
                            let loupe_tex = self.update_loupe_texture(ctx, cx, cy).id();
                            let color_info = self.frame.pixel_hex(cx, cy).unwrap_or((
                                15,
                                23,
                                42,
                                "#0F172A".to_string(),
                            ));
                            draw_magnifier_loupe(
                                painter,
                                pos,
                                screen_rect,
                                loupe_tex,
                                cx,
                                cy,
                                color_info,
                                self.copied_hex_feedback.as_ref(),
                            );
                        }
                    }
                });

            if let Some((_, t)) = &self.copied_hex_feedback {
                if t.elapsed() > Duration::from_millis(1600) {
                    self.copied_hex_feedback = None;
                } else {
                    ctx.request_repaint_after(Duration::from_millis(80));
                }
            }
        });

        action
    }

    fn confirm_selection(&self, sel: ScreenRect, pin_after: bool) -> Option<OverlayAction> {
        if sel.width < 2 || sel.height < 2 {
            return None;
        }
        match self.mode {
            OverlayMode::Screenshot => {
                let image = self.build_final_crop(sel)?;
                Some(OverlayAction::ConfirmScreenshot { image, pin_after })
            }
            OverlayMode::OcrRegion => {
                let image = self.build_final_crop(sel)?;
                Some(OverlayAction::ConfirmOcr { image })
            }
            OverlayMode::RecordRegion => {
                let clamped = sel.clamp_to_bounds(self.frame.width, self.frame.height);
                let global_rect = ScreenRect {
                    x: self.frame.origin_x + clamped.x,
                    y: self.frame.origin_y + clamped.y,
                    width: clamped.width,
                    height: clamped.height,
                }
                .with_even_dimensions();
                Some(OverlayAction::ConfirmRecordRegion { global_rect })
            }
        }
    }

    fn handle_pointer(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        ppp: f32,
        action: &mut Option<OverlayAction>,
    ) {
        let to_phys = |pos: Pos2| {
            PointF::new(
                (pos.x * ppp).clamp(0.0, self.frame.width as f32),
                (pos.y * ppp).clamp(0.0, self.frame.height as f32),
            )
        };

        // Update cursor icon based on hover handle or active tool
        if let Some(hover) = ctx.input(|i| i.pointer.hover_pos()) {
            let icon = if self.mode == OverlayMode::Screenshot
                && self.selection.is_some()
                && self.tool != AnnotationTool::Select
            {
                CursorIcon::Crosshair
            } else if let Some(sel) = self.selection {
                match hit_test_handles(rect_phys_to_logical(sel, ppp), hover) {
                    Some(ResizeHandle::TopLeft | ResizeHandle::BottomRight) => {
                        CursorIcon::ResizeNwSe
                    }
                    Some(ResizeHandle::TopRight | ResizeHandle::BottomLeft) => {
                        CursorIcon::ResizeNeSw
                    }
                    Some(ResizeHandle::Top | ResizeHandle::Bottom) => CursorIcon::ResizeVertical,
                    Some(ResizeHandle::Left | ResizeHandle::Right) => CursorIcon::ResizeHorizontal,
                    Some(ResizeHandle::Move) => CursorIcon::Grab,
                    None => CursorIcon::Crosshair,
                }
            } else {
                CursorIcon::Crosshair
            };
            ctx.set_cursor_icon(icon);
        }

        // Double-click inside selection confirms immediately
        if response.double_clicked() && self.tool == AnnotationTool::Select {
            if let Some(sel) = self.selection {
                if let Some(pos) = response.interact_pointer_pos() {
                    if rect_phys_to_logical(sel, ppp).contains(pos) {
                        *action = self.confirm_selection(sel, false);
                        return;
                    }
                }
            }
        }

        // Step counter places immediately on single click
        if self.mode == OverlayMode::Screenshot
            && self.tool == AnnotationTool::Step
            && response.clicked()
        {
            if let Some(pos) = response.interact_pointer_pos() {
                let p = to_phys(pos);
                let num = self.undo_stack.next_step_number();
                self.undo_stack.push(Annotation::Step {
                    center: p,
                    number: num,
                    color: self.color,
                    radius: (self.stroke_width * 2.5 + 10.0).max(15.0),
                });
                return;
            }
        }

        if response.drag_started() {
            if let Some(pos) = response.interact_pointer_pos() {
                let p = to_phys(pos);
                if self.mode == OverlayMode::Screenshot
                    && self.selection.is_some()
                    && self.tool != AnnotationTool::Select
                    && self.tool != AnnotationTool::Step
                {
                    self.draft_annotation = match self.tool {
                        AnnotationTool::Arrow => Some(Annotation::Arrow {
                            start: p,
                            end: p,
                            color: self.color,
                            stroke_width: self.stroke_width,
                        }),
                        AnnotationTool::Rect => Some(Annotation::Rect {
                            start: p,
                            end: p,
                            color: self.color,
                            stroke_width: self.stroke_width,
                        }),
                        AnnotationTool::Ellipse => Some(Annotation::Ellipse {
                            start: p,
                            end: p,
                            color: self.color,
                            stroke_width: self.stroke_width,
                        }),
                        AnnotationTool::Pen => Some(Annotation::Pen {
                            points: vec![p],
                            color: self.color,
                            stroke_width: self.stroke_width,
                        }),
                        AnnotationTool::Highlight => Some(Annotation::Highlight {
                            points: vec![p],
                            color: self.color,
                            stroke_width: self.stroke_width,
                        }),
                        AnnotationTool::Blur => Some(Annotation::Blur {
                            start: p,
                            end: p,
                            block_size: (self.stroke_width as u32 * 3).max(10),
                        }),
                        _ => None,
                    };
                } else if let Some(sel) = self.selection {
                    if let Some(handle) = hit_test_handles(rect_phys_to_logical(sel, ppp), pos) {
                        self.active_handle = Some(handle);
                        self.drag_start_px = p;
                        self.drag_initial_rect = sel;
                    } else {
                        self.creating_from = Some(p);
                        self.undo_stack.clear();
                        self.selection = Some(ScreenRect::from_points(
                            p.x as i32, p.y as i32, p.x as i32, p.y as i32,
                        ));
                    }
                } else {
                    self.creating_from = Some(p);
                    self.selection = Some(ScreenRect::from_points(
                        p.x as i32, p.y as i32, p.x as i32, p.y as i32,
                    ));
                }
            }
        }

        if response.dragged() {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                let p = to_phys(pos);
                if let Some(ref mut draft) = self.draft_annotation {
                    match draft {
                        Annotation::Arrow { end, .. }
                        | Annotation::Rect { end, .. }
                        | Annotation::Ellipse { end, .. }
                        | Annotation::Blur { end, .. } => *end = p,
                        Annotation::Pen { points, .. } | Annotation::Highlight { points, .. } => {
                            if points
                                .last()
                                .is_none_or(|last| (last.x - p.x).hypot(last.y - p.y) >= 2.0)
                            {
                                points.push(p);
                            }
                        }
                        Annotation::Step { .. } => {}
                    }
                } else if let Some(origin) = self.creating_from {
                    let rect = ScreenRect::from_points(
                        origin.x.round() as i32,
                        origin.y.round() as i32,
                        p.x.round() as i32,
                        p.y.round() as i32,
                    )
                    .clamp_to_bounds(self.frame.width, self.frame.height);
                    self.selection = Some(rect);
                } else if let Some(handle) = self.active_handle {
                    self.selection = Some(apply_resize_handle(
                        self.drag_initial_rect,
                        handle,
                        p.x - self.drag_start_px.x,
                        p.y - self.drag_start_px.y,
                        self.frame.width,
                        self.frame.height,
                    ));
                }
            }
        }

        if response.drag_stopped() {
            if let Some(draft) = self.draft_annotation.take() {
                self.undo_stack.push(draft);
            }
            self.creating_from = None;
            self.active_handle = None;
            if let Some(sel) = self.selection {
                if sel.width < 4 || sel.height < 4 {
                    self.selection = None;
                }
            }
        }
    }

    fn draw_floating_toolbar(
        &mut self,
        ctx: &egui::Context,
        sr: Rect,
        screen_rect: Rect,
        sel: ScreenRect,
        out_toolbar_rect: &mut Option<Rect>,
    ) -> Option<OverlayAction> {
        let mut action = None;
        let toolbar_width = if self.mode == OverlayMode::Screenshot {
            760.0_f32.min(screen_rect.width() - 16.0)
        } else {
            280.0
        };
        let approx_height = if self.mode == OverlayMode::Screenshot {
            78.0
        } else {
            44.0
        };

        let x = sr.center().x.sub(toolbar_width * 0.5).clamp(
            screen_rect.left() + 8.0,
            (screen_rect.right() - toolbar_width - 8.0).max(8.0),
        );
        let y = if sr.bottom() + approx_height + 14.0 <= screen_rect.bottom() {
            sr.bottom() + 10.0
        } else if sr.top() - approx_height - 14.0 >= screen_rect.top() {
            sr.top() - approx_height - 10.0
        } else {
            (sr.bottom() - approx_height - 10.0).max(screen_rect.top() + 8.0)
        };

        let area_resp = egui::Area::new(Id::new("quickcap_overlay_toolbar"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(15, 23, 42, 242))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER))
                    .rounding(theme::card_rounding())
                    .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                    .show(ui, |ui| {
                        if self.mode == OverlayMode::Screenshot {
                            ui.horizontal_wrapped(|ui| {
                                for tool in AnnotationTool::all() {
                                    let selected = self.tool == *tool;
                                    let btn = egui::Button::new(tool.label())
                                        .fill(if selected {
                                            theme::ACCENT_DARK
                                        } else {
                                            theme::PANEL_BG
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
                                        self.tool = *tool;
                                    }
                                }
                                ui.separator();
                                if ui
                                    .add_enabled(
                                        self.undo_stack.can_undo(),
                                        egui::Button::new("Undo"),
                                    )
                                    .clicked()
                                {
                                    self.undo_stack.undo();
                                }
                                if ui
                                    .add_enabled(
                                        self.undo_stack.can_redo(),
                                        egui::Button::new("Redo"),
                                    )
                                    .clicked()
                                {
                                    self.undo_stack.redo();
                                }
                            });

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                // Color palette
                                for swatch in RgbaColor::palette() {
                                    let is_selected = self.color == *swatch;
                                    let (r, resp) =
                                        ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                                    ui.painter()
                                        .circle_filled(r.center(), 8.0, swatch.to_egui());
                                    if is_selected {
                                        ui.painter().circle_stroke(
                                            r.center(),
                                            9.5,
                                            Stroke::new(2.0_f32, Color32::WHITE),
                                        );
                                    }
                                    if resp.clicked() {
                                        self.color = *swatch;
                                    }
                                }

                                ui.separator();
                                for width in [2.0f32, 4.0, 8.0] {
                                    let label = format!("{}px", width as u32);
                                    let selected = (self.stroke_width - width).abs() < 0.1;
                                    if ui.selectable_label(selected, label).clicked() {
                                        self.stroke_width = width;
                                    }
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Cancel").clicked() {
                                            action = Some(OverlayAction::Cancel);
                                        }
                                        if ui.button("OCR").clicked() {
                                            if let Some(crop) = self.build_final_crop(sel) {
                                                action =
                                                    Some(OverlayAction::ConfirmOcr { image: crop });
                                            }
                                        }
                                        if ui.button("Pin").clicked() {
                                            action = self.confirm_selection(sel, true);
                                        }
                                        let save_btn = egui::Button::new(
                                            egui::RichText::new("Copy & Save")
                                                .color(theme::SURFACE_BG)
                                                .strong(),
                                        )
                                        .fill(theme::ACCENT)
                                        .rounding(theme::button_rounding());
                                        if ui.add(save_btn).clicked() {
                                            action = self.confirm_selection(sel, false);
                                        }
                                    },
                                );
                            });
                        } else {
                            ui.horizontal(|ui| {
                                let (confirm_label, fill) = match self.mode {
                                    OverlayMode::RecordRegion => ("Start Recording", theme::DANGER),
                                    OverlayMode::OcrRegion => ("Extract Text (OCR)", theme::ACCENT),
                                    OverlayMode::Screenshot => ("Copy & Save", theme::ACCENT),
                                };
                                let btn = egui::Button::new(
                                    egui::RichText::new(confirm_label)
                                        .color(theme::TEXT_PRIMARY)
                                        .strong(),
                                )
                                .fill(fill)
                                .rounding(theme::button_rounding());
                                if ui.add(btn).clicked() {
                                    action = self.confirm_selection(sel, false);
                                }
                                if ui.button("Cancel").clicked() {
                                    action = Some(OverlayAction::Cancel);
                                }
                            });
                        }
                    });
            });

        *out_toolbar_rect = Some(area_resp.response.rect);
        action
    }
}

fn rect_phys_to_logical(r: ScreenRect, ppp: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(r.x as f32 / ppp, r.y as f32 / ppp),
        Vec2::new(r.width as f32 / ppp, r.height as f32 / ppp),
    )
}

fn draw_outside_scrim(painter: &Painter, screen: Rect, sel: Rect) {
    let top = Rect::from_min_max(screen.min, Pos2::new(screen.max.x, sel.min.y));
    let bottom = Rect::from_min_max(Pos2::new(screen.min.x, sel.max.y), screen.max);
    let left = Rect::from_min_max(
        Pos2::new(screen.min.x, sel.min.y),
        Pos2::new(sel.min.x, sel.max.y),
    );
    let right = Rect::from_min_max(
        Pos2::new(sel.max.x, sel.min.y),
        Pos2::new(screen.max.x, sel.max.y),
    );

    for r in [top, bottom, left, right] {
        if r.width() > 0.0 && r.height() > 0.0 {
            painter.rect_filled(r, Rounding::ZERO, theme::SCRIM);
        }
    }
}

fn handle_positions(sr: Rect) -> [(ResizeHandle, Pos2); 8] {
    [
        (ResizeHandle::TopLeft, sr.left_top()),
        (ResizeHandle::Top, sr.center_top()),
        (ResizeHandle::TopRight, sr.right_top()),
        (ResizeHandle::Right, sr.right_center()),
        (ResizeHandle::BottomRight, sr.right_bottom()),
        (ResizeHandle::Bottom, sr.center_bottom()),
        (ResizeHandle::BottomLeft, sr.left_bottom()),
        (ResizeHandle::Left, sr.left_center()),
    ]
}

fn draw_resize_handles(painter: &Painter, sr: Rect, accent: Color32) {
    for (_, pos) in handle_positions(sr) {
        let r = Rect::from_center_size(pos, Vec2::splat(8.0));
        painter.rect_filled(r, Rounding::same(2.0), Color32::WHITE);
        painter.rect_stroke(r, Rounding::same(2.0), Stroke::new(1.5_f32, accent));
    }
}

fn hit_test_handles(sr: Rect, pos: Pos2) -> Option<ResizeHandle> {
    for (handle, hp) in handle_positions(sr) {
        if hp.distance(pos) <= 9.0 {
            return Some(handle);
        }
    }
    if sr.contains(pos) {
        Some(ResizeHandle::Move)
    } else {
        None
    }
}

fn apply_resize_handle(
    initial: ScreenRect,
    handle: ResizeHandle,
    dx: f32,
    dy: f32,
    max_w: u32,
    max_h: u32,
) -> ScreenRect {
    let idx = dx.round() as i32;
    let idy = dy.round() as i32;
    let mut left = initial.x;
    let mut top = initial.y;
    let mut right = initial.x + initial.width as i32;
    let mut bottom = initial.y + initial.height as i32;

    match handle {
        ResizeHandle::Move => {
            let max_x = max_w.saturating_sub(initial.width) as i32;
            let max_y = max_h.saturating_sub(initial.height) as i32;
            return ScreenRect {
                x: (initial.x + idx).clamp(0, max_x),
                y: (initial.y + idy).clamp(0, max_y),
                width: initial.width,
                height: initial.height,
            };
        }
        ResizeHandle::TopLeft => {
            left += idx;
            top += idy;
        }
        ResizeHandle::Top => top += idy,
        ResizeHandle::TopRight => {
            right += idx;
            top += idy;
        }
        ResizeHandle::Right => right += idx,
        ResizeHandle::BottomRight => {
            right += idx;
            bottom += idy;
        }
        ResizeHandle::Bottom => bottom += idy,
        ResizeHandle::BottomLeft => {
            left += idx;
            bottom += idy;
        }
        ResizeHandle::Left => left += idx,
    }

    ScreenRect::from_points(left, top, right, bottom).clamp_to_bounds(max_w, max_h)
}

fn draw_dimension_pill(
    painter: &Painter,
    sr: Rect,
    phys: ScreenRect,
    screen: Rect,
    accent: Color32,
) {
    let label = format!("{} × {} px", phys.width, phys.height);
    let galley = painter.layout_no_wrap(label, FontId::monospace(12.0), theme::TEXT_PRIMARY);
    let size = galley.size() + Vec2::new(14.0, 8.0);
    let y = if sr.top() - size.y - 8.0 >= screen.top() {
        sr.top() - size.y - 6.0
    } else {
        sr.top() + 6.0
    };
    let x = sr.left().clamp(
        screen.left() + 4.0,
        (screen.right() - size.x - 4.0).max(4.0),
    );
    let rect = Rect::from_min_size(Pos2::new(x, y), size);
    painter.rect_filled(
        rect,
        theme::button_rounding(),
        Color32::from_rgba_unmultiplied(15, 23, 42, 230),
    );
    painter.rect_stroke(rect, theme::button_rounding(), Stroke::new(1.0_f32, accent));
    painter.galley(rect.min + Vec2::new(7.0, 4.0), galley, theme::TEXT_PRIMARY);
}

#[allow(clippy::too_many_arguments)]
fn draw_magnifier_loupe(
    painter: &Painter,
    cursor: Pos2,
    screen: Rect,
    loupe_tex: egui::TextureId,
    px_x: i32,
    px_y: i32,
    color_info: (u8, u8, u8, String),
    copied_feedback: Option<&(String, Instant)>,
) {
    const LOUPE_SIZE: f32 = 120.0;
    const INFO_H: f32 = 54.0;
    const OFFSET: f32 = 22.0;

    let total_h = LOUPE_SIZE + INFO_H + 6.0;
    let lx = if cursor.x + OFFSET + LOUPE_SIZE + 8.0 <= screen.right() {
        cursor.x + OFFSET
    } else {
        cursor.x - OFFSET - LOUPE_SIZE
    };
    let ly = if cursor.y + OFFSET + total_h <= screen.bottom() {
        cursor.y + OFFSET
    } else {
        (cursor.y - OFFSET - total_h).max(screen.top() + 4.0)
    };

    let loupe_rect = Rect::from_min_size(Pos2::new(lx, ly), Vec2::splat(LOUPE_SIZE));
    painter.rect_filled(
        loupe_rect.expand(2.0),
        theme::card_rounding(),
        Color32::from_rgba_unmultiplied(15, 23, 42, 240),
    );
    painter.image(
        loupe_tex,
        loupe_rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
    painter.rect_stroke(
        loupe_rect,
        theme::card_rounding(),
        Stroke::new(1.5_f32, theme::ACCENT),
    );

    // Center pixel crosshair (8px square for center pixel of 15x15 patch)
    let cell = LOUPE_SIZE / 15.0;
    let center_box = Rect::from_center_size(loupe_rect.center(), Vec2::splat(cell));
    painter.rect_stroke(
        center_box,
        Rounding::ZERO,
        Stroke::new(1.5_f32, Color32::WHITE),
    );
    painter.rect_stroke(
        center_box.expand(1.0),
        Rounding::ZERO,
        Stroke::new(1.0_f32, Color32::BLACK),
    );

    // Metadata card under loupe
    let info_rect = Rect::from_min_size(
        Pos2::new(lx, loupe_rect.bottom() + 4.0),
        Vec2::new(LOUPE_SIZE, INFO_H),
    );
    painter.rect_filled(
        info_rect,
        theme::card_rounding(),
        Color32::from_rgba_unmultiplied(15, 23, 42, 240),
    );
    painter.rect_stroke(
        info_rect,
        theme::card_rounding(),
        Stroke::new(1.0_f32, theme::BORDER),
    );

    painter.text(
        info_rect.min + Vec2::new(8.0, 6.0),
        Align2::LEFT_TOP,
        format!("X:{px_x}  Y:{px_y}"),
        FontId::monospace(11.0),
        theme::TEXT_PRIMARY,
    );

    let swatch_rect = Rect::from_min_size(info_rect.min + Vec2::new(8.0, 23.0), Vec2::splat(11.0));
    painter.rect_filled(
        swatch_rect,
        Rounding::same(2.0),
        Color32::from_rgb(color_info.0, color_info.1, color_info.2),
    );
    painter.rect_stroke(
        swatch_rect,
        Rounding::same(2.0),
        Stroke::new(1.0_f32, Color32::WHITE),
    );
    painter.text(
        info_rect.min + Vec2::new(24.0, 22.0),
        Align2::LEFT_TOP,
        color_info.3.clone(),
        FontId::monospace(11.0),
        theme::TEXT_PRIMARY,
    );

    let hint = if let Some((hex, _)) = copied_feedback {
        (format!("Copied {hex}"), theme::SUCCESS)
    } else {
        ("[C] Copy Hex".to_string(), theme::TEXT_SECONDARY)
    };
    painter.text(
        info_rect.min + Vec2::new(8.0, 38.0),
        Align2::LEFT_TOP,
        hint.0,
        FontId::proportional(10.5),
        hint.1,
    );
}

fn draw_annotation_preview(painter: &Painter, item: &Annotation, ppp: f32) {
    let to_pos = |p: PointF| Pos2::new(p.x / ppp, p.y / ppp);
    match item {
        Annotation::Arrow {
            start,
            end,
            color,
            stroke_width,
        } => {
            let a = to_pos(*start);
            let b = to_pos(*end);
            let w = (*stroke_width / ppp).max(1.0);
            let c = color.to_egui();
            let dir = b - a;
            let len = dir.length();
            if len >= 2.0 {
                let u = dir / len;
                let head_len = (w * 4.5).clamp(10.0, 28.0).min(len * 0.75);
                let head_w = head_len * 0.55;
                let base = b - u * head_len;
                let perp = Vec2::new(-u.y, u.x);
                painter.line_segment([a, b - u * (head_len * 0.65)], Stroke::new(w, c));
                painter.add(egui::Shape::convex_polygon(
                    vec![b, base + perp * head_w, base - perp * head_w],
                    c,
                    Stroke::NONE,
                ));
            }
        }
        Annotation::Rect {
            start,
            end,
            color,
            stroke_width,
        } => {
            let rect = Rect::from_two_pos(to_pos(*start), to_pos(*end));
            painter.rect_stroke(
                rect,
                Rounding::ZERO,
                Stroke::new((*stroke_width / ppp).max(1.0), color.to_egui()),
            );
        }
        Annotation::Ellipse {
            start,
            end,
            color,
            stroke_width,
        } => {
            let rect = Rect::from_two_pos(to_pos(*start), to_pos(*end));
            let c = rect.center();
            let rx = (rect.width() * 0.5).max(1.0);
            let ry = (rect.height() * 0.5).max(1.0);
            let pts: Vec<Pos2> = (0..=48)
                .map(|i| {
                    let t = (i as f32 / 48.0) * std::f32::consts::TAU;
                    Pos2::new(c.x + rx * t.cos(), c.y + ry * t.sin())
                })
                .collect();
            painter.add(egui::Shape::line(
                pts,
                Stroke::new((*stroke_width / ppp).max(1.0), color.to_egui()),
            ));
        }
        Annotation::Pen {
            points,
            color,
            stroke_width,
        } => {
            if points.len() >= 2 {
                let pts = points.iter().map(|p| to_pos(*p)).collect();
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new((*stroke_width / ppp).max(1.0), color.to_egui()),
                ));
            }
        }
        Annotation::Highlight {
            points,
            color,
            stroke_width,
        } => {
            if points.len() >= 2 {
                let pts = points.iter().map(|p| to_pos(*p)).collect();
                let translucent = Color32::from_rgba_unmultiplied(color.r, color.g, color.b, 96);
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new((*stroke_width * 4.0 / ppp).max(10.0), translucent),
                ));
            }
        }
        Annotation::Step {
            center,
            number,
            color,
            radius,
        } => {
            let c = to_pos(*center);
            let r = (*radius / ppp).max(10.0);
            painter.circle_filled(c, r + 1.5, Color32::WHITE);
            painter.circle_filled(c, r, color.to_egui());
            let lum = 0.299 * color.r as f32 + 0.587 * color.g as f32 + 0.114 * color.b as f32;
            let text_c = if lum > 180.0 {
                theme::SURFACE_BG
            } else {
                Color32::WHITE
            };
            painter.text(
                c,
                Align2::CENTER_CENTER,
                number.to_string(),
                FontId::proportional(r * 1.1),
                text_c,
            );
        }
        Annotation::Blur {
            start,
            end,
            block_size,
        } => {
            let rect = Rect::from_two_pos(to_pos(*start), to_pos(*end));
            let cell = (*block_size as f32 / ppp).max(6.0);
            let mut y = rect.top();
            let mut row = 0;
            while y < rect.bottom() {
                let mut x = rect.left();
                let mut col = 0;
                while x < rect.right() {
                    let tile = Rect::from_min_max(
                        Pos2::new(x, y),
                        Pos2::new((x + cell).min(rect.right()), (y + cell).min(rect.bottom())),
                    );
                    let shade = if (row + col) % 2 == 0 {
                        Color32::from_rgba_unmultiplied(100, 116, 139, 175)
                    } else {
                        Color32::from_rgba_unmultiplied(51, 65, 85, 195)
                    };
                    painter.rect_filled(tile, Rounding::ZERO, shade);
                    x += cell;
                    col += 1;
                }
                y += cell;
                row += 1;
            }
            painter.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, theme::ACCENT));
        }
    }
}

trait SubExt {
    fn sub(self, rhs: f32) -> f32;
}
impl SubExt for f32 {
    fn sub(self, rhs: f32) -> f32 {
        self - rhs
    }
}
