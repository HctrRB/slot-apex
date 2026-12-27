//! Comprehensive end-to-end simulation against a real mounted Anbernic RG SP SD2 card.
//!
//! Runs when `SLOT_SD_SIM_ROOT` is set (e.g. `SLOT_SD_SIM_ROOT=/sd cargo test -p slot --test sd_simulation -- --nocapture`),
//! keeping the real SD strictly read-only by building writable temp overlays for any test that mutates state.

use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use slot::app::App;
use slot::audio::{AudioDsp, MonoMode, SpeakerEq, VolumeBoost};
use slot::boot_video::{fit_video_rect, open_boot_video, BootDecoder};
use slot::cheats;
use slot::clean_title::clean_title;
use slot::pacing::{FrameClock, FramePacer};
use slot::rewind::Rewind;
use slot::server::{route, Body, Reply, Request};
use slot_achievements::{
    list_cached_games, load_game_progress_for_rom, write_token_config, Service,
};
use slot_input::{Action, Btn};
use slot_retro::MockCore;
use slot_store::{
    read_apex_state, read_selected_cores, read_slot_state, scan, BootVideoMode, Language, Platform,
    RewindBufferMb,
};
use slot_ui::i18n::tr;
use slot_ui::QuickRow;

fn sd_root() -> Option<PathBuf> {
    let val = std::env::var_os("SLOT_SD_SIM_ROOT")?;
    let path = PathBuf::from(val);
    if path.is_dir() {
        Some(path)
    } else {
        eprintln!(
            "SLOT_SD_SIM_ROOT={} is not a directory, skipping",
            path.display()
        );
        None
    }
}

/// Creates a writable temporary SD root that symlinks read-only content folders from `sd`
/// and copies `Config/` so tests never mutate the real SD card.
fn overlay_root(sd: &Path) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("temp overlay dir");
    #[cfg(unix)]
    for folder in [
        "Games",
        "Cheats",
        "BIOS",
        "Labels",
        "States",
        "System",
        "Bezels",
        "Overlays",
        "Wallpapers",
        "Guides",
        "Screenshots",
    ] {
        let src = sd.join(folder);
        if src.exists() {
            std::os::unix::fs::symlink(&src, tmp.path().join(folder))
                .expect("symlink read-only SD folder");
        }
    }
    // Keep Saves writable in the overlay so RA cache/unlock tests never touch /sd.
    fs::create_dir_all(tmp.path().join("Saves")).expect("overlay Saves dir");
    let cfg_dst = tmp.path().join("Config");
    fs::create_dir_all(&cfg_dst).expect("overlay Config dir");
    let cfg_src = sd.join("Config");
    if cfg_src.is_dir() {
        for entry in fs::read_dir(&cfg_src).expect("read Config").flatten() {
            let p = entry.path();
            if p.is_file() {
                fs::copy(&p, cfg_dst.join(entry.file_name())).expect("copy Config file");
            }
        }
    }
    for d in ["Boot", "Shaders", "Music/BGM"] {
        fs::create_dir_all(tmp.path().join(d)).expect("overlay extra dir");
    }
    tmp
}

fn api_req(method: &str, path: &[&str], body: Vec<u8>) -> Request {
    Request {
        method: method.to_string(),
        path: path.iter().map(|s| s.to_string()).collect(),
        query: HashMap::new(),
        headers: HashMap::new(),
        body: Body::from_bytes(body),
        stop: Arc::new(AtomicBool::new(false)),
    }
}

fn reply_json(reply: Reply) -> (u16, String) {
    match reply {
        Reply::Json(code, json) => (code, json),
        Reply::Headed(_, inner) => reply_json(*inner),
        other => panic!("expected Json reply, got status {}", status_of(other)),
    }
}

fn reply_bytes(reply: Reply) -> (u16, Vec<u8>) {
    match reply {
        Reply::Bytes(code, _, bytes) => (code, bytes),
        Reply::Headed(_, inner) => reply_bytes(*inner),
        other => panic!("expected Bytes reply, got status {}", status_of(other)),
    }
}

