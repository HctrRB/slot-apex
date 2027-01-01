use std::path::PathBuf;
use std::time::{Duration, Instant};

use slot::app::BottomSource;
use slot::frontend::Frontend;
use slot::input::DeviceInput;
use slot::pacing::FramePacer;
use slot::panel_turn::{panel_turn, PanelTurn};
use slot::screen::Screen;
use slot_gfx::{
    Compositor, Draw, DsPass, DsScreen, FbdevSurface, KmsSurface, Surface, OUT_H, OUT_W,
};
use slot_power::{trace_first_frame, DevicePlatform, Platform as _};

const CARD: &str = "/mnt/sdcard";

const STEP_TIMEOUT: Duration = Duration::from_millis(12);

const LOG_SYNC: Duration = Duration::from_secs(15);

pub fn run() {
    let mut cpu = slot_power::CpuGovernors::new();
    cpu.set(slot_power::CpuGovernor::Schedutil);
    slot::boot_time::mark("start");
    let _ = std::thread::Builder::new()
        .name("slot-fonts".into())
        .spawn(slot_ui::warm_fonts);
    let audio = std::thread::Builder::new()
        .name("slot-audio-open".into())
        .spawn(slot::audio::opened_sink);
    let root = std::env::var_os("SLOT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(CARD));
    let opened: Result<Box<dyn Surface>, _> = match slot::baseos::var("BASEOS_PLATFORM").as_deref()
    {
        Some("rk3568") => KmsSurface::new().map(|s| Box::new(s) as Box<dyn Surface>),
        _ => FbdevSurface::new().map(|s| Box::new(s) as Box<dyn Surface>),
    };
    let mut surface = match opened {
        Ok(s) => s,
        Err(e) => {
            eprintln!("slot: {e}");
            return;
        }
    };
    slot::boot_time::mark("surface");
    let mut compositor = match Compositor::new(&*surface) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("slot: {e}");
            return;
        }
    };
    slot::boot_time::mark("compositor");
    let panel = surface.window_size();
    let env = |key| std::env::var(key).ok();
    let turn = panel_turn(
        panel,
        slot::baseos::var("BASEOS_PANEL_ROTATION_CCW").as_deref(),
        env("SLOT_ROTATE").as_deref(),
    );
    let turned = turn != PanelTurn::None;
    let window = if turned { (panel.1, panel.0) } else { panel };
    eprintln!(
        "slot: baseos target {}, model {}, rotation ccw {}",
        slot::baseos::var("BASEOS_TARGET").unwrap_or_default(),
        slot::baseos::var("BASEOS_MODEL").unwrap_or_default(),
        slot::baseos::var("BASEOS_PANEL_ROTATION_CCW").unwrap_or_default()
    );
    eprintln!(
        "slot: panel {}x{}, canvas {}x{}, turn {turn:?}",
        panel.0, panel.1, window.0, window.1
    );
    if turned {
        if let Err(e) = compositor.set_panel_turn(panel, turn == PanelTurn::Ccw) {
            eprintln!("slot: {e}");
            return;
        }
    }
    let mut platform = DevicePlatform::new(root.clone());
    eprintln!("slot: {}", platform.report());
    platform.trace_boot();
    slot::boot_time::mark("platform");
    // Immediately clear any U-Boot framebuffer residue to solid black before anything else.
    compositor.begin_frame();
    compositor.draw_list(&[Draw::Rect {
        x: 0.0,
        y: 0.0,
        w: OUT_W as f32,
        h: OUT_H as f32,
        colour: [0.0, 0.0, 0.0, 1.0],
    }]);
    compositor.end_frame(window);
    let _ = surface.swap();
    // Pre-apply panel refresh rate and backlight right away so the boot video starts lit & locked.
    let mut early_state = slot_store::read_slot_state(&root);
    let apex = slot_store::read_apex_state(&root);
    if platform.supports_high_refresh() {
        if early_state.high_refresh && !platform.high_refresh_enabled() {
            platform.set_backlight(0);
        }
        let _ = platform.set_high_refresh(early_state.high_refresh);
    }
    platform.set_backlight(early_state.brightness + 1);
    let sink = match audio.map(|h| h.join()) {
        Ok(Ok(sink)) => sink,
        _ => slot::audio::opened_sink(),
    };
    slot::boot_time::mark("audio");
    let sink_ring_ref = sink.ring();
    let target = slot::baseos::var("BASEOS_TARGET").unwrap_or_default();
    let keymap = slot::input::evdev::Keymap::of_system();
    let mut input = DeviceInput::open(keymap, keymap.has_right_stick(&target), &root);
    slot::boot_time::mark("input");
    // slot.apex: play startup boot video IMMEDIATELY and completely unskippable BEFORE Frontend boot
    // and BEFORE devfreq tuning or boot-resource remounts. Only Vol+/Vol- respond during playback.
    {
        struct RingHandle(std::sync::Arc<slot::audio::Ring>);
        impl slot::audio::AudioSink for RingHandle {
            fn open(&mut self, _: u32) -> Result<(), slot::audio::AudioError> {
                Ok(())
            }
            fn ring(&self) -> std::sync::Arc<slot::audio::Ring> {
                self.0.clone()
            }
        }
        let will_resume = early_state.resume_power_on && early_state.cart.is_some();
        let diag = boot_video_diag(&early_state, &apex);
        platform.trace_boot_step(&diag);
        platform.trace_boot_step("boot: video start");
        if let Some((new_vol, new_muted)) = slot::boot_video_player::play_startup_video_traced(
            &root,
            &mut *surface,
            &mut compositor,
            &mut input,
            &RingHandle(sink_ring_ref),
            window,
            early_state.volume,
            early_state.muted,
            will_resume,
            &mut |step| platform.trace_boot_step(step),
        ) {
            early_state.volume = new_vol;
            early_state.muted = new_muted;
            let _ = slot_store::write_slot_state(&root, &early_state);
        }
        platform.trace_boot_step("boot: video done");
    }
    // Apply GPU devfreq tuning and run card/bootlogo housekeeping after the boot video finishes
    // so neither DVFS transitions nor boot-resource mounts contend with playback.
    let _ = slot_power::tune_gpu_devfreq();
    let card = root.clone();
    let _ = std::thread::Builder::new()
        .name("slot-bootlogo".into())
        .spawn(move || {
            slot::bootlogo::refresh(&card);
            slot::root::sweep_temps(&card);
        });
    let mut frontend = Frontend::boot_with(Box::new(platform), sink);
    slot::boot_time::mark("frontend");
    frontend.set_left_stick(keymap.has_stick(&target));
    frontend.upload_boot_faces(&mut compositor);
    slot::boot_time::mark("faces");
    frontend.upload_bezel(&mut compositor, window);
    slot::boot_time::mark("bezel");
    if slot::kid::unlock_chord(input.held_at_open()) {
        frontend.app_mut().unlock_kid_mode();
    }
    // Drain any buffered non-volume button presses made during the unskippable boot video.
    {
        use slot_input::InputSource as _;
        let _ = input.poll(0);
    }
    let sleep_paths: Option<slot_power::SleepPaths> = {
        // Unload Wi-Fi radio and discard its stale SDIO card when Wi-Fi is OFF in settings
        // (~150–250 mW saved and faster suspend resume); leave untouched when Wi-Fi is ON.
        // Always quiet the 6 unused USB host controllers (`ohci1-3`, `ehci1-3`).
        if apex.quiet_unused_usb {
            let keep_wifi = !early_state.wifi_off;
            let _ = std::thread::Builder::new()
                .name("slot-quiet".into())
                .spawn(move || {
                    let report = slot_power::Quiet::device(keep_wifi).run();
                    eprintln!("slot: quiet (keep_wifi={keep_wifi}): {report:?}");
                });
        }
        // Only power on BlueZ/BlueALSA at boot when the user left Bluetooth enabled.
        if apex.bluetooth_enabled {
            slot::bt::service(&root).power_on();
        }
        // Probe & arm real hardware suspend-to-RAM wake sources (`os_sleep=0`, `sunxi-rtc`)
        // and keep the handle alive for lid-close Doze.
        if apex.hardware_sleep {
            match slot_power::SleepPaths::probe(
                std::path::Path::new("/sys"),
                std::path::Path::new("/proc"),
            ) {
                Ok(paths) => match paths.arm() {
                    Ok(()) => {
                        eprintln!("slot: hardware sleep armed (os_sleep=0)");
                        Some(paths)
                    }
                    Err(e) => {
                        eprintln!("slot: hardware sleep arm skipped: {e}");
                        Some(paths)
                    }
                },
                Err(e) => {
                    eprintln!("slot: hardware sleep unavailable: {e}");
                    None
                }
            }
        } else {
            None
        }
    };
    let _ = std::thread::Builder::new()
        .name("slot-logsync".into())
        .spawn(sync_log_writes);
    let mut drawn = false;
    let mut ds = match surface.panel_count() > 1 {
        true => DsPass::new()
            .map_err(|e| eprintln!("slot: ds pass: {e}"))
            .ok(),
        false => None,
    };
    frontend.set_two_panels(ds.is_some());
    let show_fps = root.join(SHOW_FPS).is_file();
    let mut ds_overlay = DsOverlayTextures::default();
    let mut fps = Fps::default();
    frontend.drive_emulator();
    let mut pacer = FramePacer::new(Instant::now());
    let (mut frames, mut steps, mut stale) = (0u32, 0u32, 0u32);
    let mut said = Instant::now();
    let mut bottom_blank = false;
    let mut apex_cache = slot_store::ApexStateCache::new();
    let mut last_activity = Instant::now();
    let mut doze_started: Option<Instant> = None;
    let mut doze_slept_secs: f64 = 0.0;
    let mut suspend_failed_this_doze = false;
    let mut suspend_retries: u32 = 0;
    let mut power_resume_deadline: Option<Instant> = None;
    loop {
        let deadline = pacer.deadline(frontend.frame_clock(), Instant::now());
        if let Some(left) = deadline.checked_duration_since(Instant::now()) {
            std::thread::sleep(left);
        }
        input.steer_with_stick(frontend.app().left_stick_dpad());
        let mut saw_input = false;
        {
            let mut tracked = ActivityInput {
                inner: &mut input,
                saw_input: &mut saw_input,
            };
            frontend.advance(&mut tracked);
        }
        if saw_input {
            last_activity = Instant::now();
        }
        cpu.set(frontend.cpu_governor());
        frontend.set_ds_touch(input.touch());
        if frontend.restarting() {
            cpu.restore();
            frontend.restart();
        }
        if frontend.relaunching() {
            frontend.relaunch();
            return;
        }
        if frontend.repairing() {
            cpu.restore();
            frontend.repair();
        }
        if frontend.powering_off() {
            cpu.restore();
            frontend.poweroff();
            return;
        }
        if slot::crash::stopping() {
            eprintln!("slot: told to stop, saving first");
            frontend.stop();
            return;
        }
        let due = pacer.due(frontend.frame_clock(), Instant::now());
        for step in 0..due {
            if step > 0 {
                let mut tracked = ActivityInput {
                    inner: &mut input,
                    saw_input: &mut saw_input,
                };
                frontend.advance(&mut tracked);
                if saw_input {
                    last_activity = Instant::now();
                }
                cpu.set(frontend.cpu_governor());
            }
            let late = frontend.step_emulator(STEP_TIMEOUT);
            steps += 1;
            stale += u32::from(late);
            if !pacer.stepped(frontend.frame_clock(), Instant::now()) || late {
                break;
            }
        }
        let apex_live = apex_cache.get(&root);
        // Zero-GPU lid-closed Doze with real hardware suspend-to-RAM when available.
        if matches!(frontend.app().phase(), slot::app::Phase::Doze { .. }) {
            cpu.set(slot_power::CpuGovernor::Schedutil);
            let entered = *doze_started.get_or_insert_with(Instant::now);
            let ring = frontend.ring();
            ring.hush();
            ring.set_idle(true);
            ring.set_awake(false);
            if let Some(deadline) = power_resume_deadline {
                if Instant::now() >= deadline {
                    power_resume_deadline = None;
                    frontend.app_mut().wake_from_hardware_sleep();
                    doze_started = None;
                    doze_slept_secs = 0.0;
                    suspend_failed_this_doze = false;
                    suspend_retries = 0;
                    last_activity = Instant::now();
                    pacer = FramePacer::new(Instant::now());
                    continue;
                }
                input.wait_for_event(deadline.saturating_duration_since(Instant::now()));
                pacer = FramePacer::new(Instant::now());
                continue;
            }
            if entered.elapsed() >= Duration::from_millis(350)
                && apex_live.hardware_sleep
                && !suspend_failed_this_doze
                && suspend_retries < 5
                && frontend.app().can_hardware_suspend()
            {
                if let Some(paths) = sleep_paths.as_ref() {
                    let total_timeout = u32::from(apex_live.sleep_timeout_min.max(1)) * 60;
                    let elapsed_total = entered.elapsed().as_secs_f64() + doze_slept_secs;
                    let remaining =
                        (f64::from(total_timeout) - elapsed_total).ceil().max(0.0) as u32;
                    if remaining < slot_power::MIN_SLEEP_SECS {
                        frontend.app_mut().on_doze_timeout();
                        pacer = FramePacer::new(Instant::now());
                        continue;
                    }
                    // Guard quick close/open flicks right around the 350 ms threshold ONLY when
                    // Doze was initiated by closing the lid; power-button sleep keeps working
                    // even with the lid physically open.
                    if frontend.app().dozed_by_lid() && paths.lid_open() == Some(true) {
                        input.sync_lid_state(false);
                        frontend.app_mut().wake_from_hardware_sleep();
                        doze_started = None;
                        doze_slept_secs = 0.0;
                        suspend_failed_this_doze = false;
                        suspend_retries = 0;
                        last_activity = Instant::now();
                        pacer = FramePacer::new(Instant::now());
                        continue;
                    }
                    frontend.app_mut().sync_led_for_sleep();
                    let woke = paths.suspend(remaining);
                    if woke.slept {
                        doze_slept_secs += woke.slept_secs;
                        eprintln!(
                            "slot: hardware sleep resumed after {:.1}s (total {:.1}s / {}s)",
                            woke.slept_secs, doze_slept_secs, total_timeout
                        );
                        if !frontend.app().dozed_by_lid() {
                            if doze_slept_secs + entered.elapsed().as_secs_f64() + 5.0
                                >= f64::from(total_timeout)
                            {
                                frontend.app_mut().on_doze_timeout();
                            } else {
                                // Give axp2202-pek up to 150 ms to deliver KEY_POWER while still
                                // in Doze so PowerTap release is swallowed instead of re-dozing;
                                // if no key event arrives, wake directly on the next loop pass.
                                power_resume_deadline =
                                    Some(Instant::now() + Duration::from_millis(150));
                                input.wait_for_event(Duration::from_millis(150));
                            }
                            pacer = FramePacer::new(Instant::now());
                            continue;
                        }
                        match paths.lid_open() {
                            Some(true) => {
                                input.sync_lid_state(false);
                                frontend.app_mut().wake_from_hardware_sleep();
                                doze_started = None;
                                doze_slept_secs = 0.0;
                                suspend_failed_this_doze = false;
                                suspend_retries = 0;
                                last_activity = Instant::now();
                                pacer = FramePacer::new(Instant::now());
                                continue;
                            }
                            Some(false) | None => {
                                if doze_slept_secs + entered.elapsed().as_secs_f64() + 5.0
                                    >= f64::from(total_timeout)
                                {
                                    frontend.app_mut().on_doze_timeout();
                                } else {
                                    if woke.slept_secs < 2.0 {
                                        suspend_retries += 1;
                                    }
                                    input.wait_for_event(Duration::from_millis(250));
                                }
                                pacer = FramePacer::new(Instant::now());
                                continue;
                            }
                        }
                    } else {
                        eprintln!(
                            "slot: hardware sleep skipped ({}), falling back to low-power doze",
                            woke.detail
                        );
                        suspend_failed_this_doze = true;
                    }
                }
            }
            input.wait_for_event(Duration::from_millis(200));
            pacer = FramePacer::new(Instant::now());
            continue;
        } else {
            doze_started = None;
            doze_slept_secs = 0.0;
            suspend_failed_this_doze = false;
            suspend_retries = 0;
            power_resume_deadline = None;
        }
        // Always render the real frame — removing broken 30 Hz BFI black-frame insertion
        // and dynamic PLL backlight blanking that caused screen flicker at 120 Hz.
        frontend.render(&mut compositor, window);
        // Input-aware idle GPU pacing: full 120/60 Hz during any motion or gameplay;
        // on static Shelf or paused menus, sleep on input Condvar (waking in <1 ms on press).
        let on_idle_ui = matches!(frontend.app().phase(), slot::app::Phase::Shelf)
            && frontend.app().quick_menu().is_none();
        let on_paused_menu = matches!(frontend.app().phase(), slot::app::Phase::Playing { .. })
            && (frontend.app().in_game_menu().is_some() || frontend.app().game_menu_open());
        if !on_idle_ui && !on_paused_menu {
            last_activity = Instant::now();
            frontend.app_mut().set_auto_dim(false);
        } else {
            let idle_for = last_activity.elapsed();
            if on_idle_ui
                && apex_live.auto_dim_sec > 0
                && idle_for >= Duration::from_secs(u64::from(apex_live.auto_dim_sec))
            {
                frontend.app_mut().set_auto_dim(true);
            } else {
                frontend.app_mut().set_auto_dim(false);
            }
            if apex_live.idle_throttle && idle_for > Duration::from_secs(2) {
                let wait = if on_idle_ui && frontend.app().ui_can_idle_sleep() {
                    Some(Duration::from_millis(120))
                } else if on_paused_menu {
                    Some(Duration::from_millis(100))
                } else {
                    None
                };
                if let Some(max_wait) = wait {
                    if input.wait_for_event(max_wait) {
                        last_activity = Instant::now();
                    }
                    pacer = FramePacer::new(Instant::now());
                }
            }
        }
        let ds_frame = frontend.ds_frame();
        if let (Some(pass), Some(frame)) = (ds.as_mut(), ds_frame) {
            pass.set_grade(compositor.grade());
            ds_overlay.sync(pass, frontend.ds_overlay());
            pass.upload(frame);
            if frontend.ds_direct() && show_fps {
                let shown = fps.sample(frontend.frames_published(), Instant::now());
                pass.draw_fps(shown, surface.window_size());
            }
        }
        let swap = Instant::now();
        if let Err(e) = surface.swap() {
            eprintln!("slot: {e}");
            frontend.stop();
            return;
        }
        let swap_took = swap.elapsed();
        if let Some(pass) = ds.as_ref() {
            let power = frontend.ds_frame().map(|_| frontend.screen_power());
            let source = frontend.bottom_source();
            let drawn = match source {
                BottomSource::Compositor => {
                    draw_menu_below(&mut *surface, &mut frontend, &mut compositor, window)
                }
                BottomSource::DsScreen => draw_bottom(&mut *surface, pass, power),
                BottomSource::Black if bottom_blank => Ok(()),
                BottomSource::Black => draw_bottom(&mut *surface, pass, None),
            };
            bottom_blank = source == BottomSource::Black && drawn.is_ok();
            if let Err(e) = drawn {
                eprintln!("slot: bottom panel: {e}");
                ds = None;
                frontend.set_two_panels(false);
            }
        }
        slot::latency::swapped(swap_took.as_secs_f64() * 1000.0);
        if slot::latency::tracing() {
            frames += 1;
            if frames == 600 {
                eprintln!(
                    "slot: pace: {frames} presents, {steps} steps, {stale} stale, {:.2} presents/s, {:.2} nominal fps, {} missed game periods",
                    frames as f64 / said.elapsed().as_secs_f64(),
                    1.0 / frontend.frame_clock().period.as_secs_f64(),
                    pacer.dropped
                );
                (frames, steps, stale) = (0, 0, 0);
                said = Instant::now();
            }
        }
        if !drawn {
            drawn = true;
            slot::boot_time::mark("first frame");
            trace_first_frame();
        }
    }
}

