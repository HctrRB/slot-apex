//! New Gamebit API routes for `slot.apex`:
//! - `GET/PUT  /api/apex-state`          -> read/update `Config/apex.state`
//! - `GET      /api/boot-videos`         -> list boot videos in `Boot/` (+ built-in default status)
//! - `POST     /api/boot-videos/<name>`  -> upload `.slotvid` / `.mp4` / `.webm` / `.gif`
//! - `DELETE   /api/boot-videos/<name>`  -> remove a user boot video
//! - `GET/PUT  /api/cheats/<plat>/<rom>` -> read/toggle per-game cheats or upload `.cht`
//! - `GET      /api/shaders`             -> list/upload custom `.glsl`/`.glslp` shaders
//! - `GET      /api/bgm`                 -> list/upload ambient shelf `.wav` tracks
//! - `GET/POST /api/retroachievements`   -> status + cached sets + save token safely
//! - `GET      /api/bios`                -> BIOS presence & size checklist
//! - `GET      /api/backup.zip`          -> sanitized backup ZIP (Saves + States + Config)

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;
use slot_store::{
    read_apex_state, write_apex_state, ApexState, BootVideoMode, BootVideoVolume, Language,
    LedMode, Platform, PowerProfile, RefreshMode, RewindBufferMb, RewindSpeed, RumbleLevel,
};

use super::{Reply, Request};

const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

fn valid_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && name.len() <= 200
}

fn read_body_bytes(req: Request, max: usize) -> Result<Vec<u8>, Reply> {
    req.body
        .read_all(max)
        .map_err(|e| Reply::error(413, &format!("body error: {e}")))
}

fn state_json(s: &ApexState) -> serde_json::Value {
    json!({
        "bootVideoMode": s.boot_video_mode.key(),
        "bootVideoFile": s.boot_video_file,
        "bootVideoVolume": s.boot_video_volume.key(),
        "refreshMode": s.refresh_mode.key(),
        "bfi120hz": s.bfi_120hz,
        "calibrationProfile": s.calibration_profile,
        "customShader": s.custom_shader,
        "sgbPalettes": s.sgb_palettes,
        "monoMode": s.mono_mode,
        "speakerEq": s.speaker_eq,
        "volumeBoost": s.volume_boost,
        "bgmEnabled": s.bgm_enabled,
        "bgmVolume": s.bgm_volume,
        "bgmShuffle": s.bgm_shuffle,
        "menuHaptics": s.menu_haptics,
        "rumbleLevel": s.rumble_level.key(),
        "powerProfile": s.power_profile.key(),
        "hardwareSleep": s.hardware_sleep,
        "sleepTimeoutMin": s.sleep_timeout_min,
        "quietUnusedUsb": s.quiet_unused_usb,
        "idleThrottle": s.idle_throttle,
        "rewindBufferMb": s.rewind_buffer.mb(),
        "rewindSpeed": s.rewind_speed.key(),
        "language": s.language.key(),
        "cleanTitles": s.clean_titles,
        "cartWear": s.cart_wear,
        "showHidden": s.show_hidden,
        "bluetoothEnabled": s.bluetooth_enabled,
        "showHud": s.show_hud,
        "ledMode": s.led_mode.key(),
        "autoSaveSram": s.auto_save_sram,
        "softPatch": s.soft_patch,
        "runAhead": s.run_ahead,
        "autoDimSec": s.auto_dim_sec,
        "rtcOffsetHours": s.rtc_offset_hours,
        "tiltButtons": s.tilt_buttons,
    })
}

