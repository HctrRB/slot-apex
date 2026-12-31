use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use slot_input::{Action, Btn, Chord, Contexts, Entry, Gestures, Millis, Mod, RawEvent};
use slot_retro::Rumble;
use slot_store::{Core, Platform};
use slot_ui::FfState;

pub const RUMBLE_MIN_MS: Millis = 100;
pub const RUMBLE_MAX_MS: Millis = 150;

use crate::app::{App, Phase};
use crate::audio::{opened_sink, AudioSink, Ring, Sfx};
use crate::core::{open_core, Opened};
use crate::emu::{CoreState, EmuHandle, Speed};
use crate::frames::FrameRef;
use crate::input::Pad;
use crate::persist;
use crate::prefetch::Prefetch;
use crate::print_scene::Cue;

pub struct Session {
    achievements: slot_achievements::Service,
    wifi_up: bool,
    root: PathBuf,
    app: App,
    emu: Option<EmuHandle>,
    /// How many cores have been started, so a new one's frames are known for a new picture.
    launches: u64,
    opening: Option<Opening>,
    sink: Box<dyn AudioSink>,
    gestures: Gestures,
    entries: Vec<Entry>,
    captured: Vec<Btn>,
    pad: Pad,
    sent: u16,
    rewinding: bool,
    fast: bool,
    motor: u16,
    pulse: Option<(Millis, u16)>,
    prefetch: Prefetch,
    reloading: bool,
    driven: bool,
    sunlight_sent: Option<u8>,
    buzz_ends: Option<Instant>,
    apex_cache: std::sync::Mutex<slot_store::ApexStateCache>,
    seen_apex_gen: std::sync::atomic::AtomicU64,
    cached_power_profile: std::sync::atomic::AtomicU8,
    haptic_until: Option<Instant>,
    last_autosave_check: Instant,
    last_sram_hash: u64,
    autosave_busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    loaded_rom: Option<PathBuf>,
    last_ra_cache_gen: u64,
    last_ra_status: slot_achievements::SyncStatus,
    last_ra_lang: slot_store::Language,
    bgm: crate::bgm::BgmPlayer,
    tilt_held: [bool; 2],
    play_cart: Option<(Platform, String)>,
    play_accum_s: f64,
    play_unflushed_secs: u64,
    play_new_session: bool,
    last_playlog_flush: Instant,
}

impl Session {
    pub fn boot(root: PathBuf) -> Self {
        Self::boot_with(root, opened_sink())
    }

    pub fn boot_with(root: PathBuf, sink: Box<dyn AudioSink>) -> Self {
        let mut session = Session {
            achievements: slot_achievements::Service::start(root.clone()),
            wifi_up: false,
            app: App::boot(&root),
            root,
            emu: None,
            launches: 0,
            opening: None,
            sink,
            gestures: Gestures::new(),
            entries: Vec::new(),
            captured: Vec::new(),
            pad: Pad::default(),
            sent: 0,
            rewinding: false,
            fast: false,
            motor: 0,
            pulse: None,
            prefetch: Prefetch::default(),
            reloading: false,
            driven: false,
            sunlight_sent: None,
            buzz_ends: None,
            apex_cache: std::sync::Mutex::new(slot_store::ApexStateCache::new()),
            seen_apex_gen: std::sync::atomic::AtomicU64::new(0),
            cached_power_profile: std::sync::atomic::AtomicU8::new(0),
            haptic_until: None,
            last_autosave_check: Instant::now(),
            last_sram_hash: 0,
            autosave_busy: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            loaded_rom: None,
            last_ra_cache_gen: 0,
            last_ra_status: slot_achievements::SyncStatus::Disabled,
            last_ra_lang: slot_store::Language::English,
            bgm: crate::bgm::BgmPlayer::default(),
            tilt_held: [false; 2],
            play_cart: None,
            play_accum_s: 0.0,
            play_unflushed_secs: 0,
            play_new_session: false,
            last_playlog_flush: Instant::now(),
        };
        {
            let apex = session.app.apex_snapshot().clone();
            let seed = session.app.wall_secs().unsigned_abs();
            session.bgm.configure(
                &session.root,
                apex.bgm_enabled,
                apex.bgm_volume,
                apex.bgm_shuffle,
                seed,
            );
        }
        // A game left running comes straight back. Its core loads on its own thread, so start it
        // now and let the card read overlap the rest of the boot. Waiting for the first update
        // left a cold boot (after a power off) idle on the slot for the whole load.
        if session.inserting() {
            session.sync_core();
        }
        session
    }

    pub fn play_sfx(&mut self, sfx: Sfx) {
        let ring = self.sink.ring();
        let rate = ring.sample_rate();
        if rate == 0 {
            return;
        }
        self.mix_sfx(sfx.render(rate));
    }

    /// A clip prepared off-thread, mixed at the current volume when it reaches the screen.
    pub(crate) fn mix_sfx(&mut self, mut samples: Vec<i16>) {
        if samples.is_empty() {
            return;
        }
        crate::audio::volume::apply(&mut samples, self.app.output_volume());
        self.sink.ring().mix(&samples);
    }

    fn play_print_cue(&mut self, cue: Cue) {
        match cue {
            Cue::Buzz => {
                self.play_sfx(Sfx::PrintBuzz);
                let left = Duration::from_secs_f32(Sfx::PrintBuzz.tail());
                self.buzz_ends = Some(Instant::now() + left);
            }
            Cue::Tear => self.play_sfx(Sfx::Tear),
            Cue::BuzzOff => {
                if self
                    .buzz_ends
                    .take()
                    .is_some_and(|end| Instant::now() < end)
                {
                    self.sink.ring().hush();
                }
            }
        }
    }