fn status_of(reply: Reply) -> u16 {
    match reply {
        Reply::Json(c, _) => c,
        Reply::Bytes(c, _, _) => c,
        Reply::Empty(c) => c,
        Reply::File(_) => 200,
        Reply::Headed(_, inner) => status_of(*inner),
    }
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Checks whether a GBA cheat code string matches the formats parsed by `armgba` (`cheatsAdd`).
fn valid_gba_code(code: &str) -> bool {
    let tokens: Vec<&str> = code
        .split(['+', ' ', '\t', '\r', '\n'])
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return false;
    }
    // Single VBA colon form: XXXXXXXX:YYYY / XXXXXXXX:YY / XXXXXXXX:ZZZZZZZZ
    if tokens.iter().all(|t| {
        t.split_once(':')
            .is_some_and(|(a, v)| is_hex(a) && is_hex(v))
    }) {
        return true;
    }
    // Pairs of hex words: CodeBreaker (8+4) or GameShark/Action Replay (8+8)
    tokens.chunks(2).all(|chunk| match chunk {
        [a, v] => is_hex(a) && is_hex(v) && a.len() == 8 && (v.len() == 4 || v.len() == 8),
        _ => false,
    })
}

/// Checks whether a GB/GBC cheat code string matches Gambatte (`setGameGenie` / `setGameShark`).
fn valid_gb_code(code: &str) -> bool {
    let parts: Vec<&str> = code
        .split(['+', ';', ' ', '\t', '\r', '\n'])
        .filter(|t| !t.is_empty())
        .collect();
    if parts.is_empty() {
        return false;
    }
    parts.iter().all(|part| {
        if part.contains('-') {
            // Game Genie: XXX-XXX or XXX-XXX-XXX
            let segs: Vec<&str> = part.split('-').collect();
            (segs.len() == 2 || segs.len() == 3) && segs.iter().all(|s| s.len() == 3 && is_hex(s))
        } else {
            // GameShark: 8 hex digits (01XXYYZZ)
            part.len() == 8 && is_hex(part)
        }
    })
}

#[test]
fn sim_config_and_states() {
    let Some(sd) = sd_root() else { return };
    let slot_state = read_slot_state(&sd);
    let apex_state = read_apex_state(&sd);
    eprintln!(
        "[SIM] slot.state: cart={:?} platform={:?} high_refresh={} rewind={} gb_core={:?} wifi_off={}",
        slot_state.cart,
        slot_state.cart_platform,
        slot_state.high_refresh,
        slot_state.rewind,
        slot_state.gb_core,
        slot_state.wifi_off
    );
    eprintln!(
        "[SIM] apex.state: lang={:?} boot_video={:?} refresh={:?} hw_sleep={} quiet_usb={} rewind_buf={:?}",
        apex_state.language,
        apex_state.boot_video_mode,
        apex_state.refresh_mode,
        apex_state.hardware_sleep,
        apex_state.quiet_unused_usb,
        apex_state.rewind_buffer
    );
    assert!(slot_state.high_refresh, "high_refresh should be enabled");
    assert!(slot_state.rewind, "rewind should be enabled");
    assert_eq!(apex_state.language, Language::Spanish);
    assert_eq!(apex_state.boot_video_mode, BootVideoMode::Always);
    assert!(apex_state.hardware_sleep);
    assert!(apex_state.quiet_unused_usb);
    assert_eq!(apex_state.rewind_buffer, RewindBufferMb::Mb32);
}

