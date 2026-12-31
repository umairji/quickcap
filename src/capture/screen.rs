use anyhow::{anyhow, Context, Result};
use image::{imageops, RgbaImage};
use xcap::Monitor;

use crate::events::ScreenRect;
use crate::win32;

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub image: RgbaImage,
    /// Virtual desktop coordinates where `image`'s top-left pixel originated.
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
}

impl CapturedFrame {
    pub fn crop_rect(&self, rect: ScreenRect) -> Option<RgbaImage> {
        let clamped = rect.clamp_to_bounds(self.width, self.height);
        if clamped.width == 0 || clamped.height == 0 {
            return None;
        }
        Some(
            imageops::crop_imm(
                &self.image,
                clamped.x as u32,
                clamped.y as u32,
                clamped.width,
                clamped.height,
            )
            .to_image(),
        )
    }

    pub fn pixel_hex(&self, x: i32, y: i32) -> Option<(u8, u8, u8, String)> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let px = self.image.get_pixel(x as u32, y as u32);
        let hex = format!("#{:02X}{:02X}{:02X}", px[0], px[1], px[2]);
        Some((px[0], px[1], px[2], hex))
    }
}

fn to_rgba_image(width: u32, height: u32, raw: Vec<u8>) -> Result<RgbaImage> {
    RgbaImage::from_raw(width, height, raw)
        .ok_or_else(|| anyhow!("Monitor buffer size mismatch for {width}x{height}"))
}

fn find_monitor_at_point(monitors: &[Monitor], x: i32, y: i32) -> Option<&Monitor> {
    monitors.iter().find(|m| {
        let mx = m.x();
        let my = m.y();
        let mw = m.width() as i32;
        let mh = m.height() as i32;
        x >= mx && x < mx + mw && y >= my && y < my + mh
    })
}

fn find_primary_or_first(monitors: &[Monitor]) -> Option<&Monitor> {
    monitors
        .iter()
        .find(|m| m.is_primary())
        .or_else(|| monitors.first())
}

/// Captures the monitor currently containing the cursor (falling back to the primary monitor).
pub fn capture_active_monitor() -> Result<CapturedFrame> {
    let Some((cx, cy)) = win32::get_cursor_pos() else {
        return capture_primary_monitor();
    };
    let monitors = Monitor::all().context("Failed to enumerate display monitors")?;
    if monitors.is_empty() {
        return Err(anyhow!("No display monitors detected"));
    }

    let target = find_monitor_at_point(&monitors, cx, cy)
        .or_else(|| find_primary_or_first(&monitors))
        .ok_or_else(|| anyhow!("Could not select monitor to capture"))?;

    let raw = target
        .capture_image()
        .context("Failed to capture monitor image")?;
    let width = raw.width();
    let height = raw.height();
    let image = to_rgba_image(width, height, raw.into_raw())?;

    Ok(CapturedFrame {
        image,
        origin_x: target.x(),
        origin_y: target.y(),
        width,
        height,
    })
}

/// Captures the primary monitor.
pub fn capture_primary_monitor() -> Result<CapturedFrame> {
    let monitors = Monitor::all().context("Failed to enumerate display monitors")?;
    let target =
        find_primary_or_first(&monitors).ok_or_else(|| anyhow!("No display monitors detected"))?;

    let raw = target
        .capture_image()
        .context("Failed to capture primary monitor")?;
    let width = raw.width();
    let height = raw.height();
    let image = to_rgba_image(width, height, raw.into_raw())?;

    Ok(CapturedFrame {
        image,
        origin_x: target.x(),
        origin_y: target.y(),
        width,
        height,
    })
}

/// Captures and stitches all connected monitors into a single virtual desktop frame.
pub fn capture_virtual_desktop() -> Result<CapturedFrame> {
    let monitors = Monitor::all().context("Failed to enumerate display monitors")?;
    if monitors.is_empty() {
        return Err(anyhow!("No display monitors detected"));
    }
    if monitors.len() == 1 {
        let m = &monitors[0];
        let raw = m.capture_image().context("Failed to capture monitor")?;
        let width = raw.width();
        let height = raw.height();
        let image = to_rgba_image(width, height, raw.into_raw())?;
        return Ok(CapturedFrame {
            image,
            origin_x: m.x(),
            origin_y: m.y(),
            width,
            height,
        });
    }

    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    let mut captured_parts = Vec::with_capacity(monitors.len());
    for mon in &monitors {
        let mx = mon.x();
        let my = mon.y();
        let raw = mon
            .capture_image()
            .with_context(|| format!("Failed to capture monitor at ({mx}, {my})"))?;
        let w = raw.width();
        let h = raw.height();
        let img = to_rgba_image(w, h, raw.into_raw())?;
        min_x = min_x.min(mx);
        min_y = min_y.min(my);
        max_x = max_x.max(mx.saturating_add(w as i32));
        max_y = max_y.max(my.saturating_add(h as i32));
        captured_parts.push((mx, my, img));
    }

    let total_w = (max_x - min_x).max(1) as u32;
    let total_h = (max_y - min_y).max(1) as u32;
    let mut canvas = RgbaImage::new(total_w, total_h);

    for (mx, my, img) in captured_parts {
        let dst_x = (mx - min_x).max(0) as i64;
        let dst_y = (my - min_y).max(0) as i64;
        imageops::overlay(&mut canvas, &img, dst_x, dst_y);
    }

    Ok(CapturedFrame {
        image: canvas,
        origin_x: min_x,
        origin_y: min_y,
        width: total_w,
        height: total_h,
    })
}

/// Captures the foreground window using DWM extended frame bounds to exclude invisible shadows.
pub fn capture_active_window() -> Result<CapturedFrame> {
    let win_rect = win32::get_foreground_window_rect()
        .ok_or_else(|| anyhow!("No active foreground window found"))?;
    let desktop = capture_virtual_desktop()?;
    let rel_rect = ScreenRect {
        x: win_rect.x - desktop.origin_x,
        y: win_rect.y - desktop.origin_y,
        width: win_rect.width,
        height: win_rect.height,
    };
    let clamped = rel_rect.clamp_to_bounds(desktop.width, desktop.height);
    if clamped.width == 0 || clamped.height == 0 {
        return Err(anyhow!(
            "Foreground window is outside visible monitor bounds"
        ));
    }
    let cropped = desktop
        .crop_rect(clamped)
        .ok_or_else(|| anyhow!("Failed to crop active window bounds"))?;

    Ok(CapturedFrame {
        width: cropped.width(),
        height: cropped.height(),
        origin_x: desktop.origin_x + clamped.x,
        origin_y: desktop.origin_y + clamped.y,
        image: cropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn captured_frame_crop_and_hex_lookup() {
        let mut img = RgbaImage::from_pixel(100, 80, Rgba([30, 41, 59, 255]));
        img.put_pixel(10, 20, Rgba([56, 189, 248, 255]));
        let frame = CapturedFrame {
            image: img,
            origin_x: 0,
            origin_y: 0,
            width: 100,
            height: 80,
        };

        let (_, _, _, hex) = frame.pixel_hex(10, 20).expect("pixel hex");
        assert_eq!(hex, "#38BDF8");
        assert!(frame.pixel_hex(-1, 0).is_none());

        let cropped = frame
            .crop_rect(ScreenRect {
                x: 80,
                y: 60,
                width: 50,
                height: 50,
            })
            .expect("clamped crop");
        assert_eq!(cropped.width(), 20);
        assert_eq!(cropped.height(), 20);
    }
}
