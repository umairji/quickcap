use anyhow::{anyhow, Result};
use image::RgbaImage;

/// Extracts text from an `RgbaImage` using the native Windows `Windows.Media.Ocr` API.
/// Returns `Ok(String)` with lines joined by `\r\n` (empty string if no text is detected).
pub fn extract_text_from_image(img: &RgbaImage) -> Result<String> {
    if img.width() == 0 || img.height() == 0 {
        return Ok(String::new());
    }

    #[cfg(windows)]
    {
        run_windows_ocr(img)
    }

    #[cfg(not(windows))]
    {
        let _ = img;
        Err(anyhow!(
            "Native Windows.Media.Ocr is only available on Windows 10/11."
        ))
    }
}

/// Converts an RGBA buffer into BGRA8 format suitable for `Windows.Graphics.Imaging.SoftwareBitmap`.
pub fn rgba_to_bgra_bytes(img: &RgbaImage) -> Vec<u8> {
    let src = img.as_raw();
    let mut bgra = Vec::with_capacity(src.len());
    let (chunks, _) = src.as_chunks::<4>();
    for chunk in chunks {
        let a = chunk[3];
        if a == 255 {
            bgra.push(chunk[2]);
            bgra.push(chunk[1]);
            bgra.push(chunk[0]);
            bgra.push(255);
        } else {
            let alpha = a as f32 / 255.0;
            bgra.push((chunk[2] as f32 * alpha) as u8);
            bgra.push((chunk[1] as f32 * alpha) as u8);
            bgra.push((chunk[0] as f32 * alpha) as u8);
            bgra.push(a);
        }
    }
    bgra
}

#[cfg(windows)]
fn run_windows_ocr(img: &RgbaImage) -> Result<String> {
    use anyhow::Context;
    use image::imageops::FilterType;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages().context(
        "Failed to initialize Windows OCR engine. Verify a Windows language pack is installed.",
    )?;

    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(10_000).max(256);
    let working_owned;
    let working = if img.width() > max_dim || img.height() > max_dim {
        let scale = (max_dim as f32 / img.width().max(img.height()) as f32).min(1.0);
        let nw = (img.width() as f32 * scale).round().max(1.0) as u32;
        let nh = (img.height() as f32 * scale).round().max(1.0) as u32;
        working_owned = image::imageops::resize(img, nw, nh, FilterType::Triangle);
        &working_owned
    } else {
        img
    };

    let bgra = rgba_to_bgra_bytes(working);
    let writer = DataWriter::new().context("Failed to create WinRT DataWriter")?;
    writer
        .WriteBytes(&bgra)
        .context("Failed to copy bitmap bytes into DataWriter")?;
    let buffer = writer
        .DetachBuffer()
        .context("Failed to detach WinRT buffer")?;

    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        working.width() as i32,
        working.height() as i32,
        BitmapAlphaMode::Premultiplied,
    )
    .context("Failed to create SoftwareBitmap for OCR")?;

    let async_op = engine
        .RecognizeAsync(&bitmap)
        .context("OCR RecognizeAsync invocation failed")?;
    let result = async_op
        .get()
        .map_err(|err| anyhow!("Windows OCR recognition failed: {err}"))?;

    let lines = result
        .Lines()
        .context("Failed to read recognized OCR lines")?;
    let mut collected = Vec::with_capacity(lines.Size().unwrap_or(0) as usize);
    for line in lines {
        if let Ok(text) = line.Text() {
            let s = text.to_string();
            if !s.is_empty() {
                collected.push(s);
            }
        }
    }

    Ok(collected.join("\r\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn rgba_to_bgra_swizzles_and_premultiplies() {
        let mut img = RgbaImage::new(2, 1);
        img.put_pixel(0, 0, Rgba([10, 20, 30, 255]));
        img.put_pixel(1, 0, Rgba([200, 100, 50, 128]));

        let bgra = rgba_to_bgra_bytes(&img);
        assert_eq!(&bgra[0..4], &[30, 20, 10, 255]);
        assert_eq!(bgra[7], 128);
        assert!(bgra[4] < 50 && bgra[5] < 100 && bgra[6] < 200);
    }
}
