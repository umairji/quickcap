use image::RgbaImage;

use crate::annotation::model::{Annotation, PointF, RgbaColor};

/// Bakes all annotations onto a cropped screenshot image at native physical pixel resolution.
/// `crop_offset_x` / `crop_offset_y` are subtracted from annotation coordinates.
pub fn bake_annotations(
    image: &mut RgbaImage,
    annotations: &[Annotation],
    crop_offset_x: f32,
    crop_offset_y: f32,
) {
    let shift = |p: PointF| PointF::new(p.x - crop_offset_x, p.y - crop_offset_y);
    for item in annotations {
        match item {
            Annotation::Arrow {
                start,
                end,
                color,
                stroke_width,
            } => draw_arrow(image, shift(*start), shift(*end), *color, *stroke_width),
            Annotation::Rect {
                start,
                end,
                color,
                stroke_width,
            } => draw_rect(image, shift(*start), shift(*end), *color, *stroke_width),
            Annotation::Ellipse {
                start,
                end,
                color,
                stroke_width,
            } => draw_ellipse(image, shift(*start), shift(*end), *color, *stroke_width),
            Annotation::Pen {
                points,
                color,
                stroke_width,
            } => draw_polyline(
                image,
                &points.iter().map(|p| shift(*p)).collect::<Vec<_>>(),
                *color,
                *stroke_width,
            ),
            Annotation::Highlight {
                points,
                color,
                stroke_width,
            } => {
                let translucent = RgbaColor::rgba(color.r, color.g, color.b, 96);
                draw_polyline(
                    image,
                    &points.iter().map(|p| shift(*p)).collect::<Vec<_>>(),
                    translucent,
                    (*stroke_width * 4.0).max(14.0),
                );
            }
            Annotation::Step {
                center,
                number,
                color,
                radius,
            } => draw_step_badge(image, shift(*center), *number, *color, *radius),
            Annotation::Blur {
                start,
                end,
                block_size,
            } => pixelate_region(image, shift(*start), shift(*end), (*block_size).max(4)),
        }
    }
}

fn blend_pixel(image: &mut RgbaImage, x: i32, y: i32, color: RgbaColor) {
    if x < 0 || y < 0 || x >= image.width() as i32 || y >= image.height() as i32 {
        return;
    }
    let px = image.get_pixel_mut(x as u32, y as u32);
    if color.a == 255 {
        px[0] = color.r;
        px[1] = color.g;
        px[2] = color.b;
        px[3] = 255;
        return;
    }
    let a = color.a as f32 / 255.0;
    let inv = 1.0 - a;
    px[0] = (color.r as f32 * a + px[0] as f32 * inv).round() as u8;
    px[1] = (color.g as f32 * a + px[1] as f32 * inv).round() as u8;
    px[2] = (color.b as f32 * a + px[2] as f32 * inv).round() as u8;
    px[3] = 255;
}

fn draw_filled_circle(image: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: RgbaColor) {
    let r = radius.max(0.5);
    let min_x = (cx - r - 1.0).floor() as i32;
    let max_x = (cx + r + 1.0).ceil() as i32;
    let min_y = (cy - r - 1.0).floor() as i32;
    let max_y = (cy + r + 1.0).ceil() as i32;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= r + 0.5 {
                let coverage = (r + 0.5 - dist).clamp(0.0, 1.0);
                let aa_alpha = (color.a as f32 * coverage).round() as u8;
                if aa_alpha > 0 {
                    blend_pixel(
                        image,
                        x,
                        y,
                        RgbaColor::rgba(color.r, color.g, color.b, aa_alpha),
                    );
                }
            }
        }
    }
}