    pub fn audio_queued(&self) -> usize {
        self.sink.ring().queued_frames()
    }

    pub fn audio_ring(&self) -> std::sync::Arc<Ring> {
        self.sink.ring()
    }

    pub fn close_audio(&mut self) {
        self.flush_playtime();
        self.sink.close();
    }

    pub fn rumble(&mut self, strength: u16) {
        let scaled = if let Some(root) = self.app.root() {
            self.apex_cache
                .lock()
                .map(|mut c| c.get(root).rumble_level.scale(strength))
                .unwrap_or(strength)
        } else {
            strength
        };
        if scaled == self.motor {
            return;
        }
        self.motor = scaled;
        self.app.set_rumble(scaled);
    }

    /// Fires a crisp haptic tick (`ms`) when `menu_haptics` and device rumble are enabled.
    pub fn trigger_haptic_ms(&mut self, ms: u64, strength: u16) {
        if !self.app.apex_snapshot().menu_haptics || !self.app.rumble_enabled() {
            return;
        }
        self.haptic_until = Some(Instant::now() + Duration::from_millis(ms));
        self.rumble(strength);
    }

    /// Fires a crisp 25 ms haptic tick (e.g. on RetroAchievement unlock) when `menu_haptics` is on.
    pub fn trigger_haptic_tick(&mut self) {
        self.trigger_haptic_ms(25, 0x9000);
    }

    pub fn prefetching(&self) -> Option<&std::path::Path> {
        self.prefetch.reading()
    }

    pub fn core_rumble(&self) -> Option<&Rumble> {
        self.emu.as_ref().map(EmuHandle::rumble)
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn take_achievement_notice(&self) -> Option<slot_achievements::Notice> {
        self.achievements.take_notice()
    }

    pub fn achievement_flush_ready(&self) -> bool {
        self.achievements.flush_ready()
    }

    pub fn achievement_sync_progress(&self) -> Option<u8> {
        self.achievements.sync_progress()
    }

    pub fn achievement_sync_pending(&self) -> bool {
        self.achievements.sync_pending()
    }

    pub fn achievement_cache_generation(&self) -> u64 {
        self.achievements.cache_generation()
    }

    pub fn achievement_sync_status(&self) -> slot_achievements::SyncStatus {
        self.achievements.sync_status()
    }

    pub fn ring(&self) -> std::sync::Arc<crate::audio::Ring> {
        self.sink.ring()
    }

    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    pub fn emu(&self) -> Option<&EmuHandle> {
        self.emu.as_ref()
    }

    pub fn set_driven(&mut self, driven: bool) {
        self.driven = driven;
        if let Some(emu) = &self.emu {
            emu.set_driven(driven);
        }
    }

    pub fn cpu_governor(&self) -> slot_power::CpuGovernor {
        let running = self.emu.is_some() && !self.core_paused();
        let platform = self.app.playing_platform();
        let base = governor_for(self.app.core(), platform, running);
        // Never use Powersave (pins H700 to 480 MHz = 23 fps!). Balanced uses schedutil/perf;
        // MaxPerformance forces performance. Read atomically with zero locks/frame.
        match self
            .cached_power_profile
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            2 => slot_power::CpuGovernor::Performance,
            1 => slot_power::CpuGovernor::Schedutil,
            _ => base,
        }
    }

    pub fn frame_clock(&self) -> crate::pacing::FrameClock {
        self.emu
            .as_ref()
            .filter(|emu| emu.locked())
            .map_or_else(crate::pacing::FrameClock::default, EmuHandle::frame_clock)
    }

    pub fn step_emulator(&self, timeout: Duration) -> bool {
        self.emu.as_ref().is_some_and(|emu| {
            if crate::ds_view::playing(self) {
                emu.step_ahead(timeout)
            } else {
                emu.tick();
                !emu.wait_frame(timeout) && emu.locked()
            }
        })
    }

    pub fn frame(&self) -> Option<FrameRef> {
        self.emu.as_ref().and_then(|e| e.latest_frame())
    }

    pub fn core_settling(&self) -> bool {
        self.opening.is_some()
            || self
                .emu
                .as_ref()
                .is_some_and(|e| e.state() == CoreState::Loading)
    }

    pub fn has_core(&self) -> bool {
        self.emu.is_some() || self.opening.is_some()
    }

    pub fn frame_ready(&self) -> bool {
        self.emu.as_ref().is_some_and(EmuHandle::frame_ready)
    }

    /// How many cores have been started: a new one's frames are a new picture.
    pub fn launches(&self) -> u64 {
        self.launches
    }

    pub fn frames_published(&self) -> u64 {
        self.emu.as_ref().map_or(0, EmuHandle::published_count)
    }

    pub fn observed_speed(&self) -> Option<Speed> {
        self.emu.as_ref().map(EmuHandle::observed_speed)
    }

    pub fn frames_taken(&self) -> u64 {
        self.emu.as_ref().map_or(0, EmuHandle::frames_taken)
    }

    pub fn game_visible(&self) -> bool {
        self.app.game_visible()
    }

