//! Hidden games list stored in `Config/hidden.txt` (inspired by `unslot`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use slot_store::Platform;

pub const HIDDEN_FILE: &str = "Config/hidden.txt";

static HIDDEN_GEN: AtomicU64 = AtomicU64::new(1);

pub fn generation() -> u64 {
    HIDDEN_GEN.load(Ordering::Relaxed)
}

pub fn path(root: &Path) -> PathBuf {
    root.join(HIDDEN_FILE)
}

pub fn entry_key(platform: Platform, rom_name: &str) -> String {
    format!("Games/{}/{rom_name}", platform.dir_name())
}

pub fn load(root: &Path) -> BTreeSet<String> {
    let Ok(text) = std::fs::read_to_string(path(root)) else {
        return BTreeSet::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

pub fn save(root: &Path, set: &BTreeSet<String>) -> std::io::Result<()> {
    let p = path(root);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut text = String::from("# Hidden games (one path per line)\n");
    for item in set {
        text.push_str(item);
        text.push('\n');
    }
    let res = slot_store::atomic_write(&p, text.as_bytes());
    if res.is_ok() {
        HIDDEN_GEN.fetch_add(1, Ordering::Relaxed);
    }
    res
}

pub fn toggle(root: &Path, platform: Platform, rom_name: &str) -> bool {
    let mut set = load(root);
    let key = entry_key(platform, rom_name);
    let now_hidden = if set.remove(&key) {
        false
    } else {
        set.insert(key);
        true
    };
    let _ = save(root, &set);
    now_hidden
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_hidden_games_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        assert!(toggle(dir.path(), Platform::Gba, "Bonus.gba"));
        assert!(load(dir.path()).contains("Games/GBA/Bonus.gba"));
        assert!(!toggle(dir.path(), Platform::Gba, "Bonus.gba"));
        assert!(!load(dir.path()).contains("Games/GBA/Bonus.gba"));
    }
}
