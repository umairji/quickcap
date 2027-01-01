use anyhow::{Context, Result};
use muda::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::config::HotkeyConfig;
use crate::events::TrayVisualState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    CaptureFullscreen,
    CaptureRegion,
    CaptureActiveWindow,
    CaptureDelayedRegion,
    OcrRegion,
    ToggleRecording,
    RecordRegion,
    SaveReplay,
    OpenSettings,
    OpenCapturesFolder,
    Quit,
}

pub struct TrayMenuIds {
    fullscreen: MenuId,
    region: MenuId,
    active_window: MenuId,
    delayed_region: MenuId,
    ocr_region: MenuId,
    record_toggle: MenuId,
    record_region: MenuId,
    save_replay: MenuId,
    settings: MenuId,
    open_folder: MenuId,
    quit: MenuId,
}

pub struct SystemTray {
    tray: TrayIcon,
    ids: TrayMenuIds,
    current_state: TrayVisualState,
    record_toggle_item: MenuItem,
}

impl SystemTray {
    pub fn new(hotkeys: &HotkeyConfig) -> Result<Self> {
        let menu = Menu::new();

        let item_full = MenuItem::new(
            format!("Capture Fullscreen ({})", hotkeys.fullscreen),
            true,
            None,
        );
        let item_region = MenuItem::new(format!("Capture Region ({})", hotkeys.region), true, None);
        let item_window = MenuItem::new(
            format!("Capture Active Window ({})", hotkeys.active_window),
            true,
            None,
        );
        let item_delayed = MenuItem::new(
            format!("Delayed Region Capture ({})", hotkeys.delayed_region),
            true,
            None,
        );
        let item_ocr = MenuItem::new(
            format!("Extract Text (OCR) ({})", hotkeys.ocr_region),
            true,
            None,
        );

        let item_rec_toggle = MenuItem::new(
            format!("Start / Stop Recording ({})", hotkeys.record_toggle),
            true,
            None,
        );
        let item_rec_region = MenuItem::new(
            format!("Record Region ({})", hotkeys.record_region),
            true,
            None,
        );
        let item_save_replay = MenuItem::new(
            format!("Save Instant Replay ({})", hotkeys.save_replay),
            true,
            None,
        );

        let item_settings = MenuItem::new("Capture History & Settings...", true, None);
        let item_folder = MenuItem::new("Open Captures Folder", true, None);
        let item_quit = MenuItem::new("Quit QuickCap", true, None);

        let ids = TrayMenuIds {
            fullscreen: item_full.id().clone(),
            region: item_region.id().clone(),
            active_window: item_window.id().clone(),
            delayed_region: item_delayed.id().clone(),
            ocr_region: item_ocr.id().clone(),
            record_toggle: item_rec_toggle.id().clone(),
            record_region: item_rec_region.id().clone(),
            save_replay: item_save_replay.id().clone(),
            settings: item_settings.id().clone(),
            open_folder: item_folder.id().clone(),
            quit: item_quit.id().clone(),
        };

        menu.append(&item_full)?;
        menu.append(&item_region)?;
        menu.append(&item_window)?;
        menu.append(&item_delayed)?;
        menu.append(&item_ocr)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&item_rec_toggle)?;
        menu.append(&item_rec_region)?;
        menu.append(&item_save_replay)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&item_settings)?;
        menu.append(&item_folder)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&item_quit)?;

        let icon = build_tray_icon(TrayVisualState::Idle)?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("QuickCap — Ready")
            .with_icon(icon)
            .build()
            .context("Failed to create system tray icon")?;

        Ok(Self {
            tray,
            ids,
            current_state: TrayVisualState::Idle,
            record_toggle_item: item_rec_toggle,
        })
    }

    pub fn open_folder_menu_id(&self) -> MenuId {
        self.ids.open_folder.clone()
    }

    pub fn resolve_menu_id(&self, id: &MenuId) -> Option<TrayCommand> {
        if *id == self.ids.fullscreen {
            Some(TrayCommand::CaptureFullscreen)
        } else if *id == self.ids.region {
            Some(TrayCommand::CaptureRegion)
        } else if *id == self.ids.active_window {
            Some(TrayCommand::CaptureActiveWindow)
        } else if *id == self.ids.delayed_region {
            Some(TrayCommand::CaptureDelayedRegion)
        } else if *id == self.ids.ocr_region {
            Some(TrayCommand::OcrRegion)
        } else if *id == self.ids.record_toggle {
            Some(TrayCommand::ToggleRecording)
        } else if *id == self.ids.record_region {
            Some(TrayCommand::RecordRegion)
        } else if *id == self.ids.save_replay {
            Some(TrayCommand::SaveReplay)
        } else if *id == self.ids.settings {
            Some(TrayCommand::OpenSettings)
        } else if *id == self.ids.open_folder {
            Some(TrayCommand::OpenCapturesFolder)
        } else if *id == self.ids.quit {
            Some(TrayCommand::Quit)
        } else {
            None
        }
    }

    pub fn set_state(&mut self, state: TrayVisualState, hotkeys: &HotkeyConfig) {
        if self.current_state == state {
            return;
        }
        self.current_state = state;
        if let Ok(icon) = build_tray_icon(state) {
            let _ = self.tray.set_icon(Some(icon));
        }
        let (tooltip, rec_label) = match state {
            TrayVisualState::Idle => (
                "QuickCap — Ready",
                format!("Start Recording ({})", hotkeys.record_toggle),
            ),
            TrayVisualState::Recording => (
                "QuickCap — Recording...",
                format!("Stop Recording ({})", hotkeys.record_toggle),
            ),
            TrayVisualState::ReplayActive => (
                "QuickCap — Instant Replay Active",
                format!("Start Recording ({})", hotkeys.record_toggle),
            ),
        };
        let _ = self.tray.set_tooltip(Some(tooltip));
        self.record_toggle_item.set_text(rec_label);
    }
}