pub fn apex_state(root: &Path, req: Request) -> Reply {
    if req.method == "GET" {
        return Reply::json(state_json(&read_apex_state(root)));
    }
    if req.method != "PUT" && req.method != "POST" {
        return Reply::error(405, "method not allowed");
    }
    let bytes = match read_body_bytes(req, 64 * 1024) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Reply::error(400, "invalid json");
    };
    let mut s = read_apex_state(root);
    if let Some(m) = v["bootVideoMode"].as_str().and_then(BootVideoMode::parse) {
        s.boot_video_mode = m;
    }
    if let Some(f) = v["bootVideoFile"].as_str() {
        if f == "default" || f == "random" || valid_filename(f) {
            s.boot_video_file = f.to_string();
        }
    }
    if let Some(vol) = v["bootVideoVolume"]
        .as_str()
        .and_then(BootVideoVolume::parse)
    {
        s.boot_video_volume = vol;
    }
    if let Some(r) = v["refreshMode"].as_str().and_then(RefreshMode::parse) {
        s.refresh_mode = r;
    }
    if let Some(b) = v["bfi120hz"].as_bool() {
        s.bfi_120hz = b;
    }
    if let Some(p) = v["calibrationProfile"].as_str() {
        if matches!(p, "neutral" | "warm" | "vivid" | "off") {
            s.calibration_profile = p.to_string();
        }
    }
    if let Some(sh) = v["customShader"].as_str() {
        if sh.is_empty() || valid_filename(sh) {
            s.custom_shader = sh.to_string();
        }
    }
    if let Some(b) = v["sgbPalettes"].as_bool() {
        s.sgb_palettes = b;
    }
    if let Some(m) = v["monoMode"].as_str() {
        if matches!(m, "auto" | "on" | "off") {
            s.mono_mode = m.to_string();
        }
    }
    if let Some(eq) = v["speakerEq"].as_str() {
        if matches!(eq, "flat" | "clarity" | "warm") {
            s.speaker_eq = eq.to_string();
        }
    }
    if let Some(b) = v["volumeBoost"].as_str() {
        if matches!(b, "0db" | "3db" | "6db") {
            s.volume_boost = b.to_string();
        }
    }
    if let Some(b) = v["bgmEnabled"].as_bool() {
        s.bgm_enabled = b;
    }
    if let Some(n) = v["bgmVolume"].as_u64() {
        s.bgm_volume = n.min(100) as u8;
    }
    if let Some(b) = v["bgmShuffle"].as_bool() {
        s.bgm_shuffle = b;
    }
    if let Some(b) = v["menuHaptics"].as_bool() {
        s.menu_haptics = b;
    }
    if let Some(r) = v["rumbleLevel"].as_str().and_then(RumbleLevel::parse) {
        s.rumble_level = r;
    }
    if let Some(p) = v["powerProfile"].as_str().and_then(PowerProfile::parse) {
        s.power_profile = p;
    }
    if let Some(b) = v["hardwareSleep"].as_bool() {
        s.hardware_sleep = b;
    }
    if let Some(n) = v["sleepTimeoutMin"].as_u64() {
        s.sleep_timeout_min = n.clamp(1, 480) as u16;
    }
    if let Some(b) = v["quietUnusedUsb"].as_bool() {
        s.quiet_unused_usb = b;
    }
    if let Some(b) = v["idleThrottle"].as_bool() {
        s.idle_throttle = b;
    }
    if let Some(n) = v["rewindBufferMb"].as_u64() {
        if let Some(buf) = RewindBufferMb::parse(&n.to_string()) {
            s.rewind_buffer = buf;
        }
    }
    if let Some(sp) = v["rewindSpeed"].as_str().and_then(RewindSpeed::parse) {
        s.rewind_speed = sp;
    }
    if let Some(lang) = v["language"].as_str().and_then(Language::parse) {
        s.language = lang;
    }
    if let Some(b) = v["cleanTitles"].as_bool() {
        s.clean_titles = b;
    }
    if let Some(b) = v["cartWear"].as_bool() {
        s.cart_wear = b;
    }
    if let Some(b) = v["showHidden"].as_bool() {
        s.show_hidden = b;
    }
    if let Some(b) = v["bluetoothEnabled"].as_bool() {
        s.bluetooth_enabled = b;
    }
    if let Some(b) = v["showHud"].as_bool() {
        s.show_hud = b;
    }
    if let Some(m) = v["ledMode"].as_str().and_then(LedMode::parse) {
        s.led_mode = m;
    }
    if let Some(b) = v["autoSaveSram"].as_bool() {
        s.auto_save_sram = b;
    }
    if let Some(b) = v["softPatch"].as_bool() {
        s.soft_patch = b;
    }
    if let Some(b) = v["runAhead"].as_bool() {
        s.run_ahead = b;
    }
    if let Some(n) = v["autoDimSec"].as_u64() {
        s.auto_dim_sec = if n == 0 { 0 } else { n.clamp(15, 600) as u16 };
    }
    if let Some(n) = v["rtcOffsetHours"].as_i64() {
        s.rtc_offset_hours = n.clamp(-12, 12) as i8;
    }
    if let Some(b) = v["tiltButtons"].as_bool() {
        s.tilt_buttons = b;
    }
    if let Err(e) = write_apex_state(root, &s) {
        return Reply::error(500, &format!("save failed: {e}"));
    }
    Reply::json(state_json(&s))
}