const SHOW_FPS: &str = "System/show-fps.on";
const FPS_EVERY: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Fps {
    since: Option<(Instant, u64)>,
    shown: f32,
}

impl Fps {
    fn sample(&mut self, published: u64, now: Instant) -> f32 {
        match self.since {
            Some((at, from)) if now - at >= FPS_EVERY => {
                self.shown = published.saturating_sub(from) as f32 / (now - at).as_secs_f32();
                self.since = Some((now, published));
            }
            Some(_) => {}
            None => self.since = Some((now, published)),
        }
        self.shown
    }
}

#[derive(Default)]
struct DsOverlayTextures {
    serial: u64,
    textures: Vec<u32>,
}

impl DsOverlayTextures {
    fn sync(&mut self, pass: &mut DsPass, decoded: Option<&slot::overlay::DecodedOverlay>) {
        let Some(decoded) = decoded.filter(|d| d.serial != self.serial) else {
            return;
        };
        self.serial = decoded.serial;
        for tex in self.textures.drain(..) {
            pass.delete_overlay_texture(tex);
        }
        let mut upload = |image: &Option<slot::overlay::Rgba>| {
            image.as_ref().map(|(w, h, rgba)| {
                let tex = pass.create_overlay_texture(*w, *h, rgba);
                self.textures.push(tex);
                (tex, *w, *h)
            })
        };
        let tile = upload(&decoded.tile);
        let both = upload(&decoded.both).map(|(tex, _, _)| tex);
        let top = upload(&decoded.top).map(|(tex, _, _)| tex).or(both);
        let bottom = upload(&decoded.bottom).map(|(tex, _, _)| tex).or(both);
        let shown = tile.is_some() || top.is_some() || bottom.is_some();
        pass.set_overlay(shown.then_some(slot_gfx::DsOverlay { tile, top, bottom }));
    }
}