    pub fn feed(&mut self, events: impl IntoIterator<Item = RawEvent>, now: Millis) {
        let mut actions = Vec::new();
        let latched = self.gestures.ff_latched();
        self.gestures.set_context(self.app.input_context());
        let mut entries = self.app.binding_table().entries();
        if self.app.wants_plain_buttons() {
            entries.retain(|e| e.action != Action::MenuButton || e.chord.modifier.is_some());
        }
        if self.app.restart_chord() {
            entries.insert(
                0,
                Entry {
                    chord: Chord {
                        modifier: Some(Mod::Select),
                        button: Btn::Start,
                    },
                    action: Action::Restart,
                    contexts: Contexts::ALL,
                },
            );
        }
        if self.app.repair_offered() {
            let chord = Chord {
                modifier: Some(Mod::Select),
                button: Btn::Start,
            };
            entries.insert(
                0,
                Entry {
                    chord,
                    action: Action::RepairCard,
                    contexts: Contexts::ALL,
                },
            );
        }
        if self.entries != entries {
            self.gestures.set_entries(entries.clone());
            self.entries = entries;
        }
        for ev in events {
            if self.app.capturing() {
                match ev {
                    RawEvent::Down(b) => self.captured.push(b),
                    RawEvent::Up(b) => self.captured.retain(|x| *x != b),
                }
                self.gestures.observe(ev);
                self.app.capture_input(ev);
                continue;
            }
            if let RawEvent::Up(b) = ev {
                if let Some(at) = self.captured.iter().position(|x| *x == b) {
                    self.captured.remove(at);
                    self.gestures.observe(ev);
                    continue;
                }
            }
            match ev {
                RawEvent::Down(Btn::L2) => self.tilt_held[0] = true,
                RawEvent::Up(Btn::L2) => self.tilt_held[0] = false,
                RawEvent::Down(Btn::R2) => self.tilt_held[1] = true,
                RawEvent::Up(Btn::R2) => self.tilt_held[1] = false,
                _ => {}
            }
            if self.app.apex_snapshot().tilt_buttons
                && self.playing()
                && matches!(
                    ev,
                    RawEvent::Down(Btn::L2 | Btn::R2) | RawEvent::Up(Btn::L2 | Btn::R2)
                )
            {
                self.gestures.observe(ev);
                continue;
            }
            actions.extend(self.gestures.feed(ev, now));
        }
        actions.extend(self.gestures.tick(now));
        if !latched && self.app.in_game_menu().is_some() {
            actions.extend(self.gestures.drop_ff_latch());
        }
        for action in actions {
            self.act(action);
        }
        self.sync_pad();
    }

    fn sync_pad(&mut self) {
        for btn in self.app.taken_buttons() {
            self.pad.apply(Action::GbaUp(btn));
        }
        if let Some(emu) = &self.emu {
            let mask = self.pad.mask(&self.app.controls());
            if trace() && mask.0 != self.sent {
                eprintln!("slot: pad {:#06x}", mask.0);
            }
            self.sent = mask.0;
            emu.set_input(mask);
            let tx = if self.app.apex_snapshot().tilt_buttons && self.playing() {
                (self.tilt_held[1] as i8 - self.tilt_held[0] as i8) as f32
            } else {
                0.0
            };
            emu.set_tilt(tx, 0.0);
        }
    }

    fn bridge_link(&mut self, f: impl FnOnce(&mut App)) {
        let had_link = self.app.link_active();
        f(&mut self.app);
        if had_link && !self.app.link_active() {
            if let Some(emu) = &self.emu {
                emu.end_link();
            }
        }
    }

    fn act(&mut self, action: Action) {
        if trace() {
            eprintln!("slot: {action:?} in {:?}", self.app.phase());
        }
        let menu_open = self.app.in_game_menu().is_some();
        match action {
            Action::RewindStart if !menu_open => self.rewinding = true,
            Action::RewindStop => self.rewinding = false,
            Action::FfStart if !menu_open => self.fast = true,
            Action::FfStop => self.fast = false,
            _ => {}
        }
        let menu = self.overlaid();
        let in_ui_nav = menu
            || matches!(
                self.app.phase(),
                Phase::Shelf | Phase::QuickMenu { .. } | Phase::Polaroids { .. }
            );
        self.bridge_link(|app| app.apply(action));
        if matches!(
            action,
            Action::ShelfLeft
                | Action::ShelfRight
                | Action::PreviousShelf
                | Action::NextShelf
                | Action::QuickMenu
                | Action::GameMenu
                | Action::MenuButton
                | Action::Insert
                | Action::Eject
        ) || (in_ui_nav
            && matches!(
                action,
                Action::GbaDown(Btn::Up | Btn::Down | Btn::Left | Btn::Right | Btn::A | Btn::B)
            ))
        {
            self.trigger_haptic_ms(12, 0x4800);
        }
        if matches!(
            action,
            Action::VolumeUp | Action::VolumeDown | Action::MuteToggle
        ) {
            if let Some(emu) = &self.emu {
                emu.set_volume(self.app.output_volume());
            }
        }
        if menu || self.overlaid() {
            self.pad.clear();
        } else if self.app.takes_from_the_game(action) {
            if let Action::GbaDown(btn) | Action::GbaUp(btn) = action {
                self.pad.apply(Action::GbaUp(btn));
            }
        } else {
            self.pad.apply(action);
        }
        self.sync_rumble();
    }

