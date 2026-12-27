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

const LOG_SYNC: Duration = Duration::from_secs(1);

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
    let early_state = slot_store::read_slot_state(&root);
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
    // Spawn card housekeeping in parallel BEFORE boot video so it replaces U-Boot bootlogo with black.
    let card = root.clone();
    let _ = std::thread::Builder::new()
        .name("slot-bootlogo".into())
        .spawn(move || {
            slot::bootlogo::refresh(&card);
            slot::root::sweep_temps(&card);
        });
    // slot.apex: play startup boot video IMMEDIATELY and completely unskippable BEFORE Frontend boot.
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
        let sys_vol = early_state.volume;
        slot::boot_video_player::play_startup_video(
            &root,
            &mut *surface,
            &mut compositor,
            &RingHandle(sink_ring_ref),
            window,
            sys_vol,
            will_resume,
        );
    }
    let mut frontend = Frontend::boot_with(Box::new(platform), sink);
    slot::boot_time::mark("frontend");
    let target = slot::baseos::var("BASEOS_TARGET").unwrap_or_default();
    let keymap = slot::input::evdev::Keymap::of_system();
    frontend.set_left_stick(keymap.has_stick(&target));
    frontend.upload_boot_faces(&mut compositor);
    slot::boot_time::mark("faces");
    frontend.upload_bezel(&mut compositor, window);
    slot::boot_time::mark("bezel");
    let mut input = DeviceInput::open(keymap, keymap.has_right_stick(&target), &root);
    slot::boot_time::mark("input");
    if slot::kid::unlock_chord(input.held_at_open()) {
        frontend.app_mut().unlock_kid_mode();
    }
    // Drain any buffered button presses made during the unskippable boot video.
    {
        use slot_input::InputSource as _;
        let _ = input.poll(0);
    }
    {
        // Keep Wi-Fi driver loaded so toggling Wi-Fi on for Gamebit or RetroAchievements works cleanly;
        // still quiet the 6 unused USB host controllers (`ohci1-3`, `ehci1-3`).
        if apex.quiet_unused_usb {
            let _ = std::thread::Builder::new()
                .name("slot-quiet".into())
                .spawn(move || {
                    let report = slot_power::Quiet::device(true).run();
                    eprintln!("slot: quiet: {report:?}");
                });
        }
        // Arm real hardware suspend-to-RAM wake sources (`os_sleep=0`, `sunxi-rtc`) when supported.
        if apex.hardware_sleep {
            match slot_power::SleepPaths::probe(
                std::path::Path::new("/sys"),
                std::path::Path::new("/proc"),
            ) {
                Ok(paths) => match paths.arm() {
                    Ok(()) => eprintln!("slot: hardware sleep armed (os_sleep=0)"),
                    Err(e) => eprintln!("slot: hardware sleep arm skipped: {e}"),
                },
                Err(e) => eprintln!("slot: hardware sleep unavailable: {e}"),
            }
        }
    }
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
        // Always render the real frame — removing broken 30 Hz BFI black-frame insertion
        // and dynamic PLL backlight blanking that caused screen flicker at 120 Hz.
        frontend.render(&mut compositor, window);
        // Input-aware Shelf idle GPU throttle: full smoothness while scrolling,
        // relaxing only after 3s of true inactivity (waking in <12 ms on first press).
        let on_idle_ui = matches!(frontend.app().phase(), slot::app::Phase::Shelf)
            && frontend.app().quick_menu().is_none();
        if !on_idle_ui {
            last_activity = Instant::now();
            frontend.app_mut().set_auto_dim(false);
        } else {
            let idle_for = last_activity.elapsed();
            if apex_live.auto_dim_sec > 0
                && idle_for >= Duration::from_secs(u64::from(apex_live.auto_dim_sec))
            {
                frontend.app_mut().set_auto_dim(true);
            } else {
                frontend.app_mut().set_auto_dim(false);
            }
            if apex_live.idle_throttle && idle_for > Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(12));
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
