use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::SystemTime;

use anyhow::{anyhow, Context, Result};

use crate::config::VideoConfig;
use crate::video::probe::{apply_no_window, ProbeResult};
use crate::video::recorder::{concat_ts_segments, encoder_flags, graceful_stop_child};

pub const REPLAY_SEGMENT_SECS: u32 = 5;

pub fn replay_temp_dir() -> PathBuf {
    std::env::temp_dir().join("QuickCap").join("replay_buffer")
}

pub fn build_replay_args(
    cfg: &VideoConfig,
    encoder: &str,
    segment_pattern: &Path,
    loopback_device: Option<&str>,
) -> Vec<String> {
    let wrap_count = cfg
        .replay_duration_secs
        .div_ceil(REPLAY_SEGMENT_SECS)
        .max(2)
        + 1;
    let mut args = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-f".into(),
        "gdigrab".into(),
        "-framerate".into(),
        cfg.fps.to_string(),
        "-i".into(),
        "desktop".into(),
    ];

    if let Some(sys) = loopback_device {
        if cfg.record_system_audio {
            args.extend([
                "-f".into(),
                "dshow".into(),
                "-i".into(),
                format!("audio={sys}"),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "128k".into(),
            ]);
        }
    }

    args.extend(["-c:v".into(), encoder.to_string()]);
    args.extend(encoder_flags(encoder, cfg.quality_preset));
    args.extend([
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-g".into(),
        (cfg.fps * REPLAY_SEGMENT_SECS).to_string(),
        "-f".into(),
        "segment".into(),
        "-segment_time".into(),
        REPLAY_SEGMENT_SECS.to_string(),
        "-segment_wrap".into(),
        wrap_count.to_string(),
        "-reset_timestamps".into(),
        "1".into(),
        segment_pattern.to_string_lossy().into_owned(),
    ]);
    args
}

pub struct ReplayBuffer {
    child: Option<Child>,
    dir: PathBuf,
    pub duration_secs: u32,
}

impl ReplayBuffer {
    pub fn start(cfg: &VideoConfig, probe: &ProbeResult) -> Result<Self> {
        let ffmpeg = probe
            .ffmpeg_path
            .clone()
            .ok_or_else(|| anyhow!("FFmpeg is required for Instant Replay."))?;
        let dir = replay_temp_dir();
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        std::fs::create_dir_all(&dir).context("Failed to create replay buffer directory")?;

        let encoder = probe.resolve_encoder(cfg.encoder);
        let pattern = dir.join("replay_%03d.ts");
        let args = build_replay_args(cfg, encoder, &pattern, probe.loopback_device.as_deref());

        let mut cmd = Command::new(&ffmpeg);
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        apply_no_window(&mut cmd);
        let child = cmd
            .spawn()
            .context("Failed to start Instant Replay buffer")?;

        Ok(Self {
            child: Some(child),
            dir,
            duration_secs: cfg.replay_duration_secs,
        })
    }

    /// Saves the currently buffered rolling segments into `output_path` without re-encoding.
    pub fn save_snapshot(&self, ffmpeg: &Path, output_path: &Path) -> Result<(PathBuf, u64)> {
        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent).context("Failed to create replay output directory")?;
        }
        let segments = collect_ordered_segments(&self.dir, self.duration_secs)?;
        if segments.is_empty() {
            return Err(anyhow!(
                "No completed replay segments yet. Keep Instant Replay active for at least 5 seconds."
            ));
        }
        let list_path = self.dir.join("concat.txt");
        concat_ts_segments(ffmpeg, &segments, &list_path, output_path)?;
        let size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
        Ok((output_path.to_path_buf(), size))
    }

    pub fn stop(mut self) {
        if let Some(child) = self.child.take() {
            let _ = graceful_stop_child(child);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Drop for ReplayBuffer {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let _ = graceful_stop_child(child);
        }
    }
}

/// Orders completed `.ts` replay segments chronologically by modification timestamp.
/// Skips the newest file if more than one segment exists so we never read a partially-flushed segment.
pub fn collect_ordered_segments(dir: &Path, duration_secs: u32) -> Result<Vec<PathBuf>> {
    let mut entries: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(dir).context("Failed to read replay buffer directory")? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("ts") {
            continue;
        }
        let meta = entry.metadata()?;
        if meta.len() == 0 {
            continue;
        }
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        entries.push((modified, path));
    }

    entries.sort_by_key(|(t, _)| *t);
    if entries.len() > 1 {
        // Avoid the actively written rolling segment at the tail.
        entries.pop();
    }
    let max_segments = duration_secs.div_ceil(REPLAY_SEGMENT_SECS).max(1) as usize;
    if entries.len() > max_segments {
        let drop_count = entries.len() - max_segments;
        entries.drain(0..drop_count);
    }

    Ok(entries.into_iter().map(|(_, p)| p).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_replay_args_uses_segment_wrap_and_reset_timestamps() {
        let cfg = VideoConfig {
            replay_duration_secs: 30,
            fps: 60,
            ..Default::default()
        };
        let args = build_replay_args(&cfg, "h264_nvenc", Path::new("replay_%03d.ts"), None);

        assert!(args.windows(2).any(|w| w == ["-f", "segment"]));
        assert!(args.windows(2).any(|w| w == ["-segment_time", "5"]));
        assert!(args.windows(2).any(|w| w == ["-segment_wrap", "7"]));
        assert!(args.windows(2).any(|w| w == ["-reset_timestamps", "1"]));
    }
}
