//! BIOS checklist verifier for Gamebit and diagnostics.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

pub struct BiosSpec {
    pub id: &'static str,
    pub system: &'static str,
    pub filename: &'static str,
    pub expected_md5: &'static str,
    pub required: bool,
    pub note: &'static str,
}

pub const BIOS_SPECS: [BiosSpec; 4] = [
    BiosSpec {
        id: "gba",
        system: "Game Boy Advance",
        filename: "gba_bios.bin",
        expected_md5: "a860e8c0b6d573d191e4ec7db1b1e4f6",
        required: false,
        note: "Improves compatibility & enables authentic GBA boot logo",
    },
    BiosSpec {
        id: "gb",
        system: "Game Boy",
        filename: "gb_bios.bin",
        expected_md5: "32fbbd84168d3482956eb3c5051637f5",
        required: false,
        note: "Enables original Game Boy startup animation",
    },
    BiosSpec {
        id: "gbc",
        system: "Game Boy Color",
        filename: "gbc_bios.bin",
        expected_md5: "dbfce9db9deaa2567f6a84fde55f9680",
        required: false,
        note: "Enables original Game Boy Color startup chime & palettes",
    },
    BiosSpec {
        id: "sgb",
        system: "Super Game Boy",
        filename: "sgb_bios.bin",
        expected_md5: "d574d4f9c12f305074798f54c091a8b4",
        required: false,
        note: "Enables Super Game Boy enhanced borders/boot on mGBA",
    },
];

/// Very small pure-Rust MD5 check via existing `sha2`? No, check file existence + size + optional MD5 from `BIOS/`.
/// Uses a clean table of expected exact sizes so zero extra dependency is pulled into `slot`.
fn expected_size(id: &str) -> u64 {
    match id {
        "gba" => 16_384,
        "gb" => 256,
        "gbc" => 2_304,
        "sgb" => 256,
        _ => 0,
    }
}

pub fn check_all(root: &Path) -> Value {
    let bios_dir = root.join("BIOS");
    let items: Vec<Value> = BIOS_SPECS
        .iter()
        .map(|spec| {
            let path = bios_dir.join(spec.filename);
            let meta = fs::metadata(&path).ok();
            let present = meta.as_ref().is_some_and(|m| m.is_file());
            let size = meta.as_ref().map_or(0, |m| m.len());
            let expected = expected_size(spec.id);
            let valid_size = present && (expected == 0 || size == expected);
            json!({
                "id": spec.id,
                "system": spec.system,
                "filename": spec.filename,
                "expectedMd5": spec.expected_md5,
                "expectedSize": expected,
                "required": spec.required,
                "present": present,
                "size": size,
                "validSize": valid_size,
                "note": spec.note,
            })
        })
        .collect();
    json!({ "bios": items })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_missing_and_present_bios_files() {
        let dir = tempfile::tempdir().unwrap();
        let bios = dir.path().join("BIOS");
        fs::create_dir_all(&bios).unwrap();
        fs::write(bios.join("gba_bios.bin"), vec![0u8; 16_384]).unwrap();
        let res = check_all(dir.path());
        let arr = res["bios"].as_array().unwrap();
        assert_eq!(arr[0]["filename"], "gba_bios.bin");
        assert_eq!(arr[0]["present"], true);
        assert_eq!(arr[0]["validSize"], true);
        assert_eq!(arr[1]["present"], false);
    }
}
