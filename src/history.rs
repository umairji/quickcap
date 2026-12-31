use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::events::CaptureKind;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub path: PathBuf,
    pub kind: CaptureKind,
    pub mode: String,
    pub width: u32,
    pub height: u32,
    pub file_size: u64,
    pub timestamp: DateTime<Local>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CaptureHistory {
    pub entries: Vec<HistoryEntry>,
}

impl CaptureHistory {
    pub fn load_from(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(data) => serde_json::from_str(&data).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).context("Failed to create history directory")?;
        }
        let json = serde_json::to_string_pretty(self).context("Failed to serialize history")?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).context("Failed to write temp history file")?;
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        std::fs::rename(&tmp, path).context("Failed to commit history file")?;
        Ok(())
    }

    pub fn add_entry(&mut self, entry: HistoryEntry, max_items: usize) {
        self.entries.insert(0, entry);
        let limit = max_items.max(1);
        if self.entries.len() > limit {
            self.entries.truncate(limit);
        }
    }

    pub fn remove_by_id(&mut self, id: &str) -> Option<HistoryEntry> {
        if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
            Some(self.entries.remove(pos))
        } else {
            None
        }
    }

    pub fn remove_by_path(&mut self, path: &Path) {
        self.entries.retain(|e| e.path != path);
    }

    pub fn format_size(bytes: u64) -> String {
        const KB: f64 = 1024.0;
        const MB: f64 = KB * 1024.0;
        const GB: f64 = MB * 1024.0;
        let b = bytes as f64;
        if b >= GB {
            format!("{:.2} GB", b / GB)
        } else if b >= MB {
            format!("{:.1} MB", b / MB)
        } else if b >= KB {
            format!("{:.0} KB", b / KB)
        } else {
            format!("{bytes} B")
        }
    }
}

pub fn make_entry_id() -> String {
    let now = Local::now();
    format!(
        "{}_{}",
        now.format("%Y%m%d%H%M%S%3f"),
        now.timestamp_subsec_nanos()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_prunes_oldest_entries_beyond_limit() {
        let mut history = CaptureHistory::default();
        for i in 0..60 {
            history.add_entry(
                HistoryEntry {
                    id: format!("id_{i}"),
                    path: PathBuf::from(format!("capture_{i}.png")),
                    kind: CaptureKind::Screenshot,
                    mode: "region".to_string(),
                    width: 1920,
                    height: 1080,
                    file_size: 1024 * i,
                    timestamp: Local::now(),
                },
                50,
            );
        }

        assert_eq!(history.entries.len(), 50);
        assert_eq!(history.entries.first().unwrap().id, "id_59");
        assert_eq!(history.entries.last().unwrap().id, "id_10");
    }

    #[test]
    fn history_json_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "quickcap_hist_test_{}_{}",
            std::process::id(),
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let path = dir.join("history.json");
        let mut history = CaptureHistory::default();
        history.add_entry(
            HistoryEntry {
                id: "abc".to_string(),
                path: PathBuf::from("C:/Users/Test/Pictures/QuickCap/cap.png"),
                kind: CaptureKind::Screenshot,
                mode: "full".to_string(),
                width: 2560,
                height: 1440,
                file_size: 204800,
                timestamp: Local::now(),
            },
            50,
        );

        history.save_to(&path).expect("save history");
        let loaded = CaptureHistory::load_from(&path);
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].id, "abc");
        assert_eq!(loaded.entries[0].width, 2560);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_size_human_readable() {
        assert_eq!(CaptureHistory::format_size(512), "512 B");
        assert_eq!(CaptureHistory::format_size(2048), "2 KB");
        assert_eq!(CaptureHistory::format_size(3 * 1024 * 1024), "3.0 MB");
    }
}