pub fn boot_videos(root: &Path, req: Request) -> Reply {
    let dir = root.join(crate::boot_video::BOOT_DIR);
    match req.method.as_str() {
        "GET" => {
            let files: Vec<serde_json::Value> = crate::boot_video::list_videos(root)
                .into_iter()
                .map(|name| {
                    let size = fs::metadata(dir.join(&name)).map_or(0, |m| m.len());
                    let is_native = name.to_ascii_lowercase().ends_with(".slotvid");
                    json!({ "name": name, "size": size, "native": is_native })
                })
                .collect();
            let s = read_apex_state(root);
            Reply::json(json!({
                "hasDefault": root.join(crate::boot_video::DEFAULT_VIDEO).is_file(),
                "hasFfmpeg": crate::boot_video::FfmpegPipe::find_ffmpeg(root).is_some(),
                "mode": s.boot_video_mode.key(),
                "selected": s.boot_video_file,
                "volume": s.boot_video_volume.key(),
                "videos": files,
            }))
        }
        "POST" | "PUT" => {
            let Some(name) = req.path.get(2).cloned() else {
                return Reply::error(400, "missing video filename");
            };
            if !valid_filename(&name) || !crate::boot_video::is_supported_ext(Path::new(&name)) {
                return Reply::error(400, "unsupported video filename");
            }
            let bytes = match read_body_bytes(req, MAX_UPLOAD_BYTES) {
                Ok(b) => b,
                Err(r) => return r,
            };
            if name.to_ascii_lowercase().ends_with(".slotvid")
                && crate::boot_video::Header::parse(&bytes).is_err()
            {
                return Reply::error(400, "invalid .slotvid container");
            }
            if let Err(e) = fs::create_dir_all(&dir) {
                return Reply::error(500, &format!("{e}"));
            }
            if let Err(e) = slot_store::atomic_write(&dir.join(&name), &bytes) {
                return Reply::error(500, &format!("{e}"));
            }
            Reply::json(json!({ "ok": true, "name": name, "size": bytes.len() }))
        }
        "DELETE" => {
            let Some(name) = req.path.get(2) else {
                return Reply::error(400, "missing video filename");
            };
            if !valid_filename(name) {
                return Reply::error(400, "invalid filename");
            }
            let target = dir.join(name);
            let _ = fs::remove_file(target);
            Reply::json(json!({ "ok": true }))
        }
        _ => Reply::error(405, "method not allowed"),
    }
}

pub fn shaders(root: &Path, req: Request) -> Reply {
    let dir = root.join(crate::shader_file::DIR);
    match req.method.as_str() {
        "GET" => Reply::json(json!({ "shaders": crate::shader_file::list(root) })),
        "POST" | "PUT" => {
            let Some(name) = req.path.get(2).cloned() else {
                return Reply::error(400, "missing shader filename");
            };
            let lower = name.to_ascii_lowercase();
            if !valid_filename(&name) || (!lower.ends_with(".glsl") && !lower.ends_with(".glslp")) {
                return Reply::error(400, "only .glsl and .glslp supported");
            }
            let bytes = match read_body_bytes(req, 2 * 1024 * 1024) {
                Ok(b) => b,
                Err(r) => return r,
            };
            let _ = fs::create_dir_all(&dir);
            if let Err(e) = slot_store::atomic_write(&dir.join(&name), &bytes) {
                return Reply::error(500, &format!("{e}"));
            }
            // Bump generation so running console notices newly uploaded shaders immediately.
            crate::shader_file::bump_generation();
            let _ = write_apex_state(root, &read_apex_state(root));
            Reply::json(json!({ "ok": true, "name": name }))
        }
        "DELETE" => {
            let Some(name) = req.path.get(2) else {
                return Reply::error(400, "missing shader filename");
            };
            if !valid_filename(name) {
                return Reply::error(400, "invalid filename");
            }
            let _ = fs::remove_file(dir.join(name));
            crate::shader_file::bump_generation();
            let _ = write_apex_state(root, &read_apex_state(root));
            Reply::json(json!({ "ok": true }))
        }
        _ => Reply::error(405, "method not allowed"),
    }
}