#[test]
fn sim_boot_video_full_playback() {
    let Some(sd) = sd_root() else { return };
    let apex = read_apex_state(&sd);
    let (path, mut decoder) =
        open_boot_video(&sd, &apex.boot_video_file, 123).expect("boot video must open from SD");
    eprintln!("[SIM] boot video selected: {}", path.display());
    assert_eq!(fit_video_rect(720, 480, 720, 480), (0, 0, 720, 480));

    let BootDecoder::SlotVid(ref mut vid) = decoder else {
        panic!("expected native SLVD v1 boot video on SD");
    };
    assert_eq!(vid.header.width, 720);
    assert_eq!(vid.header.height, 480);
    assert_eq!(vid.header.fps_num, 60);

    let mut frame_buf = Vec::new();
    let mut frames = 0usize;
    let mut non_black = 0usize;
    while vid.next_frame_rgba(&mut frame_buf).expect("decode frame") {
        assert_eq!(frame_buf.len(), 720 * 480 * 4);
        if frames == 0 || frames == 60 || frames == 120 {
            let lit = frame_buf
                .chunks_exact(4)
                .any(|p| p[0] > 10 || p[1] > 10 || p[2] > 10);
            if lit {
                non_black += 1;
            }
        }
        frames += 1;
    }
    let audio = vid.read_audio_48k_stereo(100).expect("decode boot audio");
    let has_signal = audio.iter().any(|&s| s.abs() > 100);
    eprintln!(
        "[SIM] boot video decoded: {frames} frames, non_black_samples={non_black}/3, audio_samples={}",
        audio.len()
    );
    assert!(frames >= 100, "expected full animation, got {frames}");
    assert!(non_black >= 2, "boot video frames looked blank");
    assert!(has_signal, "boot video audio track was silent");
}

#[test]
fn sim_library_scan_and_shelf() {
    let Some(sd) = sd_root() else { return };
    let ov = overlay_root(&sd);
    let lib = scan(ov.path()).expect("scan real SD library");
    let gba = lib.iter().filter(|c| c.platform == Platform::Gba).count();
    let gbc = lib.iter().filter(|c| c.platform == Platform::Gbc).count();
    eprintln!(
        "[SIM] scanned SD library: {} total ({gba} GBA, {gbc} GBC)",
        lib.len()
    );
    assert_eq!(lib.len(), 93, "expected all 93 ROMs on SD");
    assert_eq!(gba, 86);
    assert_eq!(gbc, 7);

    for cart in &lib {
        let cleaned = clean_title(&cart.stem);
        assert!(
            !cleaned.trim().is_empty(),
            "empty clean_title for {}",
            cart.stem
        );
    }

    let cores = read_selected_cores(ov.path());
    eprintln!("[SIM] selected_core.txt entries: {:?}", cores);
    assert!(!cores.is_empty());

    let app = App::boot(ov.path());
    assert!(
        app.root().is_some(),
        "App::boot must succeed against SD overlay"
    );
}

#[test]
fn sim_all_93_games_cheats_and_formats() {
    let Some(sd) = sd_root() else { return };
    let lib = scan(&sd).expect("scan SD");
    let mut with_cheats = 0usize;
    let mut total_cheats = 0usize;
    let mut invalid: Vec<String> = Vec::new();
    let mut by_stem: HashMap<String, usize> = HashMap::new();

    for cart in &lib {
        let list = cheats::load(&sd, cart.platform, &cart.stem, &cart.rom);
        by_stem.insert(cart.stem.clone(), list.len());
        if !list.is_empty() {
            with_cheats += 1;
            total_cheats += list.len();
            for c in &list {
                let ok = match cart.platform {
                    Platform::Gba | Platform::Gbav => valid_gba_code(&c.code),
                    Platform::Gb | Platform::Gbc => valid_gb_code(&c.code),
                };
                if !ok {
                    invalid.push(format!(
                        "{}/{}: '{}' -> {}",
                        cart.platform.dir_name(),
                        cart.stem,
                        c.name,
                        c.code
                    ));
                }
            }
        }
    }

    eprintln!(
        "[SIM] cheats loaded: {with_cheats}/{} games, {total_cheats} total cheat entries, {} format warnings",
        lib.len(),
        invalid.len()
    );
    if !invalid.is_empty() {
        for item in invalid.iter().take(25) {
            eprintln!("  [WARN] {item}");
        }
    }

    assert!(
        with_cheats >= 78,
        "expected >= 78 games with cheats, got {with_cheats}"
    );
    assert_eq!(by_stem.get("Pokémon Unbound").copied(), Some(8));
    assert!(by_stem.get("Pokemon Esmeralda [E]").copied().unwrap_or(0) >= 50);
    assert!(
        by_stem
            .get("Zelda - The Minish Cap [E]")
            .copied()
            .unwrap_or(0)
            > 0
    );
    assert!(by_stem.get("Metroid Fusion [E]").copied().unwrap_or(0) > 0);

    // Every single GBC game on the SD must have cheats.
    for cart in lib.iter().filter(|c| c.platform == Platform::Gbc) {
        let n = by_stem.get(&cart.stem).copied().unwrap_or(0);
        eprintln!("[SIM] GBC cheat check: {} -> {n} cheats", cart.stem);
        assert!(n > 0, "expected cheats for GBC game {}", cart.stem);
    }
}

