use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};

use crate::config::{QualityPreset, VideoConfig};
use crate::events::ScreenRect;
use crate::video::probe::{apply_no_window, ProbeResult};

#[derive(Debug, Clone)]
pub struct RecordingSpec {
    pub ffmpeg_path: PathBuf,
    pub fps: u32,
    pub encoder: String,
    pub quality: QualityPreset,
    pub region: Option<ScreenRect>,
    pub system_audio_device: Option<String>,
    pub mic_device: Option<String>,
    pub output_path: PathBuf,
    pub export_gif_after: bool,
}

impl RecordingSpec {
    pub fn from_config(
        cfg: &VideoConfig,
        probe: &ProbeResult,
        region: Option<ScreenRect>,
        output_path: PathBuf,
        export_gif_after: bool,
    ) -> Result<Self> {
        let ffmpeg_path = probe
            .ffmpeg_path
            .clone()
            .ok_or_else(|| anyhow!("FFmpeg not found. Install FFmpeg or configure its path in Settings -> Video & Audio."))?;
        let encoder = probe.resolve_encoder(cfg.encoder).to_string();
        let system_audio_device = if cfg.record_system_audio {
            probe.loopback_device.clone()
        } else {
            None
        };
        let mic_device = if cfg.record_microphone {
            cfg.mic_device_name
                .clone()
                .or_else(|| probe.audio_devices.first().cloned())
        } else {
            None
        };
        let even_region = region.map(|r| r.with_even_dimensions());

        Ok(Self {
            ffmpeg_path,
            fps: cfg.fps,
            encoder,
            quality: cfg.quality_preset,
            region: even_region,
            system_audio_device,
            mic_device,
            output_path,
            export_gif_after,
        })
    }

    pub fn has_audio(&self) -> bool {
        self.system_audio_device.is_some() || self.mic_device.is_some()
    }
}

pub fn encoder_flags(encoder: &str, quality: QualityPreset) -> Vec<String> {
    let cq = quality.cq_value().to_string();
    match encoder {
        "h264_nvenc" => vec![
            "-preset".into(),
            "p1".into(),
            "-rc".into(),
            "vbr".into(),
            "-cq".into(),
            cq,
        ],
        "h264_amf" => vec![
            "-quality".into(),
            "speed".into(),
            "-rc".into(),
            "cqp".into(),
            "-qp_i".into(),
            cq.clone(),
            "-qp_p".into(),
            cq,
        ],
        "h264_qsv" => vec![
            "-preset".into(),
            "veryfast".into(),
            "-global_quality".into(),
            cq,
        ],
        _ => vec!["-preset".into(), "ultrafast".into(), "-crf".into(), cq],
    }
}

/// Builds FFmpeg CLI arguments for fullscreen or region-locked gdigrab recording.
pub fn build_ffmpeg_args(spec: &RecordingSpec, target_path: &Path, muted: bool) -> Vec<String> {
    let mut args = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-f".into(),
        "gdigrab".into(),
        "-framerate".into(),
        spec.fps.to_string(),
    ];

    if let Some(region) = spec.region {
        let even = region.with_even_dimensions();
        args.extend([
            "-offset_x".into(),
            even.x.to_string(),
            "-offset_y".into(),
            even.y.to_string(),
            "-video_size".into(),
            format!("{}x{}", even.width, even.height),
        ]);
    }
    args.extend(["-i".into(), "desktop".into()]);

    // Audio inputs
    let mut audio_inputs: Vec<&str> = Vec::new();
    if let Some(ref sys) = spec.system_audio_device {
        audio_inputs.push(sys.as_str());
    }
    if let Some(ref mic) = spec.mic_device {
        audio_inputs.push(mic.as_str());
    }

    if !audio_inputs.is_empty() && !muted {
        for dev in &audio_inputs {
            args.extend([
                "-f".into(),
                "dshow".into(),
                "-i".into(),
                format!("audio={dev}"),
            ]);
        }
        if audio_inputs.len() == 2 {
            args.extend([
                "-filter_complex".into(),
                "[1:a][2:a]amix=inputs=2:duration=longest:dropout_transition=0[aout]".into(),
                "-map".into(),
                "0:v".into(),
                "-map".into(),
                "[aout]".into(),
            ]);
        } else {
            args.extend(["-map".into(), "0:v".into(), "-map".into(), "1:a".into()]);
        }
        args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "128k".into()]);
    } else if !audio_inputs.is_empty() && muted {
        // Keep identical AAC audio track layout across paused/muted MPEG-TS segments so concat stays valid.
        args.extend([
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "anullsrc=channel_layout=stereo:sample_rate=48000".into(),
            "-shortest".into(),
            "-map".into(),
            "0:v".into(),
            "-map".into(),
            "1:a".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "128k".into(),
        ]);
    }

    args.extend(["-c:v".into(), spec.encoder.clone()]);
    args.extend(encoder_flags(&spec.encoder, spec.quality));
    args.extend(["-pix_fmt".into(), "yuv420p".into()]);

    if target_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }
    args.push(target_path.to_string_lossy().into_owned());
    args
}