pub fn bgm(root: &Path, req: Request) -> Reply {
    let dir = root.join(crate::bgm::BGM_DIR);
    match req.method.as_str() {
        "GET" => {
            let tracks: Vec<serde_json::Value> = crate::bgm::list_tracks(root)
                .into_iter()
                .filter_map(|p| {
                    let name = p.file_name()?.to_str()?.to_string();
                    let size = fs::metadata(&p).map_or(0, |m| m.len());
                    Some(json!({ "name": name, "size": size }))
                })
                .collect();
            Reply::json(json!({ "tracks": tracks }))
        }
        "POST" | "PUT" => {
            let Some(name) = req.path.get(2).cloned() else {
                return Reply::error(400, "missing track filename");
            };
            if !valid_filename(&name) || !name.to_ascii_lowercase().ends_with(".wav") {
                return Reply::error(400, "only .wav PCM tracks supported");
            }
            let bytes = match read_body_bytes(req, MAX_UPLOAD_BYTES) {
                Ok(b) => b,
                Err(r) => return r,
            };
            let _ = fs::create_dir_all(&dir);
            if let Err(e) = slot_store::atomic_write(&dir.join(&name), &bytes) {
                return Reply::error(500, &format!("{e}"));
            }
            // Bump generation so running console reloads BGM tracks if enabled.
            let _ = write_apex_state(root, &read_apex_state(root));
            Reply::json(json!({ "ok": true, "name": name }))
        }
        "DELETE" => {
            let Some(name) = req.path.get(2) else {
                return Reply::error(400, "missing track filename");
            };
            if !valid_filename(name) {
                return Reply::error(400, "invalid filename");
            }
            let _ = fs::remove_file(dir.join(name));
            let _ = write_apex_state(root, &read_apex_state(root));
            Reply::json(json!({ "ok": true }))
        }
        _ => Reply::error(405, "method not allowed"),
    }
}

pub fn cheats(root: &Path, req: Request) -> Reply {
    let dir = root.join("Cheats");
    if req.path.len() == 2 && req.method == "GET" {
        let mut items = Vec::new();
        for p in [Platform::Gba, Platform::Gbc, Platform::Gb] {
            let pdir = dir.join(p.dir_name());
            if let Ok(rd) = fs::read_dir(&pdir) {
                for e in rd.flatten() {
                    let path = e.path();
                    if path
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("cht"))
                    {
                        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                            items.push(json!({
                                "platform": p.dir_name(),
                                "name": name,
                                "size": fs::metadata(&path).map_or(0, |m| m.len()),
                            }));
                        }
                    }
                }
            }
        }
        return Reply::json(json!({
            "hasPack": dir.join("Cheats.pack").is_file(),
            "files": items,
        }));
    }
    if req.path.len() == 3 && req.path[2] == "pack" && (req.method == "POST" || req.method == "PUT")
    {
        let bytes = match read_body_bytes(req, MAX_UPLOAD_BYTES) {
            Ok(b) => b,
            Err(r) => return r,
        };
        let _ = fs::create_dir_all(&dir);
        if let Err(e) = slot_store::atomic_write(&dir.join("Cheats.pack"), &bytes) {
            return Reply::error(500, &format!("{e}"));
        }
        return Reply::json(json!({ "ok": true, "size": bytes.len() }));
    }
    if req.path.len() == 4 {
        let Some(platform) = parse_platform(&req.path[2]).filter(|p| *p != Platform::Gbav) else {
            return Reply::error(400, "invalid platform");
        };
        let name = req.path[3].clone();
        if !valid_filename(&name) || !name.to_ascii_lowercase().ends_with(".cht") {
            return Reply::error(400, "filename must end with .cht");
        }
        let target: PathBuf = dir.join(platform.dir_name()).join(&name);
        match req.method.as_str() {
            "GET" => match fs::read_to_string(&target) {
                Ok(text) => return Reply::json(json!({ "name": name, "content": text })),
                Err(_) => return Reply::error(404, "not found"),
            },
            "POST" | "PUT" => {
                let bytes = match read_body_bytes(req, 1024 * 1024) {
                    Ok(b) => b,
                    Err(r) => return r,
                };
                if let Some(p) = target.parent() {
                    let _ = fs::create_dir_all(p);
                }
                if let Err(e) = slot_store::atomic_write(&target, &bytes) {
                    return Reply::error(500, &format!("{e}"));
                }
                return Reply::json(json!({ "ok": true, "name": name }));
            }
            "DELETE" => {
                let _ = fs::remove_file(&target);
                return Reply::json(json!({ "ok": true }));
            }
            _ => return Reply::error(405, "method not allowed"),
        }
    }
    Reply::error(404, "not found")
}