#[test]
fn sim_in_game_menu_cheats_and_achievements() {
    let Some(sd) = sd_root() else { return };
    let ov = overlay_root(&sd);
    let lib = scan(ov.path()).expect("scan SD");

    let scenarios = [
        ("Pokémon Unbound", true),
        ("Pokemon Cristal [E][GBC]", true),
        ("FIFA 06 [E]", false),
    ];

    for (stem, expect_cheats) in scenarios {
        let cart = lib
            .iter()
            .find(|c| c.stem == stem)
            .unwrap_or_else(|| panic!("missing ROM {stem} on SD"));
        let loaded = cheats::load(ov.path(), cart.platform, &cart.stem, &cart.rom);
        assert_eq!(
            !loaded.is_empty(),
            expect_cheats,
            "unexpected cheat availability for {stem}"
        );

        let mut app = App::boot(ov.path());
        app.set_cheats(loaded);
        // Simulate opening in-game menu directly (mirrors playing() test harness).
        app.set_achievement_rows(vec![
            ("SimUser".into(), "Ready".into()),
            ("First Badge".into(), "OK · 10p".into()),
            ("Champion".into(), "50p".into()),
        ]);
        let hidden = app.in_game_hidden();
        assert!(!hidden.contains(&QuickRow::Cheats));
        assert!(!hidden.contains(&QuickRow::Achievements));

        // Verify cheat list naming & empty fallback
        if expect_cheats {
            let names = app.cheat_names();
            assert!(!names.is_empty());
            assert_ne!(names[0], "No cheats for this game");
            // Toggle via cheats::disable_all
            let mut copy = cheats::load(ov.path(), cart.platform, &cart.stem, &cart.rom);
            copy[0].on = true;
            cheats::save(ov.path(), cart.platform, &cart.stem, &copy);
            let reloaded = cheats::load(ov.path(), cart.platform, &cart.stem, &cart.rom);
            assert!(reloaded[0].on, "cheat toggle must persist for {stem}");
            assert_eq!(cheats::disable_all(&mut copy), 1);
            cheats::save(ov.path(), cart.platform, &cart.stem, &copy);
            let cleared = cheats::load(ov.path(), cart.platform, &cart.stem, &cart.rom);
            assert!(cleared.iter().all(|c| !c.on));
        } else {
            let names = app.cheat_names();
            assert!(
                names == vec!["No cheats for this game"]
                    || names == vec!["Sin trucos para este juego"],
                "unexpected empty cheat label: {names:?}"
            );
        }
        let _ = (Action::GbaDown(Btn::B), Action::QuickMenu);
        eprintln!("[SIM] menu scenario OK: {stem} (expect_cheats={expect_cheats})");
    }
}