    pub fn update(&mut self, dt: f32) {
        self.bridge_link(|app| app.update(dt));
        let up = self.app.wifi_up();
        if up && !self.wifi_up {
            self.achievements.network_available();
        }
        self.wifi_up = up;
        self.sink.hold_open(self.app.headphones());
        if let Some(emu) = &self.emu {
            emu.set_volume(self.app.output_volume());
        }
        if let Some((client_id, transport)) = self.app.take_link_transport() {
            let live = crate::core::links_live(self.app.core());
            match &self.emu {
                Some(emu) => match (self.app.link_player(), live) {
                    (Some(player), _) => emu.begin_cable(player, transport),
                    (None, true) => emu.begin_live_link(client_id, transport),
                    (None, false) => emu.begin_link(client_id, transport),
                },
                None => eprintln!("slot: link: a transport arrived with no core to run it"),
            }
        }
        let mut repaint = false;
        if let Some(p) = self.app.take_gb_colors() {
            if let Some(emu) = &self.emu {
                for (key, value) in crate::core::palette_options(self.app.core(), p) {
                    emu.set_option(key, value);
                }
                repaint = true;
            }
        }
        if self.app.take_colour_correction().is_some() {
            // Color correction runs in the GPU shader pass with a balanced matrix instead of
            // the cores' overly aggressive unlit AGB/GBC color crush; keep repaint = true so
            // paused games redraw immediately when the setting changes.
            if let Some(emu) = &self.emu {
                if let Some((key, value)) =
                    crate::core::colour_option(self.app.core(), self.app.playing_platform(), false)
                {
                    emu.set_option(key, value);
                }
                repaint = true;
            }
        }
        if let Some(codes) = self.app.take_cheat_codes() {
            if let Some(emu) = &self.emu {
                emu.set_cheats(codes);
            }
        }
        let sunlight = crate::core::sunlight_option(self.app.core()).zip(self.app.sunlight());
        if let (Some((key, level)), Some(emu)) = (sunlight, &self.emu) {
            if self.sunlight_sent != Some(level) {
                emu.set_option(key, &level.to_string());
                self.sunlight_sent = Some(level);
            }
        }
        if repaint && self.held() && !self.app.link_active() {
            if let Some(emu) = &self.emu {
                emu.refresh();
            }
        }
        if let Some((stem, serial)) = self.app.take_link_reload() {
            self.reload_for_link(&stem, serial);
        }
        if self.app.link_active() {
            if self.emu.as_ref().is_some_and(EmuHandle::bios_mismatch) {
                self.bridge_link(|app| app.bios_mismatch());
            } else if self.emu.as_ref().is_some_and(EmuHandle::peer_ended) {
                self.bridge_link(|app| app.peer_ended());
            } else if self.emu.as_ref().is_some_and(EmuHandle::link_lost) {
                self.app.peer_lost();
            }
        }
        let bgm_active = matches!(self.app.phase(), Phase::Shelf | Phase::QuickMenu { .. })
            && !self.has_core()
            && !self.dozing();
        self.sink.ring().set_awake(
            self.app.expects_sound() || (bgm_active && self.app.apex_snapshot().bgm_enabled),
        );
        if let Some(sfx) = self.app.take_sfx() {
            self.play_sfx(sfx);
        }
        for cue in self.app.take_print_cues() {
            self.play_print_cue(cue);
        }
        self.bgm.pump(
            &self.sink.ring(),
            bgm_active,
            self.app.output_volume(),
            self.app.wall_secs().unsigned_abs(),
        );
        self.sync_core();
        self.sync_reload();
        if !self.has_core() {
            for action in self.gestures.drop_ff_latch() {
                self.act(action);
            }
        }
        let ready = self.emu.as_ref().is_some_and(EmuHandle::has_published);
        if ready && !self.app.game_ready() {
            launch("first frame shown");
        }
        self.app.set_game_ready(ready);
        self.sync_speed();
        self.sync_apex_live();
        self.sync_achievements_live();
        self.sync_rewind_hud();
        self.sync_ff_hud();
        self.sync_rumble();
        self.sync_autosave_sram();
        self.sync_playtime(dt);
        self.sync_pad();
        let now = self.app.now();
        self.prefetch.browse(self.app.browsed_rom(), now);
    }

    fn sync_rumble(&mut self) {
        if let Some(until) = self.haptic_until {
            if Instant::now() < until {
                return self.rumble(0x9000);
            }
            self.haptic_until = None;
        }
        let asked = match &self.emu {
            Some(emu) if self.playing() && self.app.rumble_enabled() => emu.rumble().strength(),
            _ => {
                self.pulse = None;
                return self.rumble(0);
            }
        };
        let now = self.app.now();
        let want = match (asked, self.pulse) {
            (0, Some((at, strength))) if now.saturating_sub(at) < RUMBLE_MIN_MS => strength,
            (0, _) => {
                self.pulse = None;
                0
            }
            (asked, Some((at, _))) => {
                self.pulse = Some((at, asked));
                if now.saturating_sub(at) < RUMBLE_MAX_MS {
                    asked
                } else {
                    0
                }
            }
            (asked, None) => {
                self.pulse = Some((now, asked));
                asked
            }
        };
        self.rumble(want);
    }

    fn sync_ff_hud(&mut self) {
        let ff = match (self.actually_fast_forwarding(), self.gestures.ff_latched()) {
            (false, _) => FfState::Off,
            (true, false) => FfState::Held,
            (true, true) => FfState::Latched,
        };
        self.app.set_ff(ff);
    }

    fn sync_rewind_hud(&mut self) {
        let fill = self
            .actually_rewinding()
            .then(|| self.emu.as_ref().map(EmuHandle::rewind_fill))
            .flatten();
        match fill {
            Some(fill) => self.app.show_rewind(fill),
            None => self.app.hide_rewind(),
        }
    }

    fn actually_rewinding(&self) -> bool {
        self.rewinding && self.playing() && self.app.may_rewind()
    }

    fn actually_fast_forwarding(&self) -> bool {
        self.fast && self.playing() && self.app.may_fast_forward()
    }

    fn inserting(&self) -> bool {
        matches!(self.app.phase(), Phase::Inserting { .. })
    }