fn draw_thick_segment(image: &mut RgbaImage, a: PointF, b: PointF, width: f32, color: RgbaColor) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let dist = (dx * dx + dy * dy).sqrt();
    let half = (width * 0.5).max(0.5);
    if dist < 0.001 {
        draw_filled_circle(image, a.x, a.y, half, color);
        return;
    }

    let min_x = (a.x.min(b.x) - half - 1.0).floor() as i32;
    let max_x = (a.x.max(b.x) + half + 1.0).ceil() as i32;
    let min_y = (a.y.min(b.y) - half - 1.0).floor() as i32;
    let max_y = (a.y.max(b.y) + half + 1.0).ceil() as i32;
    let len_sq = dx * dx + dy * dy;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 - a.x;
            let py = y as f32 - a.y;
            let t = ((px * dx + py * dy) / len_sq).clamp(0.0, 1.0);
            let proj_x = a.x + t * dx;
            let proj_y = a.y + t * dy;
            let d = ((x as f32 - proj_x).powi(2) + (y as f32 - proj_y).powi(2)).sqrt();
            if d <= half + 0.5 {
                let coverage = (half + 0.5 - d).clamp(0.0, 1.0);
                let aa_alpha = (color.a as f32 * coverage).round() as u8;
                if aa_alpha > 0 {
                    blend_pixel(
                        image,
                        x,
                        y,
                        RgbaColor::rgba(color.r, color.g, color.b, aa_alpha),
                    );
                }
            }
        }
    }
}

fn draw_polyline(image: &mut RgbaImage, points: &[PointF], color: RgbaColor, width: f32) {
    if points.is_empty() {
        return;
    }
    if points.len() == 1 {
        draw_filled_circle(
            image,
            points[0].x,
            points[0].y,
            (width * 0.5).max(1.0),
            color,
        );
        return;
    }
    // Render translucent strokes onto a single coverage layer so overlapping joints don't double-darken.
    if color.a < 250 {
        let w = image.width() as usize;
        let h = image.height() as usize;
        let mut min_x = w as i32;
        let mut min_y = h as i32;
        let mut max_x = 0i32;
        let mut max_y = 0i32;
        let half = (width * 0.5).max(1.0);
        for p in points {
            min_x = min_x.min((p.x - half - 2.0).floor() as i32);
            min_y = min_y.min((p.y - half - 2.0).floor() as i32);
            max_x = max_x.max((p.x + half + 2.0).ceil() as i32);
            max_y = max_y.max((p.y + half + 2.0).ceil() as i32);
        }
        min_x = min_x.max(0);
        min_y = min_y.max(0);
        max_x = max_x.min(w as i32 - 1);
        max_y = max_y.min(h as i32 - 1);
        if min_x <= max_x && min_y <= max_y {
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    let mut min_d = f32::MAX;
                    for pair in points.windows(2) {
                        let a = pair[0];
                        let b = pair[1];
                        let dx = b.x - a.x;
                        let dy = b.y - a.y;
                        let len_sq = dx * dx + dy * dy;
                        let t = if len_sq > 0.0001 {
                            (((x as f32 - a.x) * dx + (y as f32 - a.y) * dy) / len_sq)
                                .clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let px = a.x + t * dx;
                        let py = a.y + t * dy;
                        let d = ((x as f32 - px).powi(2) + (y as f32 - py).powi(2)).sqrt();
                        if d < min_d {
                            min_d = d;
                        }
                    }
                    if min_d <= half + 0.5 {
                        let coverage = (half + 0.5 - min_d).clamp(0.0, 1.0);
                        let alpha = (color.a as f32 * coverage).round() as u8;
                        blend_pixel(
                            image,
                            x,
                            y,
                            RgbaColor::rgba(color.r, color.g, color.b, alpha),
                        );
                    }
                }
            }
        }
        return;
    }

    for pair in points.windows(2) {
        draw_thick_segment(image, pair[0], pair[1], width, color);
    }
}

fn draw_rect(image: &mut RgbaImage, start: PointF, end: PointF, color: RgbaColor, width: f32) {
    let min_x = start.x.min(end.x);
    let max_x = start.x.max(end.x);
    let min_y = start.y.min(end.y);
    let max_y = start.y.max(end.y);

    let tl = PointF::new(min_x, min_y);
    let tr = PointF::new(max_x, min_y);
    let br = PointF::new(max_x, max_y);
    let bl = PointF::new(min_x, max_y);

    draw_thick_segment(image, tl, tr, width, color);
    draw_thick_segment(image, tr, br, width, color);
    draw_thick_segment(image, br, bl, width, color);
    draw_thick_segment(image, bl, tl, width, color);
}