#[test]
fn sim_ra_and_rewind_coexistence() {
    let Some(sd) = sd_root() else { return };
    let ov = overlay_root(&sd);
    let rom = ov.path().join("Games/GBA/Pokémon Unbound.gba");
    assert!(rom.is_file());

    // Configure RA inside temp overlay (never touching real SD).
    let user = "SimTester";
    write_token_config(ov.path(), user, "sim-token", true, true).expect("write RA config");
    let account_hash = "20789de79b30051874f16b5095af933d"; // md5("simtester")
    let adir = ov
        .path()
        .join("Saves/RetroAchievements")
        .join(&account_hash);
    fs::create_dir_all(&adir).expect("create RA account dir");

    // Populate matching library.json fingerprint + cached game definition + 1 unlock.
    let meta = fs::metadata(&rom).expect("rom meta");
    let modified_ns = meta
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let fake_hash = "deadbeef01234567";
    let library_json = serde_json::json!({
        rom.to_string_lossy().to_string(): {
            "size": meta.len(),
            "modified_ns": modified_ns,
            "hash": fake_hash,
            "checked_at": 1_700_000_000u64,
            "badge_version": 2
        }
    });
    fs::write(
        adir.join("library.json"),
        serde_json::to_vec(&library_json).unwrap(),
    )
    .unwrap();
    let game_json = serde_json::json!({
        "ID": 99999,
        "ConsoleID": 5,
        "Title": "Pokemon Unbound",
        "RichPresencePatch": "",
        "Achievements": [
            {"ID": 1, "Title": "First Step", "Description": "Start", "Points": 5, "Flags": 3, "BadgeName": "1", "MemAddr": "0=0"},
            {"ID": 2, "Title": "Badge One", "Description": "Win", "Points": 10, "Flags": 3, "BadgeName": "2", "MemAddr": "0=0"}
        ]
    });
    fs::write(
        adir.join(format!("{fake_hash}.json")),
        serde_json::to_vec(&game_json).unwrap(),
    )
    .unwrap();
    let unlocks_json = serde_json::json!({
        "1": {"id": 1, "hash": fake_hash, "earned_at": 1_700_000_000u64, "synced": true}
    });
    fs::write(
        adir.join("unlocks.json"),
        serde_json::to_vec(&unlocks_json).unwrap(),
    )
    .unwrap();

    // Verify viewer finds the cached game right in <account>/<hash>.json (fixed path).
    let prog = load_game_progress_for_rom(ov.path(), &rom).expect("RA progress for real ROM");
    assert_eq!(prog.earned_count, 1);
    assert_eq!(prog.total_count, 2);
    assert_eq!(prog.earned_points, 5);
    assert_eq!(list_cached_games(ov.path()).len(), 1);

    // Verify softcore RA wrapper coexists with 32 MB Rewind buffer.
    let ra = Service::start(ov.path().to_path_buf());
    let mut core = ra.wrap(Box::new(MockCore::new()));
    let mut rewind = Rewind::new(RewindBufferMb::Mb32.bytes());
    core.run_frame(slot_retro::ButtonMask(0));
    let s0 = core.serialize().unwrap();
    rewind.push(&s0);
    core.run_frame(slot_retro::ButtonMask(1));
    let popped = rewind.pop().unwrap();
    core.unserialize(&popped).unwrap();
    core.run_frame(slot_retro::ButtonMask(0));
    eprintln!(
        "[SIM] RA+Rewind OK: {}/{} ({} pts) cached, rewind unserialize succeeded",
        prog.earned_count, prog.total_count, prog.earned_points
    );
}