    fn showing_polaroids(&self) -> bool {
        matches!(self.app.phase(), Phase::Polaroids { .. })
    }

    fn overlaid(&self) -> bool {
        self.showing_polaroids() || self.held()
    }

    /// Menus and shutdown can pause the game while its phase remains Playing.
    fn playing(&self) -> bool {
        matches!(self.app.phase(), Phase::Playing { .. }) && !self.held()
    }

    fn held(&self) -> bool {
        self.app.game_menu_open()
            || self.app.in_game_menu().is_some()
            || self.app.repair_prompt()
            || self.app.shutting_down()
            || self.app.invite_card().is_some()
    }

    fn dozing(&self) -> bool {
        matches!(self.app.phase(), Phase::Doze { .. })
    }

    fn ejecting(&self) -> bool {
        matches!(self.app.phase(), Phase::Ejecting { .. })
    }

    fn core_paused(&self) -> bool {
        self.inserting()
            || self.ejecting()
            || self.showing_polaroids()
            || self.dozing()
            || (self.held() && !self.app.link_active())
    }

    fn sync_speed(&self) {
        if let Some(emu) = &self.emu {
            emu.set_fast_quarters(u32::from(self.app.ff_speed()));
            emu.set_ff_sound(self.app.ff_sound());
            emu.set_speed(if self.core_paused() {
                Speed::Paused
            } else if self.actually_fast_forwarding() {
                Speed::Fast
            } else {
                Speed::Normal
            });
            emu.set_rewinding(self.actually_rewinding());
            emu.set_rewind_recording(self.app.records_rewind());
        }
    }

    fn no_core() -> bool {
        std::env::var_os("SLOT_NO_CORE").is_some_and(|v| v != "0")
    }

    fn sync_core(&mut self) {
        if Self::no_core() {
            return;
        }
        let stem = match self.app.phase() {
            Phase::Shelf => {
                if self.emu.is_some() {
                    self.flush_playtime();
                }
                self.opening = None;
                self.emu = None;
                return;
            }
            Phase::Inserting { cart, .. } => cart.clone(),
            _ => return,
        };
        if self.emu.is_none() && self.opening.is_none() {
            let (_, serial) = self.app.link_mode(&stem);
            self.spawn_core(&stem, serial);
        }
        if !self.finish_opening() {
            return;
        }
        match self.emu.as_ref().map(EmuHandle::state) {
            Some(CoreState::Loading) => {}
            Some(CoreState::Ready) => {
                if let (true, Some(emu)) = (self.app.palette_live(), &self.emu) {
                    for (key, value) in
                        crate::core::palette_options(self.app.core(), self.app.core_gb_colors())
                    {
                        emu.set_option(key, value);
                    }
                }
                self.app.on_core_ready()
            }
            Some(CoreState::Failed) | None => {
                self.emu = None;
                self.app.on_core_failed();
            }
        }
    }

    fn spawn_core(&mut self, stem: &str, serial: &'static str) {
        let Some((rom, platform)) = self
            .app
            .seated_cart()
            .filter(|c| c.stem == stem)
            .map(|c| (c.rom.clone(), c.platform))
        else {
            return;
        };
        let own = slot_store::core_for_platform(&self.root, stem, platform, self.app.gb_core());
        let core = self
            .app
            .link_core()
            .filter(|c| c.runs(platform))
            .unwrap_or(own);
        let switched = core != own;
        launch(&format!("opening {stem} on {}", core.as_str()));
        self.app.set_core(core);
        self.app.set_platform(platform);
        self.app
            .set_video_mode(crate::video_mode::video_mode_for(&self.root, stem));
        self.app.set_link_loaded(serial);
        let root = self.root.clone();
        let stem = stem.to_owned();
        let clean = self.app.starting_clean() || switched;
        let player = self.app.link_player();
        let chosen = self.app.core_gb_colors();
        let colour = false;
        let join = std::thread::Builder::new()
            .name("slot-open".into())
            .spawn(move || {
                let resume = match clean {
                    true => Ok(None),
                    false => persist::read_resume(&root, platform, core, &stem),
                };
                launch("resume state read");
                let palette = crate::core::palette_for(chosen, platform, &rom, player);
                let mut opened = open_core(&root, core, platform, serial, colour, palette, player);
                crate::core::apply_game_boy_player(&mut *opened.core, core, platform, &rom);
                launch("core opened");
                let sav = persist::read_sav(&root, platform, &stem);
                launch("save read");
                // Enable cheats on mGBA, arqGBA, and Gambatte (GB/GBC). gpSP rejects encrypted codes.
                let cheats = match core {
                    Core::Mgba | Core::Armgba | Core::Gambatte => {
                        crate::cheats::load(&root, platform, &stem, &rom)
                    }
                    Core::Gpsp => Vec::new(),
                    #[cfg(feature = "nds")]
                    Core::Dsperate => Vec::new(),
                };
                launch("cheats read");
                Loaded {
                    opened,
                    rom,
                    platform,
                    player,
                    palette_live: palette.is_some(),
                    sav,
                    resume,
                    cheats,
                    switched,
                }
            })
            .ok();
        self.opening = join.map(|join| Opening { join: Some(join) });
    }

