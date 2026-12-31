//! Extended `slot.apex` settings persisted in `Config/apex.state`.
//!
//! Kept separate from `Config/slot.state` so upstream `slot.state` remains 100% backward-compatible
//! across upgrades and downgrades.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::atomic::atomic_write;
use crate::config::CONFIG_DIR;

pub const APEX_STATE_FILE: &str = "apex.state";

static APEX_GEN: AtomicU64 = AtomicU64::new(1);

pub fn apex_state_generation() -> u64 {
    APEX_GEN.load(Ordering::Acquire)
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum LedMode {
    #[default]
    Normal,
    NightOff,
}

impl LedMode {
    pub const ALL: [LedMode; 2] = [LedMode::Normal, LedMode::NightOff];

    pub fn key(self) -> &'static str {
        match self {
            LedMode::Normal => "normal",
            LedMode::NightOff => "night",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LedMode::Normal => "Normal",
            LedMode::NightOff => "Night Off",
        }
    }

    pub fn parse(v: &str) -> Option<LedMode> {
        match v {
            "normal" => Some(LedMode::Normal),
            "night" | "off" => Some(LedMode::NightOff),
            _ => None,
        }
    }

    pub fn step(self, _right: bool) -> LedMode {
        match self {
            LedMode::Normal => LedMode::NightOff,
            LedMode::NightOff => LedMode::Normal,
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum BootVideoMode {
    #[default]
    Always,
    ShelfOnly,
    Off,
}

impl BootVideoMode {
    pub const ALL: [BootVideoMode; 3] = [
        BootVideoMode::Always,
        BootVideoMode::ShelfOnly,
        BootVideoMode::Off,
    ];

    pub fn key(self) -> &'static str {
        match self {
            BootVideoMode::Always => "always",
            BootVideoMode::ShelfOnly => "shelf",
            BootVideoMode::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BootVideoMode::Always => "Always",
            BootVideoMode::ShelfOnly => "Shelf Only",
            BootVideoMode::Off => "Off",
        }
    }

    pub fn parse(v: &str) -> Option<BootVideoMode> {
        BootVideoMode::ALL.into_iter().find(|m| m.key() == v)
    }

    pub fn step(self, right: bool) -> BootVideoMode {
        let i = BootVideoMode::ALL
            .iter()
            .position(|m| *m == self)
            .unwrap_or(0);
        BootVideoMode::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum BootVideoVolume {
    #[default]
    MatchSystem,
    Half,
    Muted,
}

impl BootVideoVolume {
    pub const ALL: [BootVideoVolume; 3] = [
        BootVideoVolume::MatchSystem,
        BootVideoVolume::Half,
        BootVideoVolume::Muted,
    ];

    pub fn key(self) -> &'static str {
        match self {
            BootVideoVolume::MatchSystem => "match",
            BootVideoVolume::Half => "half",
            BootVideoVolume::Muted => "muted",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BootVideoVolume::MatchSystem => "Match System",
            BootVideoVolume::Half => "50%",
            BootVideoVolume::Muted => "Muted",
        }
    }

    pub fn scale(self, system_volume: u8) -> u8 {
        match self {
            BootVideoVolume::MatchSystem => system_volume,
            BootVideoVolume::Half => system_volume / 2,
            BootVideoVolume::Muted => 0,
        }
    }

    pub fn parse(v: &str) -> Option<BootVideoVolume> {
        BootVideoVolume::ALL.into_iter().find(|m| m.key() == v)
    }

    pub fn step(self, right: bool) -> BootVideoVolume {
        let i = BootVideoVolume::ALL
            .iter()
            .position(|m| *m == self)
            .unwrap_or(0);
        BootVideoVolume::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum RefreshMode {
    #[default]
    Auto120,
    MatchGame,
    PowerSave60,
}

impl RefreshMode {
    pub const ALL: [RefreshMode; 3] = [
        RefreshMode::Auto120,
        RefreshMode::MatchGame,
        RefreshMode::PowerSave60,
    ];

    pub fn key(self) -> &'static str {
        match self {
            RefreshMode::Auto120 => "120hz",
            RefreshMode::MatchGame => "match",
            RefreshMode::PowerSave60 => "60hz",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RefreshMode::Auto120 => "Auto (120 Hz)",
            RefreshMode::MatchGame => "Match Game (59.7 Hz)",
            RefreshMode::PowerSave60 => "60 Hz (Power Save)",
        }
    }

    pub fn parse(v: &str) -> Option<RefreshMode> {
        RefreshMode::ALL.into_iter().find(|m| m.key() == v)
    }

    pub fn step(self, right: bool) -> RefreshMode {
        let i = RefreshMode::ALL
            .iter()
            .position(|m| *m == self)
            .unwrap_or(0);
        RefreshMode::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum PowerProfile {
    #[default]
    Balanced,
    MaxBattery,
    MaxPerformance,
}

impl PowerProfile {
    pub const ALL: [PowerProfile; 3] = [
        PowerProfile::Balanced,
        PowerProfile::MaxBattery,
        PowerProfile::MaxPerformance,
    ];

    pub fn key(self) -> &'static str {
        match self {
            PowerProfile::Balanced => "balanced",
            PowerProfile::MaxBattery => "battery",
            PowerProfile::MaxPerformance => "performance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PowerProfile::Balanced => "Balanced (Auto)",
            PowerProfile::MaxBattery => "Max Battery",
            PowerProfile::MaxPerformance => "Max Performance",
        }
    }

    pub fn parse(v: &str) -> Option<PowerProfile> {
        PowerProfile::ALL.into_iter().find(|m| m.key() == v)
    }

    pub fn step(self, right: bool) -> PowerProfile {
        let i = PowerProfile::ALL
            .iter()
            .position(|m| *m == self)
            .unwrap_or(0);
        PowerProfile::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum RumbleLevel {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl RumbleLevel {
    pub const ALL: [RumbleLevel; 4] = [
        RumbleLevel::Off,
        RumbleLevel::Low,
        RumbleLevel::Medium,
        RumbleLevel::High,
    ];

    pub fn key(self) -> &'static str {
        match self {
            RumbleLevel::Off => "off",
            RumbleLevel::Low => "low",
            RumbleLevel::Medium => "medium",
            RumbleLevel::High => "high",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RumbleLevel::Off => "Off",
            RumbleLevel::Low => "Low",
            RumbleLevel::Medium => "Medium",
            RumbleLevel::High => "High",
        }
    }

    pub fn scale(self, strength: u16) -> u16 {
        match self {
            RumbleLevel::Off => 0,
            RumbleLevel::Low => strength / 3,
            RumbleLevel::Medium => (strength as u32 * 2 / 3) as u16,
            RumbleLevel::High => strength,
        }
    }

    pub fn parse(v: &str) -> Option<RumbleLevel> {
        RumbleLevel::ALL.into_iter().find(|m| m.key() == v)
    }

    pub fn step(self, right: bool) -> RumbleLevel {
        let i = RumbleLevel::ALL
            .iter()
            .position(|m| *m == self)
            .unwrap_or(2);
        RumbleLevel::ALL[if right { (i + 1) % 4 } else { (i + 3) % 4 }]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Language {
    #[default]
    English,
    Spanish,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Spanish];

    pub fn key(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Spanish => "es",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Spanish => "Español",
        }
    }

    pub fn parse(v: &str) -> Option<Language> {
        match v {
            "es" | "Español" | "spanish" => Some(Language::Spanish),
            "en" | "English" | "english" => Some(Language::English),
            _ => None,
        }
    }

    pub fn step(self, _right: bool) -> Language {
        match self {
            Language::English => Language::Spanish,
            Language::Spanish => Language::English,
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum RewindBufferMb {
    Mb16,
    #[default]
    Mb32,
    Mb64,
}

impl RewindBufferMb {
    pub const ALL: [RewindBufferMb; 3] = [
        RewindBufferMb::Mb16,
        RewindBufferMb::Mb32,
        RewindBufferMb::Mb64,
    ];

    pub fn mb(self) -> u32 {
        match self {
            RewindBufferMb::Mb16 => 16,
            RewindBufferMb::Mb32 => 32,
            RewindBufferMb::Mb64 => 64,
        }
    }

    pub fn bytes(self) -> usize {
        self.mb() as usize * 1024 * 1024
    }

    pub fn parse(v: &str) -> Option<RewindBufferMb> {
        match v {
            "16" => Some(RewindBufferMb::Mb16),
            "32" => Some(RewindBufferMb::Mb32),
            "64" => Some(RewindBufferMb::Mb64),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RewindBufferMb::Mb16 => "16 MB",
            RewindBufferMb::Mb32 => "32 MB",
            RewindBufferMb::Mb64 => "64 MB",
        }
    }

    pub fn step(self, right: bool) -> RewindBufferMb {
        let i = RewindBufferMb::ALL
            .iter()
            .position(|m| *m == self)
            .unwrap_or(1);
        RewindBufferMb::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum RewindSpeed {
    #[default]
    X1,
    X1_5,
    X2,
}

impl RewindSpeed {
    pub const ALL: [RewindSpeed; 3] = [RewindSpeed::X1, RewindSpeed::X1_5, RewindSpeed::X2];

    pub fn key(self) -> &'static str {
        match self {
            RewindSpeed::X1 => "1",
            RewindSpeed::X1_5 => "1.5",
            RewindSpeed::X2 => "2",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RewindSpeed::X1 => "1x",
            RewindSpeed::X1_5 => "1.5x",
            RewindSpeed::X2 => "2x",
        }
    }

    pub fn parse(v: &str) -> Option<RewindSpeed> {
        RewindSpeed::ALL.into_iter().find(|s| s.key() == v)
    }

    pub fn step(self, right: bool) -> RewindSpeed {
        let i = RewindSpeed::ALL
            .iter()
            .position(|s| *s == self)
            .unwrap_or(0);
        RewindSpeed::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApexState {
    // Boot Video
    pub boot_video_mode: BootVideoMode,
    pub boot_video_file: String, // "default", "random", or filename in Boot/
    pub boot_video_volume: BootVideoVolume,
    // Display & Smoothness
    pub refresh_mode: RefreshMode,
    pub bfi_120hz: bool,
    pub calibration_profile: String, // "neutral", "warm", "vivid", "off"
    pub custom_shader: String,       // empty = built-in shader
    pub sgb_palettes: bool,
    // Audio & Haptics
    pub mono_mode: String,    // "auto", "on", "off"
    pub speaker_eq: String,   // "flat", "clarity", "warm"
    pub volume_boost: String, // "0db", "3db", "6db"
    pub bgm_enabled: bool,
    pub bgm_volume: u8,
    pub bgm_shuffle: bool,
    pub menu_haptics: bool,
    pub rumble_level: RumbleLevel,
    // Power & Sleep
    pub power_profile: PowerProfile,
    pub hardware_sleep: bool,
    pub sleep_timeout_min: u16, // 3..=480 (8 hours)
    pub quiet_unused_usb: bool,
    pub idle_throttle: bool,
    // Rewind
    pub rewind_buffer: RewindBufferMb,
    pub rewind_speed: RewindSpeed,
    // QoL & Localization
    pub language: Language,
    pub clean_titles: bool,
    pub cart_wear: bool,
    pub show_hidden: bool,
    pub bluetooth_enabled: bool,
    pub bt_last_mac: String,
    // Diagnostics, LED & Stability v2
    pub show_hud: bool,
    pub led_mode: LedMode,
    pub auto_save_sram: bool,
    pub soft_patch: bool,
    pub run_ahead: bool,
    pub auto_dim_sec: u16,    // 0 = off, 15..=600 seconds
    pub rtc_offset_hours: i8, // -12..=12 hours
    pub tilt_buttons: bool,
}

impl Default for ApexState {
    fn default() -> Self {
        Self {
            boot_video_mode: BootVideoMode::Always,
            boot_video_file: "default".into(),
            boot_video_volume: BootVideoVolume::MatchSystem,
            refresh_mode: RefreshMode::Auto120,
            bfi_120hz: false,
            calibration_profile: "neutral".into(),
            custom_shader: String::new(),
            sgb_palettes: true,
            mono_mode: "auto".into(),
            speaker_eq: "clarity".into(),
            volume_boost: "0db".into(),
            bgm_enabled: false,
            bgm_volume: 45,
            bgm_shuffle: true,
            menu_haptics: false,
            rumble_level: RumbleLevel::Medium,
            power_profile: PowerProfile::Balanced,
            hardware_sleep: true,
            sleep_timeout_min: 30,
            quiet_unused_usb: true,
            idle_throttle: true,
            rewind_buffer: RewindBufferMb::Mb32,
            rewind_speed: RewindSpeed::X1,
            language: Language::English,
            clean_titles: true,
            cart_wear: false,
            show_hidden: false,
            bluetooth_enabled: false,
            bt_last_mac: String::new(),
            show_hud: false,
            led_mode: LedMode::Normal,
            auto_save_sram: true,
            soft_patch: true,
            run_ahead: false,
            auto_dim_sec: 60,
            rtc_offset_hours: 0,
            tilt_buttons: false,
        }
    }
}

/// Zero-I/O per-frame in-memory cache for `ApexState`.
/// Reloads immediately when `write_apex_state` bumps `APEX_GEN`, and checks file `mtime`
/// at most once every 3 seconds so external edits (e.g. via SSH/SD) are also picked up cleanly.
pub struct ApexStateCache {
    state: ApexState,
    seen_gen: u64,
    seen_mtime: Option<SystemTime>,
    last_stat: Option<Instant>,
    loaded_root: Option<PathBuf>,
}

impl Default for ApexStateCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ApexStateCache {
    pub fn new() -> Self {
        Self {
            state: ApexState::default(),
            seen_gen: 0,
            seen_mtime: None,
            last_stat: None,
            loaded_root: None,
        }
    }

    pub fn get(&mut self, root: &Path) -> &ApexState {
        let cur_gen = apex_state_generation();
        let root_changed = self.loaded_root.as_deref() != Some(root);
        let gen_changed = self.seen_gen != cur_gen;
        let now = Instant::now();
        let stat_due = self
            .last_stat
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(3));

        if root_changed || gen_changed || stat_due {
            self.last_stat = Some(now);
            let mtime = std::fs::metadata(apex_state_path(root))
                .and_then(|m| m.modified())
                .ok();
            if root_changed || gen_changed || mtime != self.seen_mtime {
                self.state = read_apex_state(root);
                self.seen_gen = cur_gen;
                self.seen_mtime = mtime;
                self.loaded_root = Some(root.to_path_buf());
            }
        }
        &self.state
    }

    pub fn invalidate(&mut self) {
        self.seen_gen = 0;
    }
}

pub fn apex_state_path(root: &Path) -> PathBuf {
    root.join(CONFIG_DIR).join(APEX_STATE_FILE)
}

pub fn read_apex_state(root: &Path) -> ApexState {
    let Ok(text) = std::fs::read_to_string(apex_state_path(root)) else {
        return ApexState::default();
    };
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.trim(), v.trim());
        }
    }
    let mut s = ApexState::default();
    let flag = |k: &str, cur: bool| map.get(k).map_or(cur, |v| *v == "1" || *v == "true");
    if let Some(v) = map
        .get("boot_video_mode")
        .and_then(|v| BootVideoMode::parse(v))
    {
        s.boot_video_mode = v;
    }
    if let Some(v) = map.get("boot_video_file") {
        if !v.is_empty() && !v.contains(['/', '\\']) {
            s.boot_video_file = (*v).to_string();
        }
    }
    if let Some(v) = map
        .get("boot_video_volume")
        .and_then(|v| BootVideoVolume::parse(v))
    {
        s.boot_video_volume = v;
    }
    if let Some(v) = map.get("refresh_mode").and_then(|v| RefreshMode::parse(v)) {
        s.refresh_mode = v;
    }
    s.bfi_120hz = flag("bfi_120hz", s.bfi_120hz);
    if let Some(v) = map.get("calibration_profile") {
        if matches!(*v, "neutral" | "warm" | "vivid" | "off") {
            s.calibration_profile = (*v).to_string();
        }
    }
    if let Some(v) = map.get("custom_shader") {
        if !v.contains(['/', '\\']) {
            s.custom_shader = (*v).to_string();
        }
    }
    s.sgb_palettes = flag("sgb_palettes", s.sgb_palettes);
    if let Some(v) = map.get("mono_mode") {
        if matches!(*v, "auto" | "on" | "off") {
            s.mono_mode = (*v).to_string();
        }
    }
    if let Some(v) = map.get("speaker_eq") {
        if matches!(*v, "flat" | "clarity" | "warm") {
            s.speaker_eq = (*v).to_string();
        }
    }
    if let Some(v) = map.get("volume_boost") {
        if matches!(*v, "0db" | "3db" | "6db") {
            s.volume_boost = (*v).to_string();
        }
    }
    s.bgm_enabled = flag("bgm_enabled", s.bgm_enabled);
    if let Some(v) = map.get("bgm_volume").and_then(|v| v.parse::<u8>().ok()) {
        s.bgm_volume = v.min(100);
    }
    s.bgm_shuffle = flag("bgm_shuffle", s.bgm_shuffle);
    s.menu_haptics = flag("menu_haptics", s.menu_haptics);
    if let Some(v) = map.get("rumble_level").and_then(|v| RumbleLevel::parse(v)) {
        s.rumble_level = v;
    }
    if let Some(v) = map
        .get("power_profile")
        .and_then(|v| PowerProfile::parse(v))
    {
        s.power_profile = v;
    }
    s.hardware_sleep = flag("hardware_sleep", s.hardware_sleep);
    if let Some(v) = map
        .get("sleep_timeout_min")
        .and_then(|v| v.parse::<u16>().ok())
    {
        s.sleep_timeout_min = v.clamp(1, 480);
    }
    s.quiet_unused_usb = flag("quiet_unused_usb", s.quiet_unused_usb);
    s.idle_throttle = flag("idle_throttle", s.idle_throttle);
    if let Some(v) = map
        .get("rewind_buffer_mb")
        .and_then(|v| RewindBufferMb::parse(v))
    {
        s.rewind_buffer = v;
    }
    if let Some(v) = map.get("rewind_speed").and_then(|v| RewindSpeed::parse(v)) {
        s.rewind_speed = v;
    }
    if let Some(v) = map.get("language").and_then(|v| Language::parse(v)) {
        s.language = v;
    }
    s.clean_titles = flag("clean_titles", s.clean_titles);
    s.cart_wear = flag("cart_wear", s.cart_wear);
    s.show_hidden = flag("show_hidden", s.show_hidden);
    s.bluetooth_enabled = flag("bluetooth_enabled", s.bluetooth_enabled);
    if let Some(v) = map.get("bt_last_mac") {
        s.bt_last_mac = (*v).to_string();
    }
    s.show_hud = flag("show_hud", s.show_hud);
    if let Some(v) = map.get("led_mode").and_then(|v| LedMode::parse(v)) {
        s.led_mode = v;
    }
    s.auto_save_sram = flag("auto_save_sram", s.auto_save_sram);
    s.soft_patch = flag("soft_patch", s.soft_patch);
    s.run_ahead = flag("run_ahead", s.run_ahead);
    if let Some(v) = map.get("auto_dim_sec").and_then(|v| v.parse::<u16>().ok()) {
        s.auto_dim_sec = if v == 0 { 0 } else { v.clamp(15, 600) };
    }
    if let Some(v) = map
        .get("rtc_offset_hours")
        .and_then(|v| v.parse::<i8>().ok())
    {
        s.rtc_offset_hours = v.clamp(-12, 12);
    }
    s.tilt_buttons = flag("tilt_buttons", s.tilt_buttons);
    s
}

pub fn write_apex_state(root: &Path, s: &ApexState) -> std::io::Result<()> {
    let text = format!(
        "# slot.apex settings\n\
         boot_video_mode={}\n\
         boot_video_file={}\n\
         boot_video_volume={}\n\
         refresh_mode={}\n\
         bfi_120hz={}\n\
         calibration_profile={}\n\
         custom_shader={}\n\
         sgb_palettes={}\n\
         mono_mode={}\n\
         speaker_eq={}\n\
         volume_boost={}\n\
         bgm_enabled={}\n\
         bgm_volume={}\n\
         bgm_shuffle={}\n\
         menu_haptics={}\n\
         rumble_level={}\n\
         power_profile={}\n\
         hardware_sleep={}\n\
         sleep_timeout_min={}\n\
         quiet_unused_usb={}\n\
         idle_throttle={}\n\
         rewind_buffer_mb={}\n\
         rewind_speed={}\n\
         language={}\n\
         clean_titles={}\n\
         cart_wear={}\n\
         show_hidden={}\n\
         bluetooth_enabled={}\n\
         bt_last_mac={}\n\
         show_hud={}\n\
         led_mode={}\n\
         auto_save_sram={}\n\
         soft_patch={}\n\
         run_ahead={}\n\
         auto_dim_sec={}\n\
         rtc_offset_hours={}\n\
         tilt_buttons={}\n",
        s.boot_video_mode.key(),
        s.boot_video_file,
        s.boot_video_volume.key(),
        s.refresh_mode.key(),
        s.bfi_120hz as u8,
        s.calibration_profile,
        s.custom_shader,
        s.sgb_palettes as u8,
        s.mono_mode,
        s.speaker_eq,
        s.volume_boost,
        s.bgm_enabled as u8,
        s.bgm_volume.min(100),
        s.bgm_shuffle as u8,
        s.menu_haptics as u8,
        s.rumble_level.key(),
        s.power_profile.key(),
        s.hardware_sleep as u8,
        s.sleep_timeout_min.clamp(1, 480),
        s.quiet_unused_usb as u8,
        s.idle_throttle as u8,
        s.rewind_buffer.mb(),
        s.rewind_speed.key(),
        s.language.key(),
        s.clean_titles as u8,
        s.cart_wear as u8,
        s.show_hidden as u8,
        s.bluetooth_enabled as u8,
        s.bt_last_mac,
        s.show_hud as u8,
        s.led_mode.key(),
        s.auto_save_sram as u8,
        s.soft_patch as u8,
        s.run_ahead as u8,
        if s.auto_dim_sec == 0 {
            0
        } else {
            s.auto_dim_sec.clamp(15, 600)
        },
        s.rtc_offset_hours.clamp(-12, 12),
        s.tilt_buttons as u8,
    );
    let path = apex_state_path(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let res = atomic_write(&path, text.as_bytes());
    if res.is_ok() {
        APEX_GEN.fetch_add(1, Ordering::Release);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apex_state_roundtrips_all_fields() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ApexState::default();
        s.boot_video_mode = BootVideoMode::ShelfOnly;
        s.boot_video_file = "random".into();
        s.boot_video_volume = BootVideoVolume::Half;
        s.refresh_mode = RefreshMode::MatchGame;
        s.bfi_120hz = true;
        s.calibration_profile = "warm".into();
        s.custom_shader = "sharp.glsl".into();
        s.mono_mode = "on".into();
        s.speaker_eq = "warm".into();
        s.volume_boost = "3db".into();
        s.bgm_enabled = true;
        s.bgm_volume = 70;
        s.rumble_level = RumbleLevel::High;
        s.power_profile = PowerProfile::MaxBattery;
        s.sleep_timeout_min = 60;
        s.rewind_buffer = RewindBufferMb::Mb64;
        s.rewind_speed = RewindSpeed::X2;
        s.language = Language::Spanish;
        s.cart_wear = true;
        s.bluetooth_enabled = true;
        s.bt_last_mac = "AA:BB:CC:DD:EE:FF".into();
        s.show_hud = true;
        s.led_mode = LedMode::NightOff;
        s.auto_save_sram = false;
        s.soft_patch = false;
        s.run_ahead = true;
        s.auto_dim_sec = 120;
        s.rtc_offset_hours = -6;
        s.tilt_buttons = true;

        let mut cache = ApexStateCache::new();
        assert_eq!(cache.get(dir.path()), &ApexState::default());

        write_apex_state(dir.path(), &s).unwrap();
        let back = read_apex_state(dir.path());
        assert_eq!(back, s);
        // Cache immediately observes the generation bump without waiting 3s.
        assert_eq!(cache.get(dir.path()), &s);
    }
}
