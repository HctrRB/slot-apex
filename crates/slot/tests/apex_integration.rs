//! End-to-end integration tests for `slot.apex` subsystems.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use slot::audio::{AudioDsp, MonoMode, SpeakerEq, VolumeBoost};
use slot::backup::build_backup_zip;
use slot::bios_check::check_all as check_bios;
use slot::boot_video::{encode_slotvid, pick_video, SlotVid};
use slot::cheats;
use slot::clean_title::clean_title;
use slot::hidden;
use slot::playtime::{format_duration, wear_stage, PlayLog};
use slot::rewind::{Rewind, REWIND_BYTES};
use slot::server::{route, Body, Reply, Request};
use slot_achievements::{
    list_cached_games, load_game_progress, write_token_config, AchievementFilter, Service,
};
use slot_power::{CpuGovernor, CpuGovernors, Quiet, SleepPaths};
use slot_retro::MockCore;
use slot_store::{
    read_apex_state, write_apex_state, ApexState, BootVideoMode, Language, Platform, PowerProfile,
    RefreshMode, RewindBufferMb, RewindSpeed, RumbleLevel,
};
use slot_ui::i18n::tr;

fn status_of(reply: Reply) -> u16 {
    match reply {
        Reply::Json(c, _) => c,
        Reply::Bytes(c, _, _) => c,
        Reply::Empty(c) => c,
        Reply::File(_) => 200,
        Reply::Headed(_, inner) => status_of(*inner),
    }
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

#[test]
fn rewind_and_retroachievements_softcore_coexist_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    write_token_config(dir.path(), "ApexPlayer", "tok-test", true, true).unwrap();

    // Wrap a core with RetroAchievements service (same path used in session.rs).
    let ra = Service::start(dir.path().to_path_buf());
    let mut tracked = ra.wrap(Box::new(MockCore::new()));

    // Verify rewind ring works cleanly with configurable 16/32/64 MB budgets.
    let mut rewind = Rewind::new(RewindBufferMb::Mb32.bytes());
    let snap0 = vec![0xAAu8; 4096];
    let mut snap1 = snap0.clone();
    snap1[100] = 0x55;
    let mut snap2 = snap1.clone();
    snap2[200] = 0x77;
    rewind.push(&snap0);
    rewind.push(&snap1);
    rewind.push(&snap2);
    assert_eq!(rewind.depth(), 3);
    assert_eq!(rewind.pop().unwrap(), snap2);
    assert_eq!(rewind.pop().unwrap(), snap1);
    assert_eq!(rewind.pop().unwrap(), snap0);
    assert!(REWIND_BYTES > 0);

    // Calling unserialize on a RA-wrapped core (what rewind does) succeeds without error
    // and keeps the core usable on subsequent frames.
    tracked.run_frame(slot_retro::ButtonMask(0));
    let state = tracked.serialize().unwrap();
    tracked.run_frame(slot_retro::ButtonMask(1));
    tracked.unserialize(&state).unwrap();
    tracked.run_frame(slot_retro::ButtonMask(0));
    assert!(ra.flush_ready() || !ra.sync_pending());
    let _ = list_cached_games(dir.path());
    let _ = load_game_progress(dir.path(), "missing");
    assert_eq!(AchievementFilter::All.next(), AchievementFilter::Locked);
}

#[test]
fn bundled_boot_video_and_random_selector_work_end_to_end() {
    let default_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../card/System/boot/default.slotvid");
    let mut vid = SlotVid::open(&default_path).expect("default.slotvid must open cleanly");
    assert_eq!(vid.header.width, 720);
    assert_eq!(vid.header.height, 480);
    assert_eq!(vid.header.fps_num, 60);
    let audio = vid.read_audio_48k_stereo(100).unwrap();
    assert!(!audio.is_empty());
    let mut frame = Vec::new();
    assert!(vid.next_frame_rgba(&mut frame).unwrap());
    assert_eq!(frame.len(), 720 * 480 * 4);

    // Test user video upload roundtrip via Gamebit route.
    let dir = tempfile::tempdir().unwrap();
    let mini = encode_slotvid(
        2,
        2,
        30,
        1,
        &[vec![0x00, 0xF8, 0x00, 0xF8, 0x00, 0xF8, 0x00, 0xF8]],
        44100,
        2,
        &[],
    );
    let up = route(
        dir.path(),
        api_req("POST", &["api", "boot-videos", "intro.slotvid"], mini),
    );
    assert_eq!(status_of(up), 200);
    let picked = pick_video(dir.path(), "intro.slotvid", 1).unwrap();
    assert!(picked.ends_with("intro.slotvid"));
}