fn draw_menu_below(
    surface: &mut dyn Surface,
    frontend: &mut Frontend,
    compositor: &mut Compositor,
    window: (u32, u32),
) -> Result<(), slot_gfx::GfxError> {
    surface.select_panel(1)?;
    frontend.render_screen(compositor, window, Screen::Bottom);
    let swapped = surface.swap();
    surface.select_panel(0)?;
    swapped
}

fn draw_bottom(
    surface: &mut dyn Surface,
    pass: &DsPass,
    power: Option<f32>,
) -> Result<(), slot_gfx::GfxError> {
    surface.select_panel(1)?;
    let panel = surface.window_size();
    match power {
        Some(t) => pass.draw_screen_powered(DsScreen::Bottom, panel, t),
        None => pass.clear(panel),
    }
    let swapped = surface.swap();
    surface.select_panel(0)?;
    swapped
}

fn boot_video_diag(state: &slot_store::SlotState, apex: &slot_store::ApexState) -> String {
    let read_trim = |p: &str| {
        std::fs::read_to_string(p)
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "?".into())
    };
    let cap = read_trim("/sys/class/power_supply/axp2202-battery/capacity");
    let status = read_trim("/sys/class/power_supply/axp2202-battery/status");
    let volt = read_trim("/sys/class/power_supply/axp2202-battery/voltage_now");
    let mut gpu = String::from("none");
    if let Ok(entries) = std::fs::read_dir("/sys/class/devfreq") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let low = name.to_ascii_lowercase();
            if low.contains("gpu") || low.contains("mali") {
                let dir = entry.path();
                let gov = std::fs::read_to_string(dir.join("governor"))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|_| "?".into());
                let cur = std::fs::read_to_string(dir.join("cur_freq"))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|_| "?".into());
                gpu = format!("{name}:{gov}@{cur}");
                break;
            }
        }
    }
    format!(
        "boot: video diag mode={} file={} bvv={} vol={} muted={} bri={} hr={} bat={}%({},{}) gpu={}",
        apex.boot_video_mode.key(),
        apex.boot_video_file,
        apex.boot_video_volume.key(),
        state.volume,
        state.muted as u8,
        state.brightness,
        state.high_refresh as u8,
        cap,
        status,
        volt,
        gpu
    )
}

fn sync_log_writes() {
    let mut synced = 0;
    loop {
        std::thread::sleep(LOG_SYNC);
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(2, &mut st) } != 0 {
            return;
        }
        if st.st_size != synced {
            #[cfg(target_os = "linux")]
            unsafe {
                libc::syncfs(2);
            }
            synced = st.st_size;
        }
    }
}

struct ActivityInput<'a> {
    inner: &'a mut DeviceInput,
    saw_input: &'a mut bool,
}

impl slot_input::InputSource for ActivityInput<'_> {
    fn poll(&mut self, now: slot_input::Millis) -> Vec<slot_input::RawEvent> {
        let evs = self.inner.poll(now);
        if !evs.is_empty() {
            *self.saw_input = true;
        }
        evs
    }
}