/// Programmatically synthesizes crisp 32x32 RGBA tray icons with zero external asset dependency.
pub fn generate_tray_rgba(state: TrayVisualState) -> Vec<u8> {
    const SIZE: usize = 32;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];

    let set_px = |buf: &mut [u8], x: i32, y: i32, r: u8, g: u8, b: u8, a: u8| {
        if x < 0 || y < 0 || x >= SIZE as i32 || y >= SIZE as i32 {
            return;
        }
        let idx = ((y as usize) * SIZE + (x as usize)) * 4;
        if a == 255 {
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = b;
            buf[idx + 3] = a;
        } else if a > 0 {
            let alpha = a as f32 / 255.0;
            let inv = 1.0 - alpha;
            buf[idx] = (r as f32 * alpha + buf[idx] as f32 * inv) as u8;
            buf[idx + 1] = (g as f32 * alpha + buf[idx + 1] as f32 * inv) as u8;
            buf[idx + 2] = (b as f32 * alpha + buf[idx + 2] as f32 * inv) as u8;
            buf[idx + 3] = (buf[idx + 3] as f32 + a as f32 * inv).min(255.0) as u8;
        }
    };

    // Dark slate rounded square backdrop (#0F172A with #38BDF8 / state border)
    let border = match state {
        TrayVisualState::Idle => (56, 189, 248),     // #38BDF8 Sky
        TrayVisualState::Recording => (239, 68, 68), // #EF4444 Red
        TrayVisualState::ReplayActive => (16, 185, 129), // #10B981 Emerald
    };

    for y in 0..SIZE as i32 {
        for x in 0..SIZE as i32 {
            let dx = if x < 6 {
                6 - x
            } else if x > 25 {
                x - 25
            } else {
                0
            };
            let dy = if y < 6 {
                6 - y
            } else if y > 25 {
                y - 25
            } else {
                0
            };
            let dist = ((dx * dx + dy * dy) as f32).sqrt();
            if dist <= 5.5 {
                set_px(&mut pixels, x, y, 15, 23, 42, 255);
            }
            if dist <= 5.5
                && ((3.8..=5.5).contains(&dist)
                    || (dx == 0 && (y == 1 || y == 2 || y == 29 || y == 30))
                    || (dy == 0 && (x == 1 || x == 2 || x == 29 || x == 30)))
            {
                set_px(&mut pixels, x, y, border.0, border.1, border.2, 255);
            }
        }
    }

    // Crisp camera viewfinder corner brackets
    let bracket = (248, 250, 252);
    for i in 0..6 {
        // Top-left
        set_px(&mut pixels, 7 + i, 7, bracket.0, bracket.1, bracket.2, 255);
        set_px(&mut pixels, 7, 7 + i, bracket.0, bracket.1, bracket.2, 255);
        // Top-right
        set_px(&mut pixels, 24 - i, 7, bracket.0, bracket.1, bracket.2, 255);
        set_px(&mut pixels, 24, 7 + i, bracket.0, bracket.1, bracket.2, 255);
        // Bottom-left
        set_px(&mut pixels, 7 + i, 24, bracket.0, bracket.1, bracket.2, 255);
        set_px(&mut pixels, 7, 24 - i, bracket.0, bracket.1, bracket.2, 255);
        // Bottom-right
        set_px(
            &mut pixels,
            24 - i,
            24,
            bracket.0,
            bracket.1,
            bracket.2,
            255,
        );
        set_px(
            &mut pixels,
            24,
            24 - i,
            bracket.0,
            bracket.1,
            bracket.2,
            255,
        );
    }

    // Center indicator dot / shutter ring
    let (cx, cy) = (15.5f32, 15.5f32);
    for y in 0..SIZE as i32 {
        for x in 0..SIZE as i32 {
            let d = (((x as f32) - cx).powi(2) + ((y as f32) - cy).powi(2)).sqrt();
            match state {
                TrayVisualState::Idle => {
                    if (3.6..=5.4).contains(&d) {
                        set_px(&mut pixels, x, y, 56, 189, 248, 255);
                    } else if d <= 2.2 {
                        set_px(&mut pixels, x, y, 248, 250, 252, 255);
                    }
                }
                TrayVisualState::Recording => {
                    if d <= 5.5 {
                        set_px(&mut pixels, x, y, 239, 68, 68, 255);
                    }
                }
                TrayVisualState::ReplayActive => {
                    if (3.3..=5.4).contains(&d) || d <= 1.8 {
                        set_px(&mut pixels, x, y, 16, 185, 129, 255);
                    }
                }
            }
        }
    }

    pixels
}

fn build_tray_icon(state: TrayVisualState) -> Result<Icon> {
    let rgba = generate_tray_rgba(state);
    Icon::from_rgba(rgba, 32, 32).context("Failed to construct tray icon RGBA")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icons_have_expected_dimensions_and_visible_pixels() {
        for state in [
            TrayVisualState::Idle,
            TrayVisualState::Recording,
            TrayVisualState::ReplayActive,
        ] {
            let rgba = generate_tray_rgba(state);
            assert_eq!(rgba.len(), 32 * 32 * 4);
            // Center pixel must be opaque
            let center_alpha = rgba[(16 * 32 + 16) * 4 + 3];
            assert_eq!(center_alpha, 255);
        }
    }
}
