use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{anyhow, Context, Result};

use crate::video::probe::apply_no_window;

pub fn build_gif_filtergraph(fps: u32, max_width: u32) -> String {
    let clamped_fps = fps.clamp(5, 30);
    let clamped_w = max_width.clamp(160, 1920);
    format!(
        "fps={clamped_fps},scale={clamped_w}:-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse"
    )
}

pub fn build_gif_args(input: &Path, output: &Path, fps: u32, max_width: u32) -> Vec<String> {
    vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-vf".into(),
        build_gif_filtergraph(fps, max_width),
        output.to_string_lossy().into_owned(),
    ]
}

pub fn build_webp_args(input: &Path, output: &Path, fps: u32, max_width: u32) -> Vec<String> {
    let clamped_fps = fps.clamp(5, 30);
    let clamped_w = max_width.clamp(160, 1920);
    vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-vf".into(),
        format!("fps={clamped_fps},scale={clamped_w}:-1:flags=lanczos"),
        "-c:v".into(),
        "libwebp".into(),
        "-lossless".into(),
        "0".into(),
        "-compression_level".into(),
        "4".into(),
        "-q:v".into(),
        "75".into(),
        "-loop".into(),
        "0".into(),
        output.to_string_lossy().into_owned(),
    ]
}

pub fn export_gif(
    ffmpeg: &Path,
    input: &Path,
    output: &Path,
    fps: u32,
    max_width: u32,
) -> Result<(PathBuf, u64)> {
    let args = build_gif_args(input, output, fps, max_width);
    run_export(ffmpeg, &args, output, "GIF")
}

pub fn export_webp(
    ffmpeg: &Path,
    input: &Path,
    output: &Path,
    fps: u32,
    max_width: u32,
) -> Result<(PathBuf, u64)> {
    let args = build_webp_args(input, output, fps, max_width);
    run_export(ffmpeg, &args, output, "WebP")
}

fn run_export(
    ffmpeg: &Path,
    args: &[String],
    output: &Path,
    label: &str,
) -> Result<(PathBuf, u64)> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    apply_no_window(&mut cmd);
    let status = cmd
        .status()
        .with_context(|| format!("Failed to launch FFmpeg for {label} export"))?;
    if !status.success() {
        return Err(anyhow!("{label} export failed with status {status}"));
    }
    let size = std::fs::metadata(output).map(|m| m.len()).unwrap_or(0);
    Ok((output.to_path_buf(), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_palettegen_filtergraph_matches_spec() {
        let fg = build_gif_filtergraph(15, 800);
        assert_eq!(
            fg,
            "fps=15,scale=800:-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse"
        );
    }

    #[test]
    fn webp_args_include_loop_and_scale() {
        let args = build_webp_args(Path::new("in.mp4"), Path::new("out.webp"), 12, 640);
        assert!(args.contains(&"libwebp".to_string()));
        assert!(args.contains(&"fps=12,scale=640:-1:flags=lanczos".to_string()));
        assert!(args.windows(2).any(|w| w == ["-loop", "0"]));
    }
}