pub struct ActiveRecorder {
    pub spec: RecordingSpec,
    child: Option<Child>,
    segments: Vec<PathBuf>,
    temp_dir: Option<PathBuf>,
    pub paused: bool,
    pub muted: bool,
    started_at: Instant,
    accumulated: Duration,
    segment_started_at: Option<Instant>,
}

impl ActiveRecorder {
    pub fn start(spec: RecordingSpec) -> Result<Self> {
        if let Some(parent) = spec.output_path.parent() {
            std::fs::create_dir_all(parent).context("Failed to create video output directory")?;
        }
        let child = spawn_ffmpeg_recording(&spec, &spec.output_path, false)?;
        let now = Instant::now();
        Ok(Self {
            spec,
            child: Some(child),
            segments: Vec::new(),
            temp_dir: None,
            paused: false,
            muted: false,
            started_at: now,
            accumulated: Duration::ZERO,
            segment_started_at: Some(now),
        })
    }

    pub fn elapsed_secs(&self) -> u64 {
        let current = self
            .segment_started_at
            .map(|t| t.elapsed())
            .unwrap_or(Duration::ZERO);
        (self.accumulated + current).as_secs()
    }

    fn ensure_segment_mode(&mut self) -> Result<PathBuf> {
        if let Some(ref dir) = self.temp_dir {
            return Ok(dir.clone());
        }
        let dir = std::env::temp_dir().join(format!(
            "QuickCap_rec_{}_{}",
            std::process::id(),
            self.started_at.elapsed().as_nanos()
        ));
        std::fs::create_dir_all(&dir).context("Failed to create temp segment directory")?;
        self.temp_dir = Some(dir.clone());
        Ok(dir)
    }

    /// Transitions the initial MP4 segment into a `.ts` segment so subsequent resumed/unmuted
    /// segments concatenate losslessly with zero A/V drift on Windows.
    fn finalize_current_into_segment(&mut self) -> Result<()> {
        let had_segments = !self.segments.is_empty();
        if let Some(child) = self.child.take() {
            graceful_stop_child(child)?;
        }
        if let Some(seg_start) = self.segment_started_at.take() {
            self.accumulated += seg_start.elapsed();
        }
        if !had_segments && self.spec.output_path.exists() {
            let dir = self.ensure_segment_mode()?;
            let ts_path = dir.join("seg_000.ts");
            remux_to_ts(&self.spec.ffmpeg_path, &self.spec.output_path, &ts_path)?;
            let _ = std::fs::remove_file(&self.spec.output_path);
            self.segments.push(ts_path);
        }
        Ok(())
    }

    pub fn toggle_pause(&mut self) -> Result<bool> {
        if !self.paused {
            self.finalize_current_into_segment()?;
            self.paused = true;
            Ok(true)
        } else {
            let dir = self.ensure_segment_mode()?;
            let seg_path = dir.join(format!("seg_{:03}.ts", self.segments.len()));
            let child = spawn_ffmpeg_recording(&self.spec, &seg_path, self.muted)?;
            self.segments.push(seg_path);
            self.child = Some(child);
            self.segment_started_at = Some(Instant::now());
            self.paused = false;
            Ok(false)
        }
    }

    pub fn toggle_mute(&mut self) -> Result<bool> {
        self.muted = !self.muted;
        if !self.paused {
            self.finalize_current_into_segment()?;
            let dir = self.ensure_segment_mode()?;
            let seg_path = dir.join(format!("seg_{:03}.ts", self.segments.len()));
            let child = spawn_ffmpeg_recording(&self.spec, &seg_path, self.muted)?;
            self.segments.push(seg_path);
            self.child = Some(child);
            self.segment_started_at = Some(Instant::now());
        }
        Ok(self.muted)
    }

    pub fn stop(mut self) -> Result<(PathBuf, u64, u64, bool)> {
        let duration_secs = self.elapsed_secs();
        if let Some(child) = self.child.take() {
            graceful_stop_child(child)?;
        }

        if !self.segments.is_empty() {
            let dir = self.ensure_segment_mode()?;
            concat_ts_segments(
                &self.spec.ffmpeg_path,
                &self.segments,
                &dir.join("concat.txt"),
                &self.spec.output_path,
            )?;
            let _ = std::fs::remove_dir_all(&dir);
        }

        let file_size = std::fs::metadata(&self.spec.output_path)
            .map(|m| m.len())
            .unwrap_or(0);
        if file_size == 0 {
            return Err(anyhow!(
                "Recording produced an empty file. Check FFmpeg stderr or device permissions."
            ));
        }
        Ok((
            self.spec.output_path,
            duration_secs,
            file_size,
            self.spec.export_gif_after,
        ))
    }

