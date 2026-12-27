//! Pure-Rust in-memory ROM soft-patching (`.ips` and `.ups`) with mtime/size-keyed SD cache.
//!
//! Users drop patches into `Patches/<GBA|GBC|GB>/<rom_stem>.ips` (or `.ups`) and `slot.apex`
//! caches the patched image under `Cache/Patched/<GBA|GBC|GB>/<rom_file>` without ever altering
//! the clean original ROM in `Games/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use slot_store::{atomic_write, Platform};

pub const PATCHES_DIR: &str = "Patches";
const CACHE_SUBDIR: &str = "Cache/Patched";
const MAX_ROM_LEN: usize = 64 * 1024 * 1024;

fn file_sig(path: &Path) -> Option<(u64, u128)> {
    let m = fs::metadata(path).ok()?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some((m.len(), mtime))
}

/// Finds an optional `.ips` or `.ups` patch matching `(platform, stem)`.
pub fn find_patch(root: &Path, platform: Platform, stem: &str) -> Option<PathBuf> {
    let dir = root.join(PATCHES_DIR).join(platform.dir_name());
    for ext in ["ips", "IPS", "ups", "UPS"] {
        let p = dir.join(format!("{stem}.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Resolves the ROM path to load: returns a cached patched ROM if a matching `.ips`/`.ups` exists,
/// or returns `rom` untouched if no patch exists or patching fails.
pub fn resolve_patched_rom(root: &Path, platform: Platform, stem: &str, rom: &Path) -> PathBuf {
    let Some(patch_path) = find_patch(root, platform, stem) else {
        return rom.to_path_buf();
    };
    let (Some(rom_sig), Some(patch_sig)) = (file_sig(rom), file_sig(&patch_path)) else {
        return rom.to_path_buf();
    };
    let Some(file_name) = rom.file_name() else {
        return rom.to_path_buf();
    };
    let cache_dir = root.join(CACHE_SUBDIR).join(platform.dir_name());
    let out_rom = cache_dir.join(file_name);
    let meta_file = cache_dir.join(format!("{stem}.patchmeta"));
    let expected_meta = format!(
        "rom={}:{}\npatch={}:{}\n",
        rom_sig.0, rom_sig.1, patch_sig.0, patch_sig.1
    );

    if out_rom.is_file()
        && fs::read_to_string(&meta_file)
            .ok()
            .is_some_and(|m| m == expected_meta)
    {
        return out_rom;
    }

    let (Ok(base), Ok(patch)) = (fs::read(rom), fs::read(&patch_path)) else {
        return rom.to_path_buf();
    };
    let is_ups = patch_path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ups"));
    let patched = if is_ups {
        apply_ups(&base, &patch)
    } else {
        apply_ips(&base, &patch)
    };
    match patched {
        Ok(bytes) => {
            if fs::create_dir_all(&cache_dir).is_ok()
                && atomic_write(&out_rom, &bytes).is_ok()
                && atomic_write(&meta_file, expected_meta.as_bytes()).is_ok()
            {
                eprintln!(
                    "slot: soft-patch: applied {} -> {}",
                    patch_path.display(),
                    out_rom.display()
                );
                out_rom
            } else {
                rom.to_path_buf()
            }
        }
        Err(e) => {
            eprintln!("slot: soft-patch: {}: {e}", patch_path.display());
            rom.to_path_buf()
        }
    }
}

/// Standard IPS (`PATCH` ... `EOF`, 24-bit offsets, normal & RLE hunks, optional 3-byte truncate).
pub fn apply_ips(base: &[u8], patch: &[u8]) -> Result<Vec<u8>, String> {
    if patch.len() < 8 || &patch[..5] != b"PATCH" {
        return Err("invalid IPS header".into());
    }
    let mut out = base.to_vec();
    let mut pos = 5usize;
    while pos + 3 <= patch.len() {
        if &patch[pos..pos + 3] == b"EOF" {
            pos += 3;
            if pos + 3 == patch.len() {
                let trunc = ((patch[pos] as usize) << 16)
                    | ((patch[pos + 1] as usize) << 8)
                    | (patch[pos + 2] as usize);
                if trunc <= MAX_ROM_LEN {
                    out.resize(trunc, 0);
                }
            }
            return Ok(out);
        }
        if pos + 5 > patch.len() {
            return Err("truncated IPS record".into());
        }
        let offset = ((patch[pos] as usize) << 16)
            | ((patch[pos + 1] as usize) << 8)
            | (patch[pos + 2] as usize);
        let size = ((patch[pos + 3] as usize) << 8) | (patch[pos + 4] as usize);
        pos += 5;

        if size == 0 {
            if pos + 3 > patch.len() {
                return Err("truncated IPS RLE record".into());
            }
            let rle_len = ((patch[pos] as usize) << 8) | (patch[pos + 1] as usize);
            let val = patch[pos + 2];
            pos += 3;
            let end = offset.saturating_add(rle_len);
            if end > MAX_ROM_LEN {
                return Err("IPS RLE exceeds 64 MB cap".into());
            }
            if out.len() < end {
                out.resize(end, 0);
            }
            out[offset..end].fill(val);
        } else {
            if pos + size > patch.len() {
                return Err("truncated IPS data payload".into());
            }
            let end = offset.saturating_add(size);
            if end > MAX_ROM_LEN {
                return Err("IPS record exceeds 64 MB cap".into());
            }
            if out.len() < end {
                out.resize(end, 0);
            }
            out[offset..end].copy_from_slice(&patch[pos..pos + size]);
            pos += size;
        }
    }
    Err("missing IPS EOF marker".into())
}

fn read_ups_varint(data: &[u8], pos: &mut usize) -> Result<usize, String> {
    let mut result = 0usize;
    let mut shift = 0u32;
    loop {
        if *pos >= data.len() || shift > 56 {
            return Err("invalid UPS varint".into());
        }
        let b = data[*pos];
        *pos += 1;
        if b & 0x80 != 0 {
            result = result.saturating_add(((b & 0x7F) as usize) << shift);
            return Ok(result);
        }
        result = result.saturating_add((((b & 0x7F) as usize) | 0x80) << shift);
        shift += 7;
    }
}

/// Standard UPS (`UPS1` + source/target varints + XOR delta blocks + 12-byte CRC32 footer).
pub fn apply_ups(base: &[u8], patch: &[u8]) -> Result<Vec<u8>, String> {
    if patch.len() < 16 || &patch[..4] != b"UPS1" {
        return Err("invalid UPS header".into());
    }
    let body_end = patch.len() - 12;
    let mut pos = 4usize;
    let _src_len = read_ups_varint(patch, &mut pos)?;
    let dst_len = read_ups_varint(patch, &mut pos)?;
    if dst_len > MAX_ROM_LEN {
        return Err("UPS target exceeds 64 MB cap".into());
    }
    let mut out = vec![0u8; dst_len];
    let copy_len = base.len().min(dst_len);
    out[..copy_len].copy_from_slice(&base[..copy_len]);

    let mut rom_off = 0usize;
    while pos < body_end {
        let skip = read_ups_varint(patch, &mut pos)?;
        rom_off = rom_off.saturating_add(skip);
        while pos < body_end {
            let xor = patch[pos];
            pos += 1;
            if rom_off < out.len() {
                out[rom_off] ^= xor;
            }
            rom_off += 1;
            if xor == 0 {
                break;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_ips_normal_and_rle_and_caches_result() {
        let dir = tempfile::tempdir().unwrap();
        let rom_dir = dir.path().join("Games/GBA");
        let patch_dir = dir.path().join("Patches/GBA");
        fs::create_dir_all(&rom_dir).unwrap();
        fs::create_dir_all(&patch_dir).unwrap();

        let rom_path = rom_dir.join("TestGame.gba");
        fs::write(&rom_path, b"HELLO_WORLD_0000").unwrap();

        // IPS: write "APEX!" at offset 6, RLE 4x '!' at offset 12, EOF
        let mut ips = Vec::new();
        ips.extend_from_slice(b"PATCH");
        ips.extend_from_slice(&[0x00, 0x00, 0x06, 0x00, 0x05]);
        ips.extend_from_slice(b"APEX_");
        ips.extend_from_slice(&[0x00, 0x00, 0x0C, 0x00, 0x00, 0x00, 0x04, b'!']);
        ips.extend_from_slice(b"EOF");
        fs::write(patch_dir.join("TestGame.ips"), &ips).unwrap();

        let resolved = resolve_patched_rom(dir.path(), Platform::Gba, "TestGame", &rom_path);
        assert_ne!(resolved, rom_path);
        assert_eq!(fs::read(&resolved).unwrap(), b"HELLO_APEX__!!!!");
        // Original ROM stays completely untouched
        assert_eq!(fs::read(&rom_path).unwrap(), b"HELLO_WORLD_0000");

        // Second call hits cache cleanly
        let resolved2 = resolve_patched_rom(dir.path(), Platform::Gba, "TestGame", &rom_path);
        assert_eq!(resolved, resolved2);
    }
}