pub fn retroachievements(root: &Path, req: Request) -> Reply {
    match req.method.as_str() {
        "GET" => {
            let configured = slot_achievements::configured_username(root);
            let games = slot_achievements::list_cached_games(root);
            let sync_status = match slot_achievements::live_sync_status() {
                slot_achievements::SyncStatus::Disabled => "disabled",
                slot_achievements::SyncStatus::Syncing => "syncing",
                slot_achievements::SyncStatus::Ready => "ready",
                slot_achievements::SyncStatus::Offline => "offline",
                slot_achievements::SyncStatus::Attention => "attention",
            };
            Reply::json(json!({
                "configured": configured.is_some(),
                "enabled": configured.as_ref().is_some_and(|(_, en)| *en),
                "username": configured.map(|(u, _)| u).unwrap_or_default(),
                "syncStatus": sync_status,
                "syncProgress": slot_achievements::live_sync_progress(),
                "cachedGames": games,
            }))
        }
        "POST" | "PUT" => {
            let bytes = match read_body_bytes(req, 16 * 1024) {
                Ok(b) => b,
                Err(r) => return r,
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                return Reply::error(400, "invalid json");
            };
            let username = v["username"].as_str().unwrap_or("").trim();
            let password = v["password"].as_str().unwrap_or("");
            let token = v["token"].as_str().unwrap_or("").trim();
            let enabled = v["enabled"].as_bool().unwrap_or(true);
            let badges = v["badges"].as_bool().unwrap_or(true);
            let offline = v["offline"].as_bool().unwrap_or(false);

            if !password.is_empty() {
                if username.is_empty() {
                    return Reply::error(400, "username and password are required");
                }
                return match slot_achievements::login_with_password(
                    root, username, password, enabled, badges,
                ) {
                    Ok(res) => Reply::json(json!({
                        "ok": true,
                        "username": res.username,
                        "enabled": enabled,
                        "score": res.score,
                        "softcoreScore": res.softcore_score,
                    })),
                    Err(e) if e.contains("Cannot reach") => Reply::error(502, &e),
                    Err(e) => Reply::error(401, &e),
                };
            }
            if !token.is_empty() {
                if username.is_empty() {
                    return Reply::error(400, "username and token are required");
                }
                if offline {
                    return match slot_achievements::write_token_config(
                        root, username, token, enabled, badges,
                    ) {
                        Ok(()) => Reply::json(json!({
                            "ok": true,
                            "username": username,
                            "enabled": enabled,
                        })),
                        Err(e) => Reply::error(500, &e),
                    };
                }
                return match slot_achievements::verify_token_and_save(
                    root, username, token, enabled, badges,
                ) {
                    Ok(res) => Reply::json(json!({
                        "ok": true,
                        "username": res.username,
                        "enabled": enabled,
                        "score": res.score,
                        "softcoreScore": res.softcore_score,
                    })),
                    Err(e) if e.contains("Cannot reach") => Reply::error(502, &e),
                    Err(e) => Reply::error(401, &e),
                };
            }
            match slot_achievements::update_enabled(root, enabled, badges) {
                Ok(user) => Reply::json(json!({
                    "ok": true,
                    "username": user,
                    "enabled": enabled,
                })),
                Err(e) => Reply::error(400, &e),
            }
        }
        "DELETE" => match slot_achievements::clear_config(root) {
            Ok(()) => Reply::json(json!({ "ok": true })),
            Err(e) => Reply::error(500, &e),
        },
        _ => Reply::error(405, "method not allowed"),
    }
}

