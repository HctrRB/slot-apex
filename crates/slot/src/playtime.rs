//! Active playtime tracking stored in `Saves/play_log.json`.
//!
//! Only active gameplay time counts (pause menu, sleep, and shelf browsing are excluded).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use slot_store::Platform;

pub const LOG_FILE: &str = "Saves/play_log.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayEntry {
    pub platform: String,
    pub stem: String,
    pub total_secs: u64,
    pub sessions: u32,
    pub last_played: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayLog {
    #[serde(default)]
    pub games: BTreeMap<String, PlayEntry>,
}

impl PlayLog {
    pub fn key(platform: Platform, stem: &str) -> String {
        format!("{}/{stem}", platform.dir_name())
    }

    pub fn path(root: &Path) -> PathBuf {
        root.join(LOG_FILE)
    }

    pub fn load(root: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(Self::path(root)) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, root: &Path) {
        let path = Self::path(root);
        let Ok(json) = serde_json::to_vec_pretty(self) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = slot_store::atomic_write(&path, &json);
    }

    pub fn record(&mut self, platform: Platform, stem: &str, secs: u64, now_epoch: u64) {
        if secs == 0 {
            return;
        }
        let k = Self::key(platform, stem);
        let entry = self.games.entry(k).or_insert_with(|| PlayEntry {
            platform: platform.dir_name().to_string(),
            stem: stem.to_string(),
            total_secs: 0,
            sessions: 0,
            last_played: 0,
        });
        entry.total_secs = entry.total_secs.saturating_add(secs);
        entry.sessions = entry.sessions.saturating_add(1);
        entry.last_played = entry.last_played.max(now_epoch);
    }

    pub fn get(&self, platform: Platform, stem: &str) -> Option<&PlayEntry> {
        self.games.get(&Self::key(platform, stem))
    }

    pub fn total_secs(&self, platform: Platform, stem: &str) -> u64 {
        self.get(platform, stem).map_or(0, |e| e.total_secs)
    }

    pub fn ranked(&self) -> Vec<&PlayEntry> {
        let mut out: Vec<&PlayEntry> = self.games.values().collect();
        out.sort_by(|a, b| {
            b.total_secs
                .cmp(&a.total_secs)
                .then_with(|| b.last_played.cmp(&a.last_played))
                .then_with(|| a.stem.to_lowercase().cmp(&b.stem.to_lowercase()))
        });
        out
    }
}

/// Formats seconds compactly for PCB stickers and shelf badges (`42m`, `3h 15m`, `12h`).
pub fn format_duration(secs: u64) -> String {
    if secs < 60 {
        return format!("{secs}s");
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("{mins}m");
    }
    let hours = mins / 60;
    let rem = mins % 60;
    if rem == 0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {rem:02}m")
    }
}

/// Wear patina stage (0 = mint, 1 = light, 2 = played, 3 = loved) driven by playtime.
pub fn wear_stage(secs: u64) -> u8 {
    let hours = secs / 3600;
    if hours >= 40 {
        3
    } else if hours >= 15 {
        2
    } else if hours >= 3 {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_save_load_and_rank() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = PlayLog::default();
        log.record(Platform::Gba, "Metroid Fusion", 3720, 100);
        log.record(Platform::Gbc, "Pokemon Crystal", 7200, 200);
        log.record(Platform::Gba, "Metroid Fusion", 180, 300);
        log.save(dir.path());

        let back = PlayLog::load(dir.path());
        assert_eq!(back.total_secs(Platform::Gba, "Metroid Fusion"), 3900);
        assert_eq!(
            back.get(Platform::Gba, "Metroid Fusion").unwrap().sessions,
            2
        );
        let ranked = back.ranked();
        assert_eq!(ranked[0].stem, "Pokemon Crystal");
        assert_eq!(ranked[1].stem, "Metroid Fusion");
    }

    #[test]
    fn duration_and_wear_formatting() {
        assert_eq!(format_duration(45), "45s");
        assert_eq!(format_duration(900), "15m");
        assert_eq!(format_duration(3600), "1h");
        assert_eq!(format_duration(3900), "1h 05m");
        assert_eq!(wear_stage(0), 0);
        assert_eq!(wear_stage(4 * 3600), 1);
        assert_eq!(wear_stage(16 * 3600), 2);
        assert_eq!(wear_stage(42 * 3600), 3);
    }
}
