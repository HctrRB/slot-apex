//! One-click sanitized backup ZIP generator (`Saves/`, `States/`, `Config/` minus credentials).

use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::ZipWriter;

/// Files/directories excluded from backups so secrets never leak.
fn is_sensitive(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower.contains("retroachievements.toml")
        || lower.contains("wifi")
        || lower.contains("wpa_supplicant")
        || lower.contains("bluetooth")
        || lower.ends_with(".token")
        || lower.ends_with("token.json")
        || lower.ends_with("auth.json")
        || lower.ends_with(".key")
}

/// Builds a ZIP containing `Saves/`, `States/`, and sanitized `Config/` files.
pub fn build_backup_zip(root: &Path) -> Result<Vec<u8>, String> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for top in ["Saves", "States", "Config"] {
            let dir = root.join(top);
            if dir.is_dir() {
                add_dir(root, &dir, &mut zip, opts)?;
            }
        }
        zip.finish().map_err(|e| format!("zip finish: {e}"))?;
    }
    Ok(cursor.into_inner())
}

fn add_dir(
    root: &Path,
    dir: &Path,
    zip: &mut ZipWriter<&mut Cursor<Vec<u8>>>,
    opts: SimpleFileOptions,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            add_dir(root, &path, zip, opts)?;
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if is_sensitive(&rel_str) {
            continue;
        }
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        zip.start_file(rel_str, opts)
            .map_err(|e| format!("zip start_file: {e}"))?;
        zip.write_all(&bytes)
            .map_err(|e| format!("zip write: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_includes_saves_and_strips_credentials() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Saves/GBA")).unwrap();
        fs::create_dir_all(dir.path().join("Config")).unwrap();
        fs::create_dir_all(dir.path().join("Saves/RetroAchievements/abc")).unwrap();
        fs::write(dir.path().join("Saves/GBA/Fusion.sav"), b"save-data").unwrap();
        fs::write(dir.path().join("Config/apex.state"), b"language=es\n").unwrap();
        fs::write(
            dir.path().join("Config/retroachievements.toml"),
            b"password=secret",
        )
        .unwrap();
        fs::write(
            dir.path().join("Saves/RetroAchievements/abc/auth.json"),
            b"tok",
        )
        .unwrap();

        let bytes = build_backup_zip(dir.path()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.iter().any(|n| n == "Saves/GBA/Fusion.sav"));
        assert!(names.iter().any(|n| n == "Config/apex.state"));
        assert!(!names.iter().any(|n| n.contains("retroachievements.toml")));
        assert!(!names.iter().any(|n| n.contains("auth.json")));
    }
}