pub fn bios(root: &Path, req: Request) -> Reply {
    if req.method != "GET" {
        return Reply::error(405, "method not allowed");
    }
    Reply::json(crate::bios_check::check_all(root))
}

pub fn backup_zip(root: &Path, req: Request) -> Reply {
    if req.method != "GET" {
        return Reply::error(405, "method not allowed");
    }
    match crate::backup::build_backup_zip(root) {
        Ok(bytes) => Reply::download(bytes, "application/zip", "slot-apex-backup.zip"),
        Err(e) => Reply::error(500, &e),
    }
}

pub fn playtime(root: &Path, req: Request) -> Reply {
    if req.method != "GET" {
        return Reply::error(405, "method not allowed");
    }
    let log = crate::playtime::PlayLog::load(root);
    let entries: Vec<serde_json::Value> = log
        .ranked()
        .into_iter()
        .map(|e| {
            json!({
                "platform": e.platform,
                "stem": e.stem,
                "totalSecs": e.total_secs,
                "formatted": crate::playtime::format_duration(e.total_secs),
                "sessions": e.sessions,
                "lastPlayed": e.last_played,
            })
        })
        .collect();
    Reply::json(json!({ "games": entries }))
}

pub fn telemetry(req: Request) -> Reply {
    if req.method != "GET" {
        return Reply::error(405, "method not allowed");
    }
    let snap = slot_power::read_telemetry(Path::new("/sys"));
    Reply::json(json!({
        "tempC": snap.temp_c,
        "batteryPct": snap.battery_pct,
        "charging": snap.charging,
        "powerWatts": snap.power_watts,
    }))
}

pub(super) fn parse_platform(s: &str) -> Option<Platform> {
    match s.to_ascii_uppercase().as_str() {
        "GBA" => Some(Platform::Gba),
        "GBAV" => Some(Platform::Gbav),
        "GBC" => Some(Platform::Gbc),
        "GB" => Some(Platform::Gb),
        _ => None,
    }
}

pub fn hidden_games(root: &Path, req: Request) -> Reply {
    match req.method.as_str() {
        "GET" => Reply::json(json!({ "hidden": crate::hidden::load(root) })),
        "POST" | "PUT" => {
            let bytes = match read_body_bytes(req, 16 * 1024) {
                Ok(b) => b,
                Err(r) => return r,
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                return Reply::error(400, "invalid json");
            };
            let Some(platform) = v["platform"].as_str().and_then(parse_platform) else {
                return Reply::error(400, "invalid platform");
            };
            let Some(rom) = v["rom"].as_str().filter(|n| valid_filename(n)) else {
                return Reply::error(400, "invalid rom filename");
            };
            let now_hidden = crate::hidden::toggle(root, platform, rom);
            let _ = write_apex_state(root, &read_apex_state(root));
            Reply::json(json!({ "ok": true, "hidden": now_hidden }))
        }
        _ => Reply::error(405, "method not allowed"),
    }
}

pub fn save_backups(root: &Path, req: Request) -> Reply {
    match req.method.as_str() {
        "GET" => {
            let items: Vec<serde_json::Value> = crate::persist::list_sav_backups(root)
                .into_iter()
                .map(|(plat, stem, size)| {
                    json!({
                        "platform": plat.dir_name(),
                        "stem": stem,
                        "size": size,
                    })
                })
                .collect();
            Reply::json(json!({ "backups": items }))
        }
        "POST" => {
            let (Some(plat_s), Some(stem)) = (req.path.get(2), req.path.get(3)) else {
                return Reply::error(400, "missing platform or game stem");
            };
            let Some(plat) = parse_platform(plat_s) else {
                return Reply::error(400, "invalid platform");
            };
            if !valid_filename(stem) {
                return Reply::error(400, "invalid stem");
            }
            match crate::persist::restore_sav_backup(root, plat, stem) {
                Ok(true) => Reply::json(json!({ "ok": true, "restored": stem })),
                Ok(false) => Reply::error(404, "backup not found"),
                Err(e) => Reply::error(500, &format!("{e}")),
            }
        }
        _ => Reply::error(405, "method not allowed"),
    }
}