fn draw_ellipse(image: &mut RgbaImage, start: PointF, end: PointF, color: RgbaColor, width: f32) {
    let cx = (start.x + end.x) * 0.5;
    let cy = (start.y + end.y) * 0.5;
    let rx = ((end.x - start.x).abs() * 0.5).max(1.0);
    let ry = ((end.y - start.y).abs() * 0.5).max(1.0);
    let steps = ((rx + ry) * 1.5).clamp(48.0, 360.0) as usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let theta = (i as f32 / steps as f32) * std::f32::consts::TAU;
        pts.push(PointF::new(cx + rx * theta.cos(), cy + ry * theta.sin()));
    }
    for pair in pts.windows(2) {
        draw_thick_segment(image, pair[0], pair[1], width, color);
    }
}

fn point_in_triangle(p: PointF, a: PointF, b: PointF, c: PointF) -> bool {
    let sign = |p1: PointF, p2: PointF, p3: PointF| {
        (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y)
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

fn draw_arrow(image: &mut RgbaImage, start: PointF, end: PointF, color: RgbaColor, width: f32) {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head_len = (width * 4.5).clamp(14.0, 36.0).min(len * 0.75);
    let head_half_w = head_len * 0.55;

    let base = PointF::new(end.x - ux * head_len, end.y - uy * head_len);
    let shaft_end = PointF::new(
        end.x - ux * (head_len * 0.65),
        end.y - uy * (head_len * 0.65),
    );
    draw_thick_segment(image, start, shaft_end, width, color);

    let left = PointF::new(base.x - uy * head_half_w, base.y + ux * head_half_w);
    let right = PointF::new(base.x + uy * head_half_w, base.y - ux * head_half_w);

    let min_x = end.x.min(left.x).min(right.x).floor() as i32;
    let max_x = end.x.max(left.x).max(right.x).ceil() as i32;
    let min_y = end.y.min(left.y).min(right.y).floor() as i32;
    let max_y = end.y.max(left.y).max(right.y).ceil() as i32;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            if point_in_triangle(PointF::new(x as f32, y as f32), end, left, right) {
                blend_pixel(image, x, y, color);
            }
        }
    }
}

/// Applies true block-averaging mosaic pixelation to redact sensitive screen content.
pub fn pixelate_region(image: &mut RgbaImage, start: PointF, end: PointF, block_size: u32) {
    let w = image.width() as i32;
    let h = image.height() as i32;
    if w == 0 || h == 0 {
        return;
    }
    let min_x = start.x.min(end.x).floor().clamp(0.0, w as f32) as u32;
    let max_x = start.x.max(end.x).ceil().clamp(0.0, w as f32) as u32;
    let min_y = start.y.min(end.y).floor().clamp(0.0, h as f32) as u32;
    let max_y = start.y.max(end.y).ceil().clamp(0.0, h as f32) as u32;

    if min_x >= max_x || min_y >= max_y {
        return;
    }

    let step = block_size.max(4);
    let mut by = min_y;
    while by < max_y {
        let end_y = (by + step).min(max_y);
        let mut bx = min_x;
        while bx < max_x {
            let end_x = (bx + step).min(max_x);
            let mut sr = 0u64;
            let mut sg = 0u64;
            let mut sb = 0u64;
            let mut count = 0u64;

            for y in by..end_y {
                for x in bx..end_x {
                    let px = image.get_pixel(x, y);
                    sr += px[0] as u64;
                    sg += px[1] as u64;
                    sb += px[2] as u64;
                    count += 1;
                }
            }

            if let (Some(ar), Some(ag), Some(ab)) = (
                sr.checked_div(count),
                sg.checked_div(count),
                sb.checked_div(count),
            ) {
                let ar = ar as u8;
                let ag = ag as u8;
                let ab = ab as u8;
                for y in by..end_y {
                    for x in bx..end_x {
                        let px = image.get_pixel_mut(x, y);
                        px[0] = ar;
                        px[1] = ag;
                        px[2] = ab;
                        px[3] = 255;
                    }
                }
            }
            bx = end_x;
        }
        by = end_y;
    }
}

