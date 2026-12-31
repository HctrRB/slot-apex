//! Custom single-pass RetroArch `.glsl` and `.glslp` shader loader (adapted from `unslot`).
//!
//! Bad or multi-pass user shaders never crash `slot`: errors are logged and the caller falls back
//! safely to the built-in shader.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub const DIR: &str = "Shaders";

static SHADER_GEN: AtomicU64 = AtomicU64::new(1);

pub fn generation() -> u64 {
    SHADER_GEN.load(Ordering::Relaxed)
}

pub fn bump_generation() {
    SHADER_GEN.fetch_add(1, Ordering::Relaxed);
}

/// Lists `.glsl` and `.glslp` files in `Shaders/`, sorted case-insensitively.
pub fn list(root: &Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(root.join(DIR))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && !slot_store::is_hidden(p))
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("glsl") || e.eq_ignore_ascii_case("glslp"))
        })
        .filter_map(|p| Some(p.file_name()?.to_str()?.to_owned()))
        .collect();
    files.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    files
}

/// Lists supported single-pass `.glsl` and `.glslp` files in `Shaders/`, excluding
/// `gba-color-old` which is built directly into the Color Correction setting.
pub fn list_supported(root: &Path) -> Vec<String> {
    list(root)
        .into_iter()
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            lower != "gba-color-old.glsl" && lower != "gba-color-old.glslp"
        })
        .filter(|name| load(root, name).is_ok())
        .collect()
}

/// Clean short display label for a custom shader filename in the console menu.
pub fn display_label(name: &str) -> String {
    const MAX: usize = 24;
    if name.chars().count() <= MAX {
        return name.to_string();
    }
    let mut out: String = name.chars().take(MAX - 3).collect();
    out.push_str("...");
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedShader {
    pub name: String,
    pub source: String,
    pub linear: bool,
}

fn cfg_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line.split_once('=')?;
        if k.trim().eq_ignore_ascii_case(key) {
            return Some(v.trim().trim_matches('"'));
        }
    }
    None
}

/// Loads a single-pass `.glsl` shader or `.glslp` preset referencing one pass.
pub fn load(root: &Path, name: &str) -> Result<LoadedShader, String> {
    if name.contains(['/', '\\', '\0']) || name.starts_with('.') {
        return Err(format!("{name}: invalid shader name"));
    }
    let path = root.join(DIR).join(name);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
    let is_preset = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("glslp"));
    if !is_preset {
        return Ok(LoadedShader {
            name: name.to_string(),
            source: text,
            linear: false,
        });
    }
    let passes = cfg_value(&text, "shaders").and_then(|v| v.parse::<u32>().ok());
    if passes != Some(1) {
        return Err(format!("{name}: only single-pass presets are supported"));
    }
    let shader = cfg_value(&text, "shader0").ok_or_else(|| format!("{name}: missing shader0"))?;
    if shader.contains("..") {
        return Err(format!("{name}: invalid shader0 path"));
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let source = std::fs::read_to_string(dir.join(shader)).map_err(|e| format!("{shader}: {e}"))?;
    Ok(LoadedShader {
        name: name.to_string(),
        source,
        linear: cfg_value(&text, "filter_linear0").is_some_and(|v| v.eq_ignore_ascii_case("true")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_loads_single_pass_shader_and_preset() {
        let dir = tempfile::tempdir().unwrap();
        let sdir = dir.path().join(DIR);
        std::fs::create_dir_all(&sdir).unwrap();
        std::fs::write(sdir.join("sharp.glsl"), "void main(){}").unwrap();
        std::fs::write(sdir.join("gba-color-old.glsl"), "void main(){}").unwrap();
        std::fs::write(
            sdir.join("sharp.glslp"),
            "shaders = \"1\"\nshader0 = \"sharp.glsl\"\nfilter_linear0 = \"true\"\n",
        )
        .unwrap();
        std::fs::write(
            sdir.join("multi.glslp"),
            "shaders = \"2\"\nshader0 = \"sharp.glsl\"\n",
        )
        .unwrap();
        std::fs::write(sdir.join("readme.txt"), "ignored").unwrap();

        let listed = list(dir.path());
        assert_eq!(
            listed,
            vec![
                "gba-color-old.glsl",
                "multi.glslp",
                "sharp.glsl",
                "sharp.glslp"
            ]
        );
        let supported = list_supported(dir.path());
        assert_eq!(supported, vec!["sharp.glsl", "sharp.glslp"]);
        let loaded = load(dir.path(), "sharp.glslp").unwrap();
        assert!(loaded.linear);
        assert_eq!(loaded.source, "void main(){}");
        assert!(load(dir.path(), "multi.glslp").is_err());
        assert!(load(dir.path(), "../secret.glsl").is_err());
    }
}