pub fn patches(root: &Path, req: Request) -> Reply {
    let base = root.join(crate::soft_patch::PATCHES_DIR);
    match req.method.as_str() {
        "GET" => {
            let mut items = Vec::new();
            for plat in Platform::ALL {
                let dir = base.join(plat.dir_name());
                let Ok(entries) = fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if p.extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case("ips") || e.eq_ignore_ascii_case("ups")
                    }) {
                        items.push(json!({
                            "platform": plat.dir_name(),
                            "name": name,
                            "size": entry.metadata().map_or(0, |m| m.len()),
                        }));
                    }
                }
            }
            Reply::json(json!({ "patches": items }))
        }
        "POST" | "PUT" => {
            let (Some(plat_s), Some(name)) = (req.path.get(2).cloned(), req.path.get(3).cloned())
            else {
                return Reply::error(400, "missing platform or filename");
            };
            let Some(plat) = parse_platform(&plat_s) else {
                return Reply::error(400, "invalid platform");
            };
            let ok_ext = name.to_ascii_lowercase().ends_with(".ips")
                || name.to_ascii_lowercase().ends_with(".ups");
            if !valid_filename(&name) || !ok_ext {
                return Reply::error(400, "expected .ips or .ups filename");
            }
            let bytes = match read_body_bytes(req, MAX_UPLOAD_BYTES) {
                Ok(b) => b,
                Err(r) => return r,
            };
            let dir = base.join(plat.dir_name());
            if let Err(e) = fs::create_dir_all(&dir) {
                return Reply::error(500, &format!("{e}"));
            }
            if let Err(e) = slot_store::atomic_write(&dir.join(&name), &bytes) {
                return Reply::error(500, &format!("{e}"));
            }
            Reply::json(
                json!({ "ok": true, "platform": plat.dir_name(), "name": name, "size": bytes.len() }),
            )
        }
        "DELETE" => {
            let (Some(plat_s), Some(name)) = (req.path.get(2), req.path.get(3)) else {
                return Reply::error(400, "missing platform or filename");
            };
            let Some(plat) = parse_platform(plat_s) else {
                return Reply::error(400, "invalid platform");
            };
            if !valid_filename(name) {
                return Reply::error(400, "invalid filename");
            }
            let _ = fs::remove_file(base.join(plat.dir_name()).join(name));
            Reply::json(json!({ "ok": true }))
        }
        _ => Reply::error(405, "method not allowed"),
    }
}

fn bt_snapshot_json(snap: &crate::bt::BtSnapshot) -> serde_json::Value {
    let devices: Vec<serde_json::Value> = snap
        .devices
        .iter()
        .map(|d| {
            json!({
                "mac": d.mac,
                "paired": d.paired,
                "connected": d.connected,
                "icon": d.icon,
                "kind": d.kind(),
                "name": d.name,
            })
        })
        .collect();
    json!({
        "powered": snap.powered,
        "busy": snap.busy,
        "error": snap.error,
        "activeAudioMac": snap.active_audio_mac,
        "activeAudioName": snap.active_audio_name,
        "devices": devices,
    })
}