fn draw_step_badge(
    image: &mut RgbaImage,
    center: PointF,
    number: u32,
    color: RgbaColor,
    radius: f32,
) {
    let r = radius.max(10.0);
    // Crisp white outer ring for contrast on any background
    draw_filled_circle(
        image,
        center.x,
        center.y,
        r + 2.0,
        RgbaColor::rgb(248, 250, 252),
    );
    draw_filled_circle(image, center.x, center.y, r, color);

    let luminance = 0.299 * color.r as f32 + 0.587 * color.g as f32 + 0.114 * color.b as f32;
    let text_color = if luminance > 180.0 {
        RgbaColor::rgb(15, 23, 42)
    } else {
        RgbaColor::rgb(248, 250, 252)
    };

    let digits = number.to_string();
    let scale = ((r * 0.12).round() as i32).max(2);
    let glyph_w = 5 * scale;
    let glyph_h = 7 * scale;
    let spacing = scale;
    let total_w = (digits.len() as i32) * glyph_w + ((digits.len() as i32 - 1).max(0)) * spacing;
    let start_x = (center.x - total_w as f32 * 0.5).round() as i32;
    let start_y = (center.y - glyph_h as f32 * 0.5).round() as i32;

    for (idx, ch) in digits.chars().enumerate() {
        let bitmap = digit_glyph_5x7(ch);
        let gx = start_x + (idx as i32) * (glyph_w + spacing);
        for (row_idx, row_bits) in bitmap.iter().enumerate() {
            for col_idx in 0..5 {
                if (row_bits >> (4 - col_idx)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            blend_pixel(
                                image,
                                gx + col_idx * scale + sx,
                                start_y + row_idx as i32 * scale + sy,
                                text_color,
                            );
                        }
                    }
                }
            }
        }
    }
}

fn digit_glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn bake_rect_arrow_and_step_modifies_expected_regions() {
        let mut img = RgbaImage::from_pixel(200, 200, Rgba([15, 23, 42, 255]));
        let annotations = vec![
            Annotation::Rect {
                start: PointF::new(20.0, 20.0),
                end: PointF::new(80.0, 80.0),
                color: RgbaColor::rgb(239, 68, 68),
                stroke_width: 4.0,
            },
            Annotation::Arrow {
                start: PointF::new(100.0, 100.0),
                end: PointF::new(160.0, 140.0),
                color: RgbaColor::rgb(56, 189, 248),
                stroke_width: 4.0,
            },
            Annotation::Step {
                center: PointF::new(150.0, 50.0),
                number: 1,
                color: RgbaColor::rgb(16, 185, 129),
                radius: 16.0,
            },
        ];

        bake_annotations(&mut img, &annotations, 0.0, 0.0);

        // Rect border pixel should be red
        assert_eq!(img.get_pixel(50, 20)[0], 239);
        // Untouched corner stays dark slate
        assert_eq!(img.get_pixel(0, 0), &Rgba([15, 23, 42, 255]));
        // Arrow tip should be cyan
        assert_eq!(img.get_pixel(156, 138)[2], 248);
        // Step badge ring or glyph should differ from background
        assert_ne!(img.get_pixel(150, 50), &Rgba([15, 23, 42, 255]));
    }

    #[test]
    fn pixelate_region_averages_blocks_without_oob() {
        let mut img = RgbaImage::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                let val = if (x + y) % 2 == 0 { 0 } else { 200 };
                img.put_pixel(x, y, Rgba([val, val, val, 255]));
            }
        }

        // Intentionally extend beyond image boundaries to verify clamping
        pixelate_region(
            &mut img,
            PointF::new(-10.0, -5.0),
            PointF::new(50.0, 50.0),
            8,
        );

        let averaged = img.get_pixel(0, 0)[0];
        assert!(
            (95..=105).contains(&averaged),
            "expected checkerboard average near 100, got {averaged}"
        );
        assert_eq!(img.get_pixel(0, 0), img.get_pixel(7, 7));
    }
}
