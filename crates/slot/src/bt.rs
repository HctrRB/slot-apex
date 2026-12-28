//! Classic Bluetooth Audio (A2DP via BlueALSA) & Controller (BlueZ HID) management.
//!
//! Wraps `System/slotbt.sh` on a lazy background worker thread so Bluetooth consumes
//! zero CPU and keeps the radio rail off whenever `bluetooth_enabled=0`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BtDevice {
    pub mac: String,
    pub paired: bool,
    pub connected: bool,
    pub icon: String,
    pub name: String,
}

impl BtDevice {
    pub fn is_audio(&self) -> bool {
        self.icon.starts_with("audio")
    }

    pub fn is_controller(&self) -> bool {
        matches!(
            self.icon.as_str(),
            "input-gaming" | "input-joystick" | "input-keyboard"
        )
    }

    pub fn kind(&self) -> &'static str {
        if self.is_audio() {
            "audio"
        } else if self.is_controller() {
            "controller"
        } else {
            "other"
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BtSnapshot {
    pub powered: bool,
    pub busy: Option<String>,
    pub error: Option<String>,
    pub devices: Vec<BtDevice>,
    pub active_audio_mac: Option<String>,
    pub active_audio_name: Option<String>,
}

/// Validates a strict `XX:XX:XX:XX:XX:XX` MAC address (no shell metacharacters).
pub fn valid_mac(mac: &str) -> bool {
    let bytes = mac.as_bytes();
    if bytes.len() != 17 {
        return false;
    }
    bytes.iter().enumerate().all(|(i, &b)| {
        if i % 3 == 2 {
            b == b':'
        } else {
            b.is_ascii_hexdigit()
        }
    })
}

/// Parses `DEV mac|paired|connected|icon|name` output from `slotbt.sh devices`.
pub fn parse_devices(stdout: &str) -> Vec<BtDevice> {
    let mut map: BTreeMap<String, BtDevice> = BTreeMap::new();
    for line in stdout.lines() {
        let Some(rest) = line.strip_prefix("DEV ") else {
            continue;
        };
        let mut parts = rest.splitn(5, '|');
        let (Some(mac_raw), Some(paired_raw), Some(conn_raw), Some(icon_raw), Some(name_raw)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        let mac = mac_raw.trim().to_ascii_uppercase();
        if !valid_mac(&mac) {
            continue;
        }
        let name = {
            let trimmed = name_raw.trim();
            if trimmed.is_empty() {
                mac.clone()
            } else {
                trimmed.to_string()
            }
        };
        let dev = BtDevice {
            mac: mac.clone(),
            paired: paired_raw.trim() == "yes",
            connected: conn_raw.trim() == "yes",
            icon: icon_raw.trim().to_ascii_lowercase(),
            name,
        };
        map.insert(mac, dev);
    }
    let mut list: Vec<BtDevice> = map.into_values().collect();
    list.sort_by(|a, b| {
        (!a.connected)
            .cmp(&(!b.connected))
            .then_with(|| (!a.paired).cmp(&(!b.paired)))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.mac.cmp(&b.mac))
    });
    list
}

fn pick_active_audio(devices: &[BtDevice]) -> Option<(String, String)> {
    devices
        .iter()
        .find(|d| d.connected && d.is_audio())
        .or_else(|| {
            devices
                .iter()
                .find(|d| d.connected && !d.is_controller() && d.icon.is_empty())
        })
        .map(|d| (d.mac.clone(), d.name.clone()))
}

static BT_POWERED: AtomicBool = AtomicBool::new(false);
static BT_AUDIO_GEN: AtomicU64 = AtomicU64::new(0);
static BT_AUDIO_MAC: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static BT_SERVICE: OnceLock<BtService> = OnceLock::new();

fn audio_slot() -> &'static Mutex<Option<String>> {
    BT_AUDIO_MAC.get_or_init(|| Mutex::new(None))
}

/// True when BlueZ / `slotbt.sh` is powered on (used to avoid BLE conflicts & tune hotplug).
pub fn is_powered() -> bool {
    BT_POWERED.load(Ordering::Acquire)
}

/// Returns the MAC address of the currently connected A2DP audio device, if any.
pub fn active_audio_mac() -> Option<String> {
    audio_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Monotonic generation bumped whenever the active Bluetooth audio MAC changes.
pub fn audio_route_gen() -> u64 {
    BT_AUDIO_GEN.load(Ordering::Acquire)
}

fn publish_audio(mac: Option<String>) {
    let mut slot = audio_slot().lock().unwrap_or_else(|e| e.into_inner());
    if *slot != mac {
        *slot = mac;
        BT_AUDIO_GEN.fetch_add(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BtCmd {
    PowerOn,
    PowerOff,
    Refresh,
    Scan(u8),
    Pair(String),
    Connect(String),
    Disconnect(String),
    Forget(String),
}

/// Abstraction over executing `slotbt.sh` so unit tests stay fast and hermetic.
pub trait BtRunner: Send + 'static {
    fn run(&mut self, args: &[&str]) -> Result<String, String>;
    fn persist_enabled(&mut self, _enabled: bool) {}
}

struct ScriptRunner {
    root: PathBuf,
    script: PathBuf,
}

impl BtRunner for ScriptRunner {
    fn run(&mut self, args: &[&str]) -> Result<String, String> {
        if !self.script.is_file() {
            return Err("slotbt.sh not found".into());
        }
        let mut cmd = Command::new("sh");
        cmd.arg(&self.script).args(args);
        let out = cmd.output().map_err(|e| format!("slotbt.sh: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        if out.status.success() {
            Ok(stdout)
        } else {
            let code = out.status.code().unwrap_or(-1);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let msg = stderr.trim();
            if code == 3 && args.first() == Some(&"pair") {
                Err("pairing rejected or not bonded".into())
            } else if msg.is_empty() {
                Err(format!("bluetooth command failed ({code})"))
            } else {
                Err(msg.to_string())
            }
        }
    }

    fn persist_enabled(&mut self, enabled: bool) {
        let mut state = slot_store::read_apex_state(&self.root);
        if state.bluetooth_enabled != enabled {
            state.bluetooth_enabled = enabled;
            let _ = slot_store::write_apex_state(&self.root, &state);
        }
    }
}

pub struct BtService {
    snapshot: Arc<Mutex<BtSnapshot>>,
    tx: mpsc::Sender<BtCmd>,
}

impl BtService {
    pub fn with_runner(runner: impl BtRunner) -> Self {
        let snapshot = Arc::new(Mutex::new(BtSnapshot::default()));
        let (tx, rx) = mpsc::channel();
        let snap_worker = snapshot.clone();
        let _ = std::thread::Builder::new()
            .name("slot-bt".into())
            .spawn(move || worker_loop(runner, rx, snap_worker));
        Self { snapshot, tx }
    }

    fn for_root(root: &Path) -> Self {
        Self::with_runner(ScriptRunner {
            root: root.to_path_buf(),
            script: root.join("System/slotbt.sh"),
        })
    }

    pub fn snapshot(&self) -> BtSnapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn send(&self, cmd: BtCmd) -> Result<(), String> {
        match &cmd {
            BtCmd::Pair(m) | BtCmd::Connect(m) | BtCmd::Disconnect(m) | BtCmd::Forget(m)
                if !valid_mac(m) =>
            {
                return Err("invalid MAC address".into());
            }
            _ => {}
        }
        self.tx
            .send(cmd)
            .map_err(|_| "bluetooth worker stopped".into())
    }

    pub fn power_on(&self) {
        let _ = self.send(BtCmd::PowerOn);
    }

    pub fn power_off(&self) {
        let _ = self.send(BtCmd::PowerOff);
    }

    pub fn scan(&self, secs: u8) {
        let _ = self.send(BtCmd::Scan(secs.clamp(3, 30)));
    }

    pub fn refresh(&self) {
        let _ = self.send(BtCmd::Refresh);
    }

    pub fn pair(&self, mac: &str) -> Result<(), String> {
        self.send(BtCmd::Pair(mac.trim().to_ascii_uppercase()))
    }

    pub fn connect(&self, mac: &str) -> Result<(), String> {
        self.send(BtCmd::Connect(mac.trim().to_ascii_uppercase()))
    }

    pub fn disconnect(&self, mac: &str) -> Result<(), String> {
        self.send(BtCmd::Disconnect(mac.trim().to_ascii_uppercase()))
    }

    pub fn forget(&self, mac: &str) -> Result<(), String> {
        self.send(BtCmd::Forget(mac.trim().to_ascii_uppercase()))
    }
}

/// Returns the process-wide Bluetooth service bound to `root`.
/// Lazily initializes on first call without powering the radio on.
pub fn service(root: &Path) -> &'static BtService {
    BT_SERVICE.get_or_init(|| BtService::for_root(root))
}

fn set_busy(snapshot: &Mutex<BtSnapshot>, msg: Option<&str>) {
    let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
    s.busy = msg.map(str::to_owned);
    if msg.is_some() {
        s.error = None;
    }
}

fn update_devices(snapshot: &Mutex<BtSnapshot>, devices: Vec<BtDevice>, publish_global: bool) {
    let active = pick_active_audio(&devices);
    let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
    s.devices = devices;
    s.active_audio_mac = active.as_ref().map(|(m, _)| m.clone());
    s.active_audio_name = active.as_ref().map(|(_, n)| n.clone());
    drop(s);
    if publish_global {
        publish_audio(active.map(|(m, _)| m));
    }
}

fn worker_loop(runner: impl BtRunner, rx: mpsc::Receiver<BtCmd>, snapshot: Arc<Mutex<BtSnapshot>>) {
    worker_loop_with_global(runner, rx, snapshot, true);
}

fn worker_loop_with_global(
    mut runner: impl BtRunner,
    rx: mpsc::Receiver<BtCmd>,
    snapshot: Arc<Mutex<BtSnapshot>>,
    publish_global: bool,
) {
    let mut tried_autoconnect = false;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            BtCmd::PowerOn => {
                if publish_global {
                    BT_POWERED.store(true, Ordering::Release);
                }
                set_busy(&snapshot, Some("starting"));
                match runner.run(&["up"]) {
                    Ok(_) => {
                        runner.persist_enabled(true);
                        {
                            let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                            s.powered = true;
                            s.error = None;
                        }
                        if let Ok(raw) = runner.run(&["devices"]) {
                            let mut devices = parse_devices(&raw);
                            if !tried_autoconnect && !devices.iter().any(|d| d.connected) {
                                tried_autoconnect = true;
                                for d in devices
                                    .iter()
                                    .filter(|d| d.paired && (d.is_audio() || d.is_controller()))
                                {
                                    let _ = runner.run(&["connect", &d.mac]);
                                }
                                if let Ok(raw2) = runner.run(&["devices"]) {
                                    devices = parse_devices(&raw2);
                                }
                            }
                            update_devices(&snapshot, devices, publish_global);
                        }
                    }
                    Err(e) => {
                        if publish_global {
                            BT_POWERED.store(false, Ordering::Release);
                        }
                        let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                        s.powered = false;
                        s.error = Some(e);
                    }
                }
                set_busy(&snapshot, None);
            }
            BtCmd::PowerOff => {
                set_busy(&snapshot, Some("stopping"));
                if publish_global {
                    publish_audio(None);
                }
                let _ = runner.run(&["down"]);
                runner.persist_enabled(false);
                if publish_global {
                    BT_POWERED.store(false, Ordering::Release);
                }
                tried_autoconnect = false;
                let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                s.powered = false;
                s.busy = None;
                s.error = None;
                s.devices.clear();
                s.active_audio_mac = None;
                s.active_audio_name = None;
            }
            BtCmd::Refresh => {
                if !snapshot.lock().unwrap_or_else(|e| e.into_inner()).powered {
                    continue;
                }
                set_busy(&snapshot, Some("refreshing"));
                match runner.run(&["devices"]) {
                    Ok(raw) => update_devices(&snapshot, parse_devices(&raw), publish_global),
                    Err(e) => {
                        snapshot.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e);
                    }
                }
                set_busy(&snapshot, None);
            }
            BtCmd::Scan(secs) => {
                if !snapshot.lock().unwrap_or_else(|e| e.into_inner()).powered {
                    if publish_global {
                        BT_POWERED.store(true, Ordering::Release);
                    }
                    set_busy(&snapshot, Some("starting"));
                    if let Err(e) = runner.run(&["up"]) {
                        if publish_global {
                            BT_POWERED.store(false, Ordering::Release);
                        }
                        let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                        s.error = Some(e);
                        s.busy = None;
                        continue;
                    }
                    runner.persist_enabled(true);
                    snapshot.lock().unwrap_or_else(|e| e.into_inner()).powered = true;
                }
                set_busy(&snapshot, Some("scanning"));
                let secs_str = secs.clamp(3, 30).to_string();
                let res = runner.run(&["scan", &secs_str]);
                if let Err(e) = res {
                    snapshot.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e);
                }
                if let Ok(raw) = runner.run(&["devices"]) {
                    update_devices(&snapshot, parse_devices(&raw), publish_global);
                }
                set_busy(&snapshot, None);
            }
            BtCmd::Pair(mac) => {
                set_busy(&snapshot, Some("pairing"));
                if let Err(e) = runner.run(&["pair", &mac]) {
                    snapshot.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e);
                }
                if let Ok(raw) = runner.run(&["devices"]) {
                    update_devices(&snapshot, parse_devices(&raw), publish_global);
                }
                set_busy(&snapshot, None);
            }
            BtCmd::Connect(mac) => {
                set_busy(&snapshot, Some("connecting"));
                if let Err(e) = runner.run(&["connect", &mac]) {
                    snapshot.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e);
                }
                if let Ok(raw) = runner.run(&["devices"]) {
                    update_devices(&snapshot, parse_devices(&raw), publish_global);
                }
                set_busy(&snapshot, None);
            }
            BtCmd::Disconnect(mac) => {
                set_busy(&snapshot, Some("disconnecting"));
                if let Err(e) = runner.run(&["disconnect", &mac]) {
                    snapshot.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e);
                }
                if let Ok(raw) = runner.run(&["devices"]) {
                    update_devices(&snapshot, parse_devices(&raw), publish_global);
                }
                set_busy(&snapshot, None);
            }
            BtCmd::Forget(mac) => {
                set_busy(&snapshot, Some("forgetting"));
                if let Err(e) = runner.run(&["forget", &mac]) {
                    snapshot.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e);
                }
                if let Ok(raw) = runner.run(&["devices"]) {
                    update_devices(&snapshot, parse_devices(&raw), publish_global);
                }
                set_busy(&snapshot, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn validates_strict_mac_addresses() {
        assert!(valid_mac("AA:BB:CC:DD:EE:FF"));
        assert!(valid_mac("00:11:22:aa:bb:cc"));
        assert!(!valid_mac("AA:BB:CC:DD:EE"));
        assert!(!valid_mac("AA:BB:CC:DD:EE:FF;rm -rf /"));
        assert!(!valid_mac("GG:BB:CC:DD:EE:FF"));
        assert!(!valid_mac("AA-BB-CC-DD-EE-FF"));
    }

    #[test]
    fn parses_and_sorts_devices_by_connection_and_pairing() {
        let out = "\
DEV 33:33:33:33:33:33|no|no|audio-headset|New Buds\n\
DEV 22:22:22:22:22:22|yes|no|input-gaming|8BitDo Pro\n\
DEV 11:11:11:11:11:11|yes|yes|audio-headphones|Sony WH\n\
DEV 11:11:11:11:11:11|yes|yes|audio-headphones|Sony WH\n\
INVALID LINE\n";
        let list = parse_devices(out);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].mac, "11:11:11:11:11:11");
        assert!(list[0].is_audio());
        assert_eq!(list[0].kind(), "audio");
        assert_eq!(list[1].mac, "22:22:22:22:22:22");
        assert!(list[1].is_controller());
        assert_eq!(list[1].kind(), "controller");
        assert_eq!(list[2].mac, "33:33:33:33:33:33");
        assert!(!list[2].paired);
    }

    struct MockBt {
        connected: bool,
        present: bool,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl BtRunner for MockBt {
        fn run(&mut self, args: &[&str]) -> Result<String, String> {
            self.calls.lock().unwrap().push(args.join(" "));
            match args {
                ["up"] | ["down"] | ["scan", _] => Ok(String::new()),
                ["connect", _] => {
                    self.connected = true;
                    Ok(String::new())
                }
                ["disconnect", _] => {
                    self.connected = false;
                    Ok(String::new())
                }
                ["forget", _] => {
                    self.connected = false;
                    self.present = false;
                    Ok(String::new())
                }
                ["devices"] => {
                    if self.present {
                        Ok(format!(
                            "DEV AA:BB:CC:DD:EE:FF|yes|{}|audio-headphones|Test Pods\n",
                            if self.connected { "yes" } else { "no" }
                        ))
                    } else {
                        Ok(String::new())
                    }
                }
                _ => Err("unexpected".into()),
            }
        }
    }

    fn wait_idle(svc: &BtService) -> BtSnapshot {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let snap = svc.snapshot();
            if snap.busy.is_none() {
                return snap;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("bt worker stayed busy");
    }

    #[test]
    fn service_lifecycle_updates_active_audio_and_forgets_cleanly() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let runner = MockBt {
            connected: false,
            present: true,
            calls: calls.clone(),
        };
        let snapshot = Arc::new(Mutex::new(BtSnapshot::default()));
        let (tx, rx) = mpsc::channel();
        let snap_w = snapshot.clone();
        std::thread::spawn(move || worker_loop_with_global(runner, rx, snap_w, false));
        let svc = BtService { snapshot, tx };

        assert!(svc.pair("not-a-mac").is_err());

        svc.power_on();
        std::thread::sleep(Duration::from_millis(20));
        let snap = wait_idle(&svc);
        assert!(snap.powered);
        // Auto-connect ran for the paired audio device
        assert_eq!(snap.active_audio_mac.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        assert_eq!(snap.active_audio_name.as_deref(), Some("Test Pods"));

        svc.disconnect("AA:BB:CC:DD:EE:FF").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let snap = wait_idle(&svc);
        assert_eq!(snap.active_audio_mac, None);

        svc.connect("AA:BB:CC:DD:EE:FF").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let snap = wait_idle(&svc);
        assert_eq!(snap.active_audio_mac.as_deref(), Some("AA:BB:CC:DD:EE:FF"));

        svc.forget("AA:BB:CC:DD:EE:FF").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let snap = wait_idle(&svc);
        assert!(snap.devices.is_empty());
        assert_eq!(snap.active_audio_mac, None);

        svc.power_off();
        std::thread::sleep(Duration::from_millis(20));
        let snap = wait_idle(&svc);
        assert!(!snap.powered);
    }
}