    fn finish_opening(&mut self) -> bool {
        let Some(opening) = &mut self.opening else {
            return true;
        };
        if !opening.join.as_ref().is_some_and(JoinHandle::is_finished) {
            return false;
        }
        let loaded = opening.join.take().and_then(|j| j.join().ok());
        self.opening = None;
        let Some(loaded) = loaded else {
            return true;
        };
        self.app.set_palette_live(loaded.palette_live);
        self.app.set_named_core(loaded.opened.named);
        let ring = self.sink.ring();
        let sav = self.app.card_read("save", loaded.sav);
        let resume = self.app.card_read("resume", loaded.resume);
        let (sav_unread, resume_unread) = (sav.is_none(), resume.is_none());
        let core = if loaded.opened.named && loaded.player.is_none() {
            self.achievements.wrap(loaded.opened.core)
        } else {
            loaded.opened.core
        };
        let ra_lang = self.app.apex_snapshot().language;
        let ra_status = self.achievements.sync_status();
        let ra_cache_gen = self.achievements.cache_generation();
        let ra_rows = self
            .app
            .root()
            .map(|root| build_achievement_rows(root, &loaded.rom, ra_status, ra_lang));
        self.loaded_rom = Some(loaded.rom.clone());
        self.last_ra_cache_gen = ra_cache_gen;
        self.last_ra_status = ra_status;
        self.last_ra_lang = ra_lang;
        let (core, rom, sav, resume) = (core, loaded.rom, sav.flatten(), resume.flatten());
        let load_rom = match (self.app.root(), loaded.player.is_none()) {
            (Some(root), true) => {
                let soft_patch = self
                    .apex_cache
                    .lock()
                    .map(|mut c| c.get(root).soft_patch)
                    .unwrap_or(true);
                if soft_patch {
                    crate::soft_patch::resolve_patched_rom(
                        root,
                        loaded.platform,
                        self.app.seated_cart().map_or("", |c| c.stem.as_str()),
                        &rom,
                    )
                } else {
                    rom
                }
            }
            _ => rom,
        };
        self.last_sram_hash = sav.as_deref().map_or(0, fnv1a_64);
        self.last_autosave_check = Instant::now();
        let emu = match loaded.player.filter(|_| loaded.platform == Platform::Gba) {
            Some(p) => EmuHandle::spawn_linked(core, load_rom, ring, sav, resume, p),
            None => EmuHandle::spawn(core, load_rom, ring, sav, resume),
        };
        if sav_unread {
            emu.refuse_save_ram();
        }
        if resume_unread || loaded.switched {
            emu.refuse_resume();
        }
        // slot.apex: apply rewind speed/buffer & audio DSP settings from Config/apex.state.
        if let Some(root) = self.app.root() {
            let apex = self
                .apex_cache
                .lock()
                .map(|mut c| c.get(root).clone())
                .unwrap_or_else(|_| slot_store::read_apex_state(root));
            self.seen_apex_gen.store(
                slot_store::apex_state_generation(),
                std::sync::atomic::Ordering::Release,
            );
            self.cached_power_profile.store(
                match apex.power_profile {
                    slot_store::PowerProfile::MaxPerformance => 2,
                    slot_store::PowerProfile::MaxBattery => 1,
                    slot_store::PowerProfile::Balanced => 0,
                },
                std::sync::atomic::Ordering::Relaxed,
            );
            emu.set_rewind_speed(apex.rewind_speed);
            emu.set_rewind_budget_mb(apex.rewind_buffer.mb() as u8);
            let mono = crate::audio::MonoMode::parse(&apex.mono_mode)
                .unwrap_or_default()
                .active(self.app.headphones() || crate::bt::active_audio_mac().is_some());
            let eq = crate::audio::SpeakerEq::parse(&apex.speaker_eq).unwrap_or_default();
            let boost = crate::audio::VolumeBoost::parse(&apex.volume_boost).unwrap_or_default();
            emu.set_audio_dsp(mono, eq, boost);
        }
        if let Some(ra_rows) = ra_rows {
            self.app.set_achievement_rows(ra_rows);
        }
        let codes = crate::cheats::codes(&loaded.cheats);
        if !codes.is_empty() {
            emu.set_cheats(codes);
        }
        self.app.set_cheats(loaded.cheats);
        self.app.set_resume_unread(resume_unread || loaded.switched);
        emu.set_volume(self.app.output_volume());
        emu.set_driven(self.driven);
        self.app.set_snapshot(Box::new(emu.snapshot()));
        self.emu = Some(emu);
        self.launches += 1;
        self.sunlight_sent = None;
        if let Some(cart) = self.app.seated_cart() {
            let next = (cart.platform, cart.stem.clone());
            if self.play_cart.as_ref() != Some(&next) {
                self.flush_playtime();
                self.play_cart = Some(next);
                self.play_accum_s = 0.0;
                self.play_unflushed_secs = 0;
                self.play_new_session = true;
                self.last_playlog_flush = Instant::now();
            }
        }
        true
    }

    fn sync_playtime(&mut self, dt: f32) {
        if self.playing() && self.emu.is_some() {
            self.play_accum_s += f64::from(dt.clamp(0.0, 0.25));
            let whole = self.play_accum_s.floor() as u64;
            if whole > 0 {
                self.play_accum_s -= whole as f64;
                self.play_unflushed_secs = self.play_unflushed_secs.saturating_add(whole);
            }
            if self.play_unflushed_secs >= 60
                && self.last_playlog_flush.elapsed() >= Duration::from_secs(60)
            {
                self.flush_playtime();
            }
        }
    }