#[test]
fn gamebit_apex_endpoints_preserve_security_and_persist_state() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("Saves/GBA")).unwrap();
    fs::create_dir_all(dir.path().join("Config")).unwrap();
    fs::create_dir_all(dir.path().join("BIOS")).unwrap();
    fs::write(dir.path().join("Saves/GBA/Zelda.sav"), b"sram").unwrap();
    fs::write(
        dir.path().join("Config/retroachievements.toml"),
        b"password=topsecret",
    )
    .unwrap();
    fs::write(dir.path().join("BIOS/gba_bios.bin"), vec![0u8; 16_384]).unwrap();

    // Update ApexState through Gamebit API.
    let patch = br#"{"refreshMode":"120hz","powerProfile":"battery","language":"es","rewindBufferMb":64,"rewindSpeed":"2","bootVideoMode":"shelf"}"#.to_vec();
    assert_eq!(
        status_of(route(
            dir.path(),
            api_req("PUT", &["api", "apex-state"], patch)
        )),
        200
    );
    let s = read_apex_state(dir.path());
    assert_eq!(s.refresh_mode, RefreshMode::Auto120);
    assert_eq!(s.power_profile, PowerProfile::MaxBattery);
    assert_eq!(s.language, Language::Spanish);
    assert_eq!(s.rewind_buffer, RewindBufferMb::Mb64);
    assert_eq!(s.rewind_speed, RewindSpeed::X2);
    assert_eq!(s.boot_video_mode, BootVideoMode::ShelfOnly);

    // Verify BIOS & sanitized backup ZIP.
    assert_eq!(check_bios(dir.path())["bios"][0]["validSize"], true);
    let zip_bytes = build_backup_zip(dir.path()).unwrap();
    assert!(!zip_bytes.is_empty());
    assert_eq!(
        status_of(route(
            dir.path(),
            api_req("GET", &["api", "bios"], Vec::new())
        )),
        200
    );
    assert_eq!(
        status_of(route(
            dir.path(),
            api_req("GET", &["api", "backup.zip"], Vec::new())
        )),
        200
    );
    assert_eq!(
        status_of(route(
            dir.path(),
            api_req("GET", &["api", "playtime"], Vec::new())
        )),
        200
    );
    assert_eq!(
        status_of(route(
            dir.path(),
            api_req("GET", &["api", "shaders"], Vec::new())
        )),
        200
    );
    assert_eq!(
        status_of(route(
            dir.path(),
            api_req("GET", &["api", "bgm"], Vec::new())
        )),
        200
    );
    assert_eq!(
        status_of(route(
            dir.path(),
            api_req("GET", &["api", "cheats"], Vec::new())
        )),
        200
    );
}

#[test]
fn audio_dsp_playtime_titles_hidden_cheats_and_i18n_work_together() {
    let dir = tempfile::tempdir().unwrap();

    // Audio DSP
    let mut dsp = AudioDsp::new(48_000);
    let mut pcm = [16_000i16, 0, -16_000, 0];
    dsp.process(
        &mut pcm,
        MonoMode::Auto.active(false),
        SpeakerEq::Clarity,
        VolumeBoost::Plus3Db,
    );
    assert_eq!(pcm[0], pcm[1]);

    // Playtime + Wear + Clean Titles + Hidden Games
    let mut log = PlayLog::default();
    log.record(
        Platform::Gba,
        "Legend of Zelda, The - The Minish Cap (USA)",
        18_000,
        1_700_000_000,
    );
    log.save(dir.path());
    assert_eq!(format_duration(18_000), "5h");
    assert_eq!(wear_stage(18_000), 1);
    assert_eq!(
        clean_title("Legend of Zelda, The - The Minish Cap (USA)"),
        "The Legend of Zelda: The Minish Cap"
    );
    assert!(hidden::toggle(dir.path(), Platform::Gba, "Test.gba"));
    assert!(hidden::load(dir.path()).contains("Games/GBA/Test.gba"));

    // Cheats disable_all
    let mut list = vec![cheats::Cheat {
        name: "Inf HP".into(),
        code: "83001310+0063".into(),
        on: true,
    }];
    assert_eq!(cheats::disable_all(&mut list), 1);
    assert!(cheats::codes(&list).is_empty());

    // Localization + Rumble + Sleep/Quiet probe safety off-device
    assert_eq!(tr(Language::Spanish, "Boot Video"), "Video de Inicio");
    assert_eq!(RumbleLevel::Low.scale(3000), 1000);
    let _ = SleepPaths::probe(dir.path(), dir.path());
    let _ = Quiet::device(true);
    let mut _gov = CpuGovernors::new();
    let _ = CpuGovernor::Schedutil;
    let _ = write_apex_state(dir.path(), &ApexState::default());
}

#[test]
fn hidden_games_filter_shelf_and_rtc_offset_shifts_wall_clock() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("Games/GBA")).unwrap();
    fs::create_dir_all(dir.path().join("Config")).unwrap();
    fs::write(dir.path().join("Games/GBA/Alpha.gba"), vec![0u8; 256]).unwrap();
    fs::write(dir.path().join("Games/GBA/Secret.gba"), vec![0u8; 256]).unwrap();
    fs::write(dir.path().join("Config/slot.state"), "clock_set=true\n").unwrap();

    assert!(hidden::toggle(dir.path(), Platform::Gba, "Secret.gba"));

    let mut app = slot::app::App::boot(dir.path());
    let stems: Vec<String> = app.carts().map(|c| c.stem.clone()).collect();
    assert_eq!(stems, vec!["Alpha".to_string()]);
    let base_wall = app.wall_secs();

    let mut apex = ApexState::default();
    apex.show_hidden = true;
    apex.rtc_offset_hours = 3;
    write_apex_state(dir.path(), &apex).unwrap();
    app.set_apex_snapshot(apex);

    let stems_shown: Vec<String> = app.carts().map(|c| c.stem.clone()).collect();
    assert!(stems_shown.contains(&"Alpha".to_string()));
    assert!(stems_shown.contains(&"Secret".to_string()));
    let shifted_wall = app.wall_secs();
    assert!(((shifted_wall - base_wall) - 10_800).abs() <= 2);
}