    pub fn cancel(mut self) {
        if let Some(child) = self.child.take() {
            let _ = graceful_stop_child(child);
        }
        let _ = std::fs::remove_file(&self.spec.output_path);
        if let Some(dir) = self.temp_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn spawn_ffmpeg_recording(spec: &RecordingSpec, target_path: &Path, muted: bool) -> Result<Child> {
    let args = build_ffmpeg_args(spec, target_path, muted);
    tracing::info!(
        "Starting FFmpeg recording: {:?} {:?}",
        spec.ffmpeg_path,
        args
    );
    let mut cmd = Command::new(&spec.ffmpeg_path);
    cmd.args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    apply_no_window(&mut cmd);
    cmd.spawn()
        .with_context(|| format!("Failed to launch FFmpeg at {:?}", spec.ffmpeg_path))
}

/// Sends `'q\n'` to FFmpeg stdin so the MP4 moov atom is flushed cleanly before waiting up to 5s.
pub fn graceful_stop_child(mut child: Child) -> Result<()> {
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(b"q\n");
        let _ = stdin.flush();
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => return Ok(()),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(());
            }
        }
    }
}

fn remux_to_ts(ffmpeg: &Path, input_mp4: &Path, output_ts: &Path) -> Result<()> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-i",
        &input_mp4.to_string_lossy(),
        "-c",
        "copy",
        "-bsf:v",
        "h264_mp4toannexb",
        "-f",
        "mpegts",
        &output_ts.to_string_lossy(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    apply_no_window(&mut cmd);
    let status = cmd.status().context("Failed to remux recording segment")?;
    if !status.success() {
        return Err(anyhow!("FFmpeg segment remux failed with status {status}"));
    }
    Ok(())
}

pub fn concat_ts_segments(
    ffmpeg: &Path,
    segments: &[PathBuf],
    list_path: &Path,
    output_mp4: &Path,
) -> Result<()> {
    let valid_segments: Vec<&PathBuf> = segments
        .iter()
        .filter(|p| std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false))
        .collect();
    if valid_segments.is_empty() {
        return Err(anyhow!("No recorded segments available to concatenate."));
    }

    let mut content = String::new();
    for seg in valid_segments {
        let normalized = seg
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''");
        content.push_str(&format!("file '{normalized}'\n"));
    }
    std::fs::write(list_path, content).context("Failed to write FFmpeg concat list")?;

    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "concat",
        "-safe",
        "0",
        "-i",
        &list_path.to_string_lossy(),
        "-c",
        "copy",
        "-movflags",
        "+faststart",
        &output_mp4.to_string_lossy(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    apply_no_window(&mut cmd);
    let status = cmd
        .status()
        .context("Failed to concatenate video segments")?;
    if !status.success() {
        return Err(anyhow!("FFmpeg concat failed with status {status}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spec(encoder: &str, region: Option<ScreenRect>) -> RecordingSpec {
        RecordingSpec {
            ffmpeg_path: PathBuf::from("ffmpeg"),
            fps: 60,
            encoder: encoder.to_string(),
            quality: QualityPreset::Balanced,
            region,
            system_audio_device: None,
            mic_device: None,
            output_path: PathBuf::from("out.mp4"),
            export_gif_after: false,
        }
    }

    #[test]
    fn encoder_flags_match_spec_for_all_encoders() {
        assert_eq!(
            encoder_flags("h264_nvenc", QualityPreset::High),
            vec!["-preset", "p1", "-rc", "vbr", "-cq", "18"]
        );
        assert_eq!(
            encoder_flags("h264_amf", QualityPreset::Balanced),
            vec!["-quality", "speed", "-rc", "cqp", "-qp_i", "23", "-qp_p", "23"]
        );
        assert_eq!(
            encoder_flags("h264_qsv", QualityPreset::Fast),
            vec!["-preset", "veryfast", "-global_quality", "28"]
        );
        assert_eq!(
            encoder_flags("libx264", QualityPreset::Balanced),
            vec!["-preset", "ultrafast", "-crf", "23"]
        );
    }

    #[test]
    fn build_args_clamps_odd_region_dimensions_for_yuv420p() {
        let spec = sample_spec(
            "h264_nvenc",
            Some(ScreenRect {
                x: 100,
                y: 50,
                width: 1279,
                height: 719,
            }),
        );
        let args = build_ffmpeg_args(&spec, Path::new("clip.mp4"), false);
        assert!(args.windows(2).any(|w| w == ["-offset_x", "100"]));
        assert!(args.windows(2).any(|w| w == ["-offset_y", "50"]));
        assert!(args.windows(2).any(|w| w == ["-video_size", "1278x718"]));
        assert!(args.windows(2).any(|w| w == ["-pix_fmt", "yuv420p"]));
        assert!(args.windows(2).any(|w| w == ["-movflags", "+faststart"]));
    }

    #[test]
    fn build_args_includes_dual_audio_amix_when_both_enabled() {
        let mut spec = sample_spec("libx264", None);
        spec.system_audio_device = Some("Stereo Mix".to_string());
        spec.mic_device = Some("USB Mic".to_string());
        let args = build_ffmpeg_args(&spec, Path::new("clip.mp4"), false);
        assert!(args.contains(&"audio=Stereo Mix".to_string()));
        assert!(args.contains(&"audio=USB Mic".to_string()));
        assert!(args.contains(&"-filter_complex".to_string()));
    }
}