pub fn bluetooth(root: &Path, req: Request) -> Reply {
    let svc = crate::bt::service(root);
    match req.method.as_str() {
        "GET" => Reply::json(bt_snapshot_json(&svc.snapshot())),
        "POST" | "PUT" => {
            let bytes = match read_body_bytes(req, 16 * 1024) {
                Ok(b) => b,
                Err(r) => return r,
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                return Reply::error(400, "invalid json");
            };
            let action = v["action"].as_str().unwrap_or("");
            let mac = v["mac"].as_str().unwrap_or("").trim().to_ascii_uppercase();
            match action {
                "on" => svc.power_on(),
                "off" => svc.power_off(),
                "refresh" => svc.refresh(),
                "scan" => {
                    let secs = v["secs"].as_u64().unwrap_or(8).clamp(3, 30) as u8;
                    svc.scan(secs);
                }
                "pair" => {
                    if let Err(e) = svc.pair(&mac) {
                        return Reply::error(400, &e);
                    }
                }
                "connect" => {
                    if let Err(e) = svc.connect(&mac) {
                        return Reply::error(400, &e);
                    }
                }
                "disconnect" => {
                    if let Err(e) = svc.disconnect(&mac) {
                        return Reply::error(400, &e);
                    }
                }
                "forget" => {
                    if let Err(e) = svc.forget(&mac) {
                        return Reply::error(400, &e);
                    }
                }
                _ => return Reply::error(400, "unknown bluetooth action"),
            }
            Reply::json(bt_snapshot_json(&svc.snapshot()))
        }
        _ => Reply::error(405, "method not allowed"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Body;
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    fn status_of(reply: Reply) -> u16 {
        match reply {
            Reply::Json(code, _) => code,
            Reply::Bytes(code, _, _) => code,
            Reply::Empty(code) => code,
            Reply::File(_) => 200,
            Reply::Headed(_, inner) => status_of(*inner),
        }
    }

    fn req(method: &str, path: &[&str], body: Vec<u8>) -> Request {
        Request {
            method: method.to_string(),
            path: path.iter().map(|s| s.to_string()).collect(),
            query: HashMap::new(),
            headers: HashMap::new(),
            body: Body::from_bytes(body),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    #[test]
    fn apex_api_roundtrips_state_bios_and_backup() {
        let dir = tempfile::tempdir().unwrap();
        let payload = br#"{"bootVideoMode":"shelf","language":"es","bfi120hz":true}"#.to_vec();
        let r = apex_state(dir.path(), req("PUT", &["api", "apex-state"], payload));
        assert_eq!(status_of(r), 200);
        let back = read_apex_state(dir.path());
        assert_eq!(back.language, Language::Spanish);
        assert!(back.bfi_120hz);

        let b = bios(dir.path(), req("GET", &["api", "bios"], Vec::new()));
        assert_eq!(status_of(b), 200);

        let z = backup_zip(dir.path(), req("GET", &["api", "backup.zip"], Vec::new()));
        assert_eq!(status_of(z), 200);
    }

    #[test]
    fn bluetooth_api_returns_status_and_rejects_bad_mac() {
        let dir = tempfile::tempdir().unwrap();
        let g = bluetooth(dir.path(), req("GET", &["api", "bluetooth"], Vec::new()));
        assert_eq!(status_of(g), 200);

        let bad = bluetooth(
            dir.path(),
            req(
                "POST",
                &["api", "bluetooth"],
                br#"{"action":"pair","mac":"bad;id"}"#.to_vec(),
            ),
        );
        assert_eq!(status_of(bad), 400);

        let unk = bluetooth(
            dir.path(),
            req(
                "POST",
                &["api", "bluetooth"],
                br#"{"action":"nope"}"#.to_vec(),
            ),
        );
        assert_eq!(status_of(unk), 400);
    }

    #[test]
    fn hidden_games_api_toggles_and_lists_entries() {
        let dir = tempfile::tempdir().unwrap();
        let post = hidden_games(
            dir.path(),
            req(
                "POST",
                &["api", "hidden"],
                br#"{"platform":"GBA","rom":"Secret.gba"}"#.to_vec(),
            ),
        );
        assert_eq!(status_of(post), 200);
        assert!(crate::hidden::load(dir.path()).contains("Games/GBA/Secret.gba"));

        let post2 = hidden_games(
            dir.path(),
            req(
                "POST",
                &["api", "hidden"],
                br#"{"platform":"GBA","rom":"Secret.gba"}"#.to_vec(),
            ),
        );
        assert_eq!(status_of(post2), 200);
        assert!(crate::hidden::load(dir.path()).is_empty());
    }
}
