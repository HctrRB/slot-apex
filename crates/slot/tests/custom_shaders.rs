use slot::app::App;
use slot_input::Action;
use slot_store::{read_slot_state, write_slot_state, Platform, Shader, SlotState};
use tempfile::TempDir;

fn setup_with_shaders() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("Config")).unwrap();
    std::fs::create_dir_all(root.join("Games/GBA")).unwrap();
    std::fs::create_dir_all(root.join("Games/GBC")).unwrap();
    std::fs::create_dir_all(root.join("Games/GB")).unwrap();
    std::fs::create_dir_all(root.join("Shaders")).unwrap();
    std::fs::write(root.join("Games/GBA/Test.gba"), vec![0u8; 0x200]).unwrap();
    std::fs::write(root.join("Shaders/lcd3x.glsl"), "void main(){}").unwrap();
    std::fs::write(root.join("Shaders/lcd-grid-v2.glsl"), "void main(){}").unwrap();
    std::fs::write(
        root.join("Shaders/multi.glslp"),
        "shaders = \"2\"\nshader0 = \"lcd3x.glsl\"\n",
    )
    .unwrap();
    let state = SlotState {
        clock_set: true,
        shader_gba: Shader::Authentic,
        ..SlotState::default()
    };
    write_slot_state(root, &state).unwrap();
    dir
}

#[test]
fn imported_shaders_appear_in_cycle_persist_and_override_authentic() {
    let dir = setup_with_shaders();
    let mut app = App::boot(dir.path());
    app.set_panel((720, 480));
    app.apply(Action::Insert);

    assert!(app.authentic(Platform::Gba));
    assert_eq!(app.active_custom_shader(), None);

    // Step forward from Authentic -> first supported custom shader (lcd-grid-v2.glsl).
    app.apply(Action::ShaderNext);
    assert_eq!(app.active_custom_shader(), Some("lcd-grid-v2.glsl"));
    assert!(!app.authentic(Platform::Gba));

    // Next -> lcd3x.glsl (multi.glslp must be skipped).
    app.apply(Action::ShaderNext);
    assert_eq!(app.active_custom_shader(), Some("lcd3x.glsl"));

    // Persisted to Config/slot.state and reloaded cleanly on reboot.
    let saved = read_slot_state(dir.path());
    assert_eq!(saved.custom_shader_gba.as_deref(), Some("lcd3x.glsl"));
    let rebooted = App::boot(dir.path());
    assert_eq!(
        rebooted.custom_shader_for(Platform::Gba),
        Some("lcd3x.glsl")
    );
    assert_eq!(
        rebooted.custom_shader_label(Platform::Gba).as_deref(),
        Some("lcd3x.glsl")
    );

    // Wraps cleanly back to built-in Off.
    app.apply(Action::ShaderNext);
    assert_eq!(app.active_custom_shader(), None);
    assert_eq!(app.screen_shader(), Shader::Off);
}

#[test]
fn clean_titles_playlog_bgm_and_tilt_work_end_to_end() {
    use slot::audio::Ring;
    use slot::bgm::BgmPlayer;
    use slot::session::Session;
    use slot_input::{Btn, RawEvent};
    use slot_store::{read_apex_state, write_apex_state, ApexState};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("Config")).unwrap();
    std::fs::create_dir_all(root.join("Games/GBA")).unwrap();
    std::fs::create_dir_all(root.join("Music/BGM")).unwrap();
    std::fs::write(
        root.join("Games/GBA/Legend of Zelda, The - The Minish Cap (USA).gba"),
        vec![0u8; 0x200],
    )
    .unwrap();

    // Write a valid 48 kHz stereo WAV track for shelf BGM.
    let pcm: Vec<i16> = (0..4800).map(|i| ((i % 64) * 100) as i16).collect();
    let data_len = (pcm.len() * 2) as u32;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for s in &pcm {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(root.join("Music/BGM/ambient.wav"), &wav).unwrap();

    let mut apex = ApexState::default();
    apex.clean_titles = true;
    apex.bgm_enabled = true;
    apex.bgm_volume = 60;
    apex.tilt_buttons = true;
    write_apex_state(root, &apex).unwrap();
    assert!(read_apex_state(root).bgm_enabled);

    write_slot_state(
        root,
        &SlotState {
            clock_set: true,
            show_titles: true,
            ..SlotState::default()
        },
    )
    .unwrap();

    // 1. Clean title formatting restores leading articles ("The Legend of Zelda: ...").
    let app = App::boot(root);
    assert_eq!(
        app.title_text().as_deref(),
        Some("The Legend of Zelda: The Minish Cap")
    );

    // 2. BGM player streams WAV chunks into AudioRing when active on shelf.
    let ring = Ring::new(slot::audio::ring_capacity(48_000));
    ring.reopen(48_000);
    // Drain initial DRC silence target so low-water triggers.
    let mut drain = vec![0i16; 8192];
    ring.fill(&mut drain);
    let mut bgm = BgmPlayer::default();
    bgm.configure(root, true, 60, false, 42);
    bgm.pump(&ring, true, 80, 42);
    assert!(
        ring.queued_frames() > 0,
        "BGM did not stream into audio ring"
    );

    // 3. Session records active playtime to Saves/play_log.json on eject/flush and swallows L2/R2 when tilt_buttons=true.
    let mut session = Session::boot(root.to_path_buf());
    let brightness_before = session.app().dim();
    session.feed([RawEvent::Down(Btn::A)], 16);
    session.feed([RawEvent::Up(Btn::A)], 32);
    let mut now = 32;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !matches!(session.app().phase(), slot::app::Phase::Playing { .. }) {
        assert!(std::time::Instant::now() < deadline);
        now += 16;
        session.feed([], now);
        session.update(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // Simulate 120 frames (~2 seconds) of active gameplay + L2 tilt press.
    now += 16;
    session.feed([RawEvent::Down(Btn::L2)], now);
    for _ in 0..125 {
        now += 16;
        session.feed([], now);
        session.update(1.0 / 60.0);
    }
    session.feed([RawEvent::Up(Btn::L2)], now + 16);
    assert_eq!(
        session.app().dim(),
        brightness_before,
        "L2 triggered brightness shortcut instead of tilt sensor"
    );
    session.flush_playtime();
    let log = slot::playtime::PlayLog::load(root);
    let secs = log.total_secs(Platform::Gba, "Legend of Zelda, The - The Minish Cap (USA)");
    assert!(secs >= 2, "expected >= 2s recorded playtime, got {secs}");
}