    pub fn flush_playtime(&mut self) {
        let secs = self.play_unflushed_secs;
        if secs == 0 {
            return;
        }
        let Some((platform, stem)) = self.play_cart.clone() else {
            return;
        };
        self.play_unflushed_secs = 0;
        self.last_playlog_flush = Instant::now();
        let now_epoch = self.app.wall_secs().max(0) as u64;
        let is_new = std::mem::replace(&mut self.play_new_session, false);
        let mut log = crate::playtime::PlayLog::load(&self.root);
        if is_new {
            log.record(platform, &stem, secs, now_epoch);
        } else {
            let key = crate::playtime::PlayLog::key(platform, &stem);
            match log.games.get_mut(&key) {
                Some(entry) => {
                    entry.total_secs = entry.total_secs.saturating_add(secs);
                    entry.last_played = entry.last_played.max(now_epoch);
                }
                None => log.record(platform, &stem, secs, now_epoch),
            }
        }
        log.save(&self.root);
    }

    /// Every 60s during single-player play, checks if battery SRAM changed and atomically
    /// checkpoints `.sav` on a background thread so power loss or hard resets never lose progress.
    fn sync_autosave_sram(&mut self) {
        const AUTOSAVE_PERIOD: Duration = Duration::from_secs(60);
        if self.last_autosave_check.elapsed() < AUTOSAVE_PERIOD {
            return;
        }
        self.last_autosave_check = Instant::now();
        if self.app.link_active()
            || self
                .autosave_busy
                .load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        let (Some(root), Some(emu), Some(cart)) =
            (self.app.root(), self.emu.as_ref(), self.app.seated_cart())
        else {
            return;
        };
        let enabled = self
            .apex_cache
            .lock()
            .map(|mut c| c.get(root).auto_save_sram)
            .unwrap_or(true);
        if !enabled {
            return;
        }
        use crate::persist::Snapshot;
        let snap = emu.snapshot();
        if !snap.save_ram_trusted() {
            return;
        }
        let Some(sram) = snap.save_ram().filter(|b| !b.is_empty()) else {
            return;
        };
        let hash = fnv1a_64(&sram);
        if hash == self.last_sram_hash {
            return;
        }
        self.last_sram_hash = hash;
        let root_buf = root.to_path_buf();
        let platform = cart.platform;
        let stem = cart.stem.clone();
        let busy = self.autosave_busy.clone();
        busy.store(true, std::sync::atomic::Ordering::Release);
        let _ = std::thread::Builder::new()
            .name("slot-autosav".into())
            .spawn(move || {
                let _ = persist::write_sav(&root_buf, platform, &stem, &sram);
                busy.store(false, std::sync::atomic::Ordering::Release);
            });
    }

    /// Applies live `ApexState` edits (power profile, Audio DSP, Rewind speed) ONLY when
    /// `APEX_GEN` actually changes — zero locks and zero work per frame.
    fn sync_apex_live(&mut self) {
        let cur_gen = slot_store::apex_state_generation();
        if self
            .seen_apex_gen
            .load(std::sync::atomic::Ordering::Acquire)
            == cur_gen
        {
            return;
        }
        let Some(root) = self.app.root() else {
            return;
        };
        let Ok(mut cache) = self.apex_cache.lock() else {
            return;
        };
        let apex = cache.get(root).clone();
        self.seen_apex_gen
            .store(cur_gen, std::sync::atomic::Ordering::Release);
        self.cached_power_profile.store(
            match apex.power_profile {
                slot_store::PowerProfile::MaxPerformance => 2,
                slot_store::PowerProfile::MaxBattery => 1,
                slot_store::PowerProfile::Balanced => 0,
            },
            std::sync::atomic::Ordering::Relaxed,
        );
        self.app.set_apex_snapshot(apex.clone());
        self.bgm.configure(
            &self.root,
            apex.bgm_enabled,
            apex.bgm_volume,
            apex.bgm_shuffle,
            self.app.wall_secs().unsigned_abs(),
        );
        self.bgm.reload_tracks(&self.root);
        if let Some(emu) = self.emu.as_ref() {
            emu.set_rewind_speed(apex.rewind_speed);
            let mono = crate::audio::MonoMode::parse(&apex.mono_mode)
                .unwrap_or_default()
                .active(self.app.headphones() || crate::bt::active_audio_mac().is_some());
            let eq = crate::audio::SpeakerEq::parse(&apex.speaker_eq).unwrap_or_default();
            let boost = crate::audio::VolumeBoost::parse(&apex.volume_boost).unwrap_or_default();
            emu.set_audio_dsp(mono, eq, boost);
        }
    }

    fn sync_achievements_live(&mut self) {
        let Some(rom) = self.loaded_rom.as_deref() else {
            return;
        };
        let Some(root) = self.app.root() else {
            return;
        };
        let cache_gen = self.achievements.cache_generation();
        let status = self.achievements.sync_status();
        let lang = self.app.apex_snapshot().language;
        if cache_gen == self.last_ra_cache_gen
            && status == self.last_ra_status
            && lang == self.last_ra_lang
        {
            return;
        }
        self.last_ra_cache_gen = cache_gen;
        self.last_ra_status = status;
        self.last_ra_lang = lang;
        let rows = build_achievement_rows(root, rom, status, lang);
        self.app.set_achievement_rows(rows);
    }

    fn reload_for_link(&mut self, stem: &str, serial: &'static str) {
        eprintln!("slot: link: loading {stem} again with gpsp_serial={serial}");
        if self.emu.is_some() {
            self.app.flush_resume();
        }
        self.opening = None;
        self.emu = None;
        self.spawn_core(stem, serial);
        self.reloading = true;
    }