#[test]
fn sim_gamebit_server_against_sd() {
    let Some(sd) = sd_root() else { return };
    let ov = overlay_root(&sd);

    // GET /api/apex-state
    let (code, body) = reply_json(route(
        ov.path(),
        api_req("GET", &["api", "apex-state"], vec![]),
    ));
    assert_eq!(code, 200);
    assert!(body.contains("\"language\":\"es\""));

    // GET /api/boot-videos
    let (code, body) = reply_json(route(
        ov.path(),
        api_req("GET", &["api", "boot-videos"], vec![]),
    ));
    assert_eq!(code, 200);
    eprintln!("[SIM] /api/boot-videos: {body}");

    // GET /api/cheats
    let (code, body) = reply_json(route(ov.path(), api_req("GET", &["api", "cheats"], vec![])));
    assert_eq!(code, 200);
    let cheats_val: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(cheats_val["hasPack"], true);
    let file_count = cheats_val["files"].as_array().map_or(0, Vec::len);
    eprintln!("[SIM] /api/cheats: hasPack=true, files={file_count}");
    assert_eq!(file_count, 41, "expected 36 GBA + 5 GBC .cht files on SD");

    // GET /api/bios
    let (code, body) = reply_json(route(ov.path(), api_req("GET", &["api", "bios"], vec![])));
    assert_eq!(code, 200);
    let bios_val: serde_json::Value = serde_json::from_str(&body).unwrap();
    let bios_list = bios_val["bios"].as_array().unwrap();
    let gba_bios = bios_list
        .iter()
        .find(|b| b["filename"] == "gba_bios.bin")
        .unwrap();
    let gbc_bios = bios_list
        .iter()
        .find(|b| b["filename"] == "gbc_bios.bin")
        .unwrap();
    assert_eq!(gba_bios["validSize"], true);
    eprintln!("[SIM] /api/bios: gba_bios.bin validSize=true, gbc_bios.bin={gbc_bios}");

    // GET /api/retroachievements, /api/shaders, /api/bgm, /api/playtime
    for ep in ["retroachievements", "shaders", "bgm", "playtime"] {
        assert_eq!(
            status_of(route(ov.path(), api_req("GET", &["api", ep], vec![]))),
            200,
            "endpoint /api/{ep} failed"
        );
    }

    // GET /api/backup.zip (must strip wifi.conf and retroachievements.toml)
    let (code, zip_bytes) = reply_bytes(route(
        ov.path(),
        api_req("GET", &["api", "backup.zip"], vec![]),
    ));
    assert_eq!(code, 200);
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).expect("valid backup zip");
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).unwrap();
        let mut sink = Vec::new();
        let _ = f.read_to_end(&mut sink);
        names.push(f.name().to_string());
    }
    assert!(names.iter().any(|n| n.contains("apex.state")));
    assert!(!names.iter().any(|n| n.contains("wifi.conf")));
    assert!(!names.iter().any(|n| n.contains("retroachievements.toml")));
    eprintln!(
        "[SIM] /api/backup.zip OK: {} entries, sanitized",
        names.len()
    );
}

#[test]
fn sim_audio_dsp_120hz_and_i18n() {
    let Some(sd) = sd_root() else { return };
    let apex = read_apex_state(&sd);
    let mut dsp = AudioDsp::new(48_000);
    let mono = MonoMode::parse(&apex.mono_mode)
        .unwrap_or_default()
        .active(false);
    let eq = SpeakerEq::parse(&apex.speaker_eq).unwrap_or_default();
    let boost = VolumeBoost::parse(&apex.volume_boost).unwrap_or_default();

    // Synthesize 1 second of stereo 440 Hz sine wave at 48 kHz and run through AudioDsp.
    let mut pcm = Vec::with_capacity(96_000);
    for i in 0..48_000usize {
        let t = i as f32 / 48_000.0;
        let sample = (t * 440.0 * std::f32::consts::TAU).sin() * 20_000.0;
        pcm.push(sample as i16);
        pcm.push((sample * 0.7) as i16);
    }
    dsp.process(&mut pcm, mono, eq, boost);
    let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(peak > 1000 && peak <= i16::MAX as u16);

    // Verify 120 Hz pacing period & due calculation (prime period first via deadline).
    let start = Instant::now();
    let mut pacer = FramePacer::new(start);
    let clock = FrameClock {
        period: Duration::from_nanos(8_333_333),
        fallback_frames: 0,
    };
    let _ = pacer.deadline(clock, start);
    assert_eq!(pacer.due(clock, start + Duration::from_millis(9)), 2);

    // Verify Spanish UI translations from SD language=es.
    assert_eq!(apex.language, Language::Spanish);
    assert_eq!(tr(Language::Spanish, "Cheats"), "Trucos");
    assert_eq!(tr(Language::Spanish, "Boot Video"), "Video de Inicio");
    eprintln!("[SIM] AudioDSP peak={peak}, 120Hz FramePacer OK, i18n ES OK");
}
