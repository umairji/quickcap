use std::borrow::Cow;

use anyhow::{Context, Result};
use arboard::{Clipboard, ImageData};
use image::RgbaImage;

pub fn copy_image_to_clipboard(img: &RgbaImage) -> Result<()> {
    let mut clipboard = Clipboard::new().context("Failed to open system clipboard")?;
    let image_data = ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: Cow::Borrowed(img.as_raw()),
    };
    clipboard
        .set_image(image_data)
        .context("Failed to write image to clipboard")?;
    Ok(())
}

pub fn copy_text_to_clipboard(text: &str) -> Result<()> {
    let mut clipboard = Clipboard::new().context("Failed to open system clipboard")?;
    clipboard
        .set_text(text.to_string())
        .context("Failed to write text to clipboard")?;
    Ok(())
}