    fn sync_reload(&mut self) {
        if !self.reloading || !self.finish_opening() {
            return;
        }
        match self.emu.as_ref().map(EmuHandle::state) {
            Some(CoreState::Loading) => {}
            Some(CoreState::Ready) => {
                self.reloading = false;
                self.app.link_reload_done();
            }
            Some(CoreState::Failed) | None => {
                self.reloading = false;
                self.emu = None;
                self.app.link_reload_failed();
                if let Some((stem, serial)) = self.app.take_link_reload() {
                    self.reload_for_link(&stem, serial);
                }
            }
        }
    }
}

struct Loaded {
    opened: Opened,
    rom: PathBuf,
    platform: Platform,
    player: Option<u8>,
    palette_live: bool,
    sav: std::io::Result<Option<Vec<u8>>>,
    resume: std::io::Result<Option<Vec<u8>>>,
    cheats: Vec<crate::cheats::Cheat>,
    switched: bool,
}

struct Opening {
    join: Option<JoinHandle<Loaded>>,
}

impl Drop for Opening {
    fn drop(&mut self) {
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

pub(crate) fn trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SLOT_TRACE").is_some())
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn launch(step: &str) {
    eprintln!("slot: launch: {step} at {:.1} ms", crate::boot_time::ms());
}

fn build_achievement_rows(
    root: &std::path::Path,
    rom: &std::path::Path,
    status: slot_achievements::SyncStatus,
    lang: slot_store::Language,
) -> Vec<(String, String)> {
    let es = lang == slot_store::Language::Spanish;
    let status_label = match (status, es) {
        (slot_achievements::SyncStatus::Disabled, true) => "Desactivado",
        (slot_achievements::SyncStatus::Syncing, true) => "Sincronizando",
        (slot_achievements::SyncStatus::Ready, true) => "Listo",
        (slot_achievements::SyncStatus::Offline, true) => "Sin conexión",
        (slot_achievements::SyncStatus::Attention, true) => "Revisar cuenta",
        (slot_achievements::SyncStatus::Disabled, false) => "Disabled",
        (slot_achievements::SyncStatus::Syncing, false) => "Syncing",
        (slot_achievements::SyncStatus::Ready, false) => "Ready",
        (slot_achievements::SyncStatus::Offline, false) => "Offline",
        (slot_achievements::SyncStatus::Attention, false) => "Check account",
    };
    let Some((user, enabled)) = slot_achievements::configured_username(root) else {
        return if es {
            vec![
                ("Cuenta no configurada".to_string(), String::new()),
                ("Abre Gamebit → Logros".to_string(), String::new()),
            ]
        } else {
            vec![
                ("Account not configured".to_string(), String::new()),
                ("Open Gamebit → Achievements".to_string(), String::new()),
            ]
        };
    };
    if !enabled {
        return if es {
            vec![
                (user, "Desactivado".to_string()),
                ("Actívalo en Gamebit → Logros".to_string(), String::new()),
            ]
        } else {
            vec![
                (user, "Disabled".to_string()),
                (
                    "Enable in Gamebit → Achievements".to_string(),
                    String::new(),
                ),
            ]
        };
    }
    if let Some(prog) = slot_achievements::load_game_progress_for_rom(root, rom) {
        if prog.game_id == 0 {
            return vec![
                (user, status_label.to_string()),
                (
                    if es {
                        "Sin logros para esta ROM"
                    } else {
                        "No achievements for this ROM"
                    }
                    .to_string(),
                    String::new(),
                ),
            ];
        }
        let mut rows = Vec::with_capacity(prog.entries.len() + 1);
        rows.push((
            format!(
                "{user} · {}/{} ({} pts)",
                prog.earned_count, prog.total_count, prog.earned_points
            ),
            status_label.to_string(),
        ));
        for a in prog.entries {
            let badge = if a.unlocked {
                format!("OK · {}p", a.points)
            } else {
                format!("{}p", a.points)
            };
            rows.push((a.title, badge));
        }
        return rows;
    }
    vec![
        (user, status_label.to_string()),
        (
            if es {
                "Conecta Wi-Fi para sincronizar"
            } else {
                "Connect Wi-Fi to sync"
            }
            .to_string(),
            String::new(),
        ),
        (
            if es {
                "Funciona sin conexión después"
            } else {
                "Works offline afterward"
            }
            .to_string(),
            String::new(),
        ),
    ]
}

fn governor_for(core: Core, platform: Platform, running: bool) -> slot_power::CpuGovernor {
    use slot_power::CpuGovernor::{Performance, Schedutil};
    match core {
        Core::Mgba if running && platform.hardware() == Platform::Gba => Performance,
        Core::Mgba | Core::Gpsp | Core::Gambatte | Core::Armgba => Schedutil,
        #[cfg(feature = "nds")]
        Core::Dsperate => Schedutil,
    }
}

#[cfg(test)]
mod governor_tests {
    use super::*;
    use slot_power::CpuGovernor::{Performance, Schedutil};

    #[test]
    fn only_running_mgba_gba_uses_performance() {
        for (core, platform, expected) in [
            (Core::Mgba, Platform::Gba, Performance),
            (Core::Mgba, Platform::Gbav, Performance),
            (Core::Mgba, Platform::Gb, Schedutil),
            (Core::Mgba, Platform::Gbc, Schedutil),
            (Core::Gpsp, Platform::Gba, Schedutil),
            (Core::Armgba, Platform::Gba, Schedutil),
            (Core::Armgba, Platform::Gbav, Schedutil),
            (Core::Armgba, Platform::Gb, Schedutil),
            (Core::Armgba, Platform::Gbc, Schedutil),
        ] {
            assert_eq!(governor_for(core, platform, true), expected);
            assert_eq!(governor_for(core, platform, false), Schedutil);
        }
    }
}
