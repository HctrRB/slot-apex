use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use slot_input::{Btn, InputSource, Millis, RawEvent};

use super::evdev::{
    decode, device_name, is_external_gamepad, Ev, Hat, Keymap, ABS_BRAKE, ABS_GAS, ABS_RZ, ABS_X,
    ABS_Y, ABS_Z, EVENT_BYTES, EV_ABS, EV_KEY, EV_SYN,
};
use super::trace;

const DEV: &str = "/dev/input";
const SYS: &str = "/sys/class/input";
const PSY: &str = "/sys/class/power_supply";

const LID_POLL_MS: Millis = 400;
const LID_POLL_CLOSED_MS: Millis = 120;
const LID_WAKE_GRACE: Duration = Duration::from_millis(750);

struct IdleWake {
    seq: Mutex<u64>,
    cv: Condvar,
}

impl IdleWake {
    fn new() -> Self {
        Self {
            seq: Mutex::new(0),
            cv: Condvar::new(),
        }
    }

    fn notify(&self) {
        let mut seq = self.seq.lock().unwrap_or_else(|e| e.into_inner());
        *seq = seq.wrapping_add(1);
        self.cv.notify_all();
    }

    fn wait_since(&self, seen: u64, max_wait: Duration) -> bool {
        let guard = self.seq.lock().unwrap_or_else(|e| e.into_inner());
        if *guard != seen {
            return true;
        }
        let (guard, _) = self
            .cv
            .wait_timeout_while(guard, max_wait, |cur| *cur == seen)
            .unwrap_or_else(|e| e.into_inner());
        *guard != seen
    }

    fn seq(&self) -> u64 {
        *self.seq.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct DeviceInput {
    held: Vec<Btn>,
    pending: Arc<Mutex<Vec<RawEvent>>>,
    wake: Arc<IdleWake>,
    stick: Arc<AtomicBool>,
    right_stick: Arc<AtomicBool>,
    hall: Option<slot_power::LidSensor>,
    lid_shut: Option<bool>,
    next_lid_poll: Millis,
    lid_wake_until: Option<Instant>,
    touch: Option<super::touch::Touch>,
}

impl DeviceInput {
    pub fn open(keymap: Keymap, right_stick: bool, root: &Path) -> Self {
        DeviceInput::open_in_with(
            keymap,
            right_stick,
            Path::new(DEV),
            Path::new(SYS),
            root,
            trace::enabled(),
        )
    }

    pub fn open_in(keymap: Keymap, dev: &Path, sys: &Path, root: &Path, trace: bool) -> Self {
        DeviceInput::open_in_with(keymap, false, dev, sys, root, trace)
    }

    pub fn open_in_with(
        keymap: Keymap,
        right_stick: bool,
        dev: &Path,
        sys: &Path,
        root: &Path,
        trace: bool,
    ) -> Self {
        let trace = trace
            .then(|| Trace::start(keymap, root, dev, sys))
            .flatten();
        DeviceInput::open_traced(keymap, right_stick, dev, sys, trace)
    }

    fn open_traced(
        keymap: Keymap,
        right_stick: bool,
        dev: &Path,
        sys: &Path,
        trace: Option<Arc<Trace>>,
    ) -> Self {
        let pending: Arc<Mutex<Vec<RawEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let wake = Arc::new(IdleWake::new());
        let stick = Arc::new(AtomicBool::new(false));
        let right_stick = Arc::new(AtomicBool::new(right_stick));
        let opened: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
        let mut held = Vec::new();
        for node in keymap.pick_devices(dev, sys) {
            for b in keymap.held_keys(&node) {
                if !held.contains(&b) {
                    held.push(b);
                }
            }
            eprintln!(
                "slot: input {} ({})",
                node.display(),
                device_name(sys, &node)
            );
            quicken_poll(sys, &node);
            opened
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(node.clone());
            let queue = pending.clone();
            let wake_node = wake.clone();
            let steers = stick.clone();
            let rstick = right_stick.clone();
            let opened_node = opened.clone();
            let name = node.display().to_string();
            let trace = trace.clone();
            let node_thread = node.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("slot-input-{name}"))
                .spawn(move || {
                    read_node(
                        keymap,
                        &node_thread,
                        &queue,
                        &wake_node,
                        &steers,
                        &rstick,
                        &opened_node,
                        trace.as_deref(),
                    )
                });
            if let Err(e) = spawned {
                eprintln!("slot: input {name}: {e}");
                opened
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&node);
            }
        }
        if dev == Path::new(DEV) {
            let dev_dir = dev.to_path_buf();
            let sys_dir = sys.to_path_buf();
            let queue = pending.clone();
            let wake_hp = wake.clone();
            let steers = stick.clone();
            let rstick = right_stick.clone();
            let opened_hp = opened.clone();
            let trace_hp = trace.clone();
            let _ = std::thread::Builder::new()
                .name("slot-input-hotplug".into())
                .spawn(move || {
                    hotplug_loop(
                        dev_dir, sys_dir, queue, wake_hp, steers, rstick, opened_hp, trace_hp,
                    )
                });
        }
        let hall = (Path::new(PSY).exists())
            .then(|| {
                slot_power::LidSensor::find(Path::new("/sys")).inspect(|lid| {
                    let _ = lid.open();
                })
            })
            .flatten();
        DeviceInput {
            held,
            pending,
            wake,
            stick,
            right_stick,
            hall,
            lid_shut: None,
            next_lid_poll: 0,
            lid_wake_until: None,
            touch: (keymap == Keymap::DsOs)
                .then(|| super::touch::open(dev, sys))
                .flatten(),
        }
    }

    /// Blocks up to `max_wait` until an evdev input thread queues a new event.
    /// Returns `true` if woken by input (or if events are already pending).
    pub fn wait_for_event(&self, max_wait: Duration) -> bool {
        let seen = self.wake.seq();
        if !self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
        {
            return true;
        }
        self.wake.wait_since(seen, max_wait)
    }

    /// Synchronizes cached lid state after hardware suspend wake so a stale `hallkey=0`
    /// cannot immediately re-trigger a lid-close event.
    pub fn sync_lid_state(&mut self, shut: bool) {
        self.lid_shut = Some(shut);
        self.next_lid_poll = 0;
        self.lid_wake_until = (!shut).then(|| Instant::now() + LID_WAKE_GRACE);
    }

    pub fn held_at_open(&self) -> &[Btn] {
        &self.held
    }

    pub fn touch(&self) -> Option<(u8, u8)> {
        self.touch.as_ref().and_then(|t| t.get())
    }
}

const POLL_MS: u32 = 5;

fn quicken_poll(sys: &Path, node: &Path) {
    let Some(name) = node.file_name() else {
        return;
    };
    let attr = sys.join(name).join("device/poll");
    let Some(now) = std::fs::read_to_string(&attr)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
    else {
        return;
    };
    if now > POLL_MS {
        match std::fs::write(&attr, POLL_MS.to_string()) {
            Ok(()) => eprintln!(
                "slot: input {}: poll {now} ms -> {POLL_MS} ms",
                node.display()
            ),
            Err(e) => eprintln!("slot: input {}: poll: {e}", node.display()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn hotplug_loop(
    dev: PathBuf,
    sys: PathBuf,
    pending: Arc<Mutex<Vec<RawEvent>>>,
    wake: Arc<IdleWake>,
    steers: Arc<AtomicBool>,
    right_stick: Arc<AtomicBool>,
    opened: Arc<Mutex<HashSet<PathBuf>>>,
    trace: Option<Arc<Trace>>,
) {
    loop {
        let wait = if crate::bt::is_powered() {
            Duration::from_millis(1500)
        } else {
            Duration::from_millis(5000)
        };
        std::thread::sleep(wait);
        let Ok(entries) = std::fs::read_dir(&dev) else {
            continue;
        };
        let mut candidates: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("event"))
            })
            .collect();
        candidates.sort();
        for node in candidates {
            if opened
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&node)
            {
                continue;
            }
            if !is_external_gamepad(&sys, &node) {
                continue;
            }
            eprintln!(
                "slot: input hotplug {} ({})",
                node.display(),
                device_name(&sys, &node)
            );
            opened
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(node.clone());
            let q = pending.clone();
            let w = wake.clone();
            let s = steers.clone();
            let r = right_stick.clone();
            let o = opened.clone();
            let t = trace.clone();
            let label = node.display().to_string();
            let node_thread = node.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("slot-bt-pad-{label}"))
                .spawn(move || {
                    read_node(
                        Keymap::ExternalGamepad,
                        &node_thread,
                        &q,
                        &w,
                        &s,
                        &r,
                        &o,
                        t.as_deref(),
                    )
                });
            if let Err(e) = spawned {
                eprintln!("slot: input hotplug {label}: {e}");
                opened
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&node);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn read_node(
    keymap: Keymap,
    node: &Path,
    queue: &Mutex<Vec<RawEvent>>,
    wake: &IdleWake,
    steers: &AtomicBool,
    right_stick: &AtomicBool,
    opened: &Mutex<HashSet<PathBuf>>,
    trace: Option<&Trace>,
) {
    let label = node
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| node.display().to_string());
    let mut hat = Hat::new(keymap);
    let mut file = match File::open(node) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("slot: input {}: {e}", node.display());
            opened
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(node);
            return;
        }
    };
    #[cfg(unix)]
    if keymap == Keymap::ExternalGamepad {
        let cx = super::evdev::read_abs_cal(&file, ABS_X);
        let cy = super::evdev::read_abs_cal(&file, ABS_Y);
        let cl = super::evdev::read_abs_cal(&file, ABS_Z)
            .or_else(|| super::evdev::read_abs_cal(&file, ABS_BRAKE));
        let cr = super::evdev::read_abs_cal(&file, ABS_RZ)
            .or_else(|| super::evdev::read_abs_cal(&file, ABS_GAS));
        hat.set_abs_cal(cx, cy);
        hat.set_trigger_cal(cl, cr);
    }
    let mut held_buttons: Vec<Btn> = Vec::new();
    let mut buf = [0u8; EVENT_BYTES * 16];
    loop {
        let read = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                eprintln!("slot: input {}: {e}", node.display());
                break;
            }
        };
        let mut events = Vec::new();
        for ev in buf[..read].chunks_exact(EVENT_BYTES).filter_map(decode) {
            if let Some(trace) = trace {
                trace.event(&label, ev);
            }
            if (ev.kind == EV_KEY && ev.value == 1) || (ev.kind == EV_ABS && ev.value != 0) {
                crate::latency::read();
            }
            match hat.takes(ev) {
                true => {
                    hat.steer_with_stick(steers.load(Ordering::Relaxed));
                    hat.enable_right_stick(right_stick.load(Ordering::Relaxed));
                    events.extend(hat.feed(ev));
                }
                false => events.extend(keymap.to_raw(ev)),
            }
        }
        if events.is_empty() {
            continue;
        }
        if keymap == Keymap::ExternalGamepad {
            for ev in &events {
                match ev {
                    RawEvent::Down(b) => {
                        if !held_buttons.contains(b) {
                            held_buttons.push(*b);
                        }
                    }
                    RawEvent::Up(b) => {
                        held_buttons.retain(|cur| cur != b);
                    }
                }
            }
        }
        queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(events);
        wake.notify();
    }
    opened
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(node);
    if !held_buttons.is_empty() {
        queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(held_buttons.into_iter().map(RawEvent::Up));
        wake.notify();
    }
}

struct Trace {
    keymap: Keymap,
    out: Mutex<File>,
    began: Instant,
}

impl Trace {
    fn start(keymap: Keymap, root: &Path, dev: &Path, sys: &Path) -> Option<Arc<Trace>> {
        let dir = crate::root::logs_dir(root);
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(trace::TRACE_FILE);
        let mut file = match File::create(&path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("slot: {}: {e}", path.display());
                return None;
            }
        };
        for line in trace::survey(keymap, dev, sys) {
            let _ = writeln!(file, "{line}");
        }
        let _ = writeln!(file, "--");
        let _ = file.flush();
        Some(Arc::new(Trace {
            keymap,
            out: Mutex::new(file),
            began: Instant::now(),
        }))
    }

    fn event(&self, node: &str, ev: Ev) {
        if ev.kind == EV_SYN {
            return;
        }
        let line = trace::event_line(self.keymap, node, self.began.elapsed().as_millis(), ev);
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

impl DeviceInput {
    pub fn steer_with_stick(&self, on: bool) {
        self.stick.store(on, Ordering::Relaxed);
    }

    pub fn enable_right_stick(&self, on: bool) {
        self.right_stick.store(on, Ordering::Relaxed);
    }

    fn read_lid(&self) -> Option<bool> {
        self.hall.as_ref()?.open().map(|open| !open)
    }

    fn in_wake_grace(&self) -> bool {
        self.lid_wake_until
            .is_some_and(|until| Instant::now() < until)
    }
}

impl InputSource for DeviceInput {
    fn poll(&mut self, now: Millis) -> Vec<RawEvent> {
        let mut out = std::mem::take(&mut *self.pending.lock().unwrap_or_else(|e| e.into_inner()));
        // Ignore stale SW_LID close edges arriving while the raw sensor reports the lid open.
        if out.iter().any(|ev| matches!(ev, RawEvent::Down(Btn::Lid))) {
            let physically_open = self.read_lid() == Some(false);
            if physically_open || self.in_wake_grace() {
                out.retain(|ev| !matches!(ev, RawEvent::Down(Btn::Lid)));
                self.lid_shut = Some(false);
            }
        }
        if self.hall.is_some() && now >= self.next_lid_poll {
            let gap = if self.lid_shut == Some(true) {
                LID_POLL_CLOSED_MS
            } else {
                LID_POLL_MS
            };
            self.next_lid_poll = now + gap;
            if let Some(shut) = self.read_lid() {
                if shut && self.in_wake_grace() {
                    return out;
                }
                if self.lid_shut != Some(shut) {
                    self.lid_shut = Some(shut);
                    if !shut {
                        self.lid_wake_until = None;
                    }
                    out.push(if shut {
                        RawEvent::Down(Btn::Lid)
                    } else {
                        RawEvent::Up(Btn::Lid)
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_wake_signals_waiting_thread_immediately_and_sync_lid_updates_state() {
        let wake = Arc::new(IdleWake::new());
        let seen = wake.seq();
        let wake_tx = wake.clone();
        let started = Instant::now();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            wake_tx.notify();
        });
        assert!(wake.wait_since(seen, Duration::from_millis(500)));
        assert!(started.elapsed() < Duration::from_millis(200));
        t.join().unwrap();

        let mut input = DeviceInput {
            held: Vec::new(),
            pending: Arc::new(Mutex::new(Vec::new())),
            wake,
            stick: Arc::new(AtomicBool::new(false)),
            right_stick: Arc::new(AtomicBool::new(false)),
            hall: None,
            lid_shut: Some(true),
            next_lid_poll: 999,
            lid_wake_until: None,
            touch: None,
        };
        input.sync_lid_state(false);
        assert_eq!(input.lid_shut, Some(false));
        assert_eq!(input.next_lid_poll, 0);
        assert!(input.in_wake_grace());
        assert!(!input.wait_for_event(Duration::from_millis(10)));
        input.pending.lock().unwrap().push(RawEvent::Down(Btn::A));
        assert!(input.wait_for_event(Duration::from_millis(10)));
    }

    #[test]
    fn stale_hallkey_zero_with_raw_gpio_open_wakes_and_does_not_reclose() {
        let dir = tempfile::tempdir().unwrap();
        let hall = dir.path().join("hallkey");
        let gpio = dir.path().join("gpio");
        std::fs::write(&hall, "1\n").unwrap();
        std::fs::write(
            &gpio,
            " gpio-135 (                    |hall switch         ) in  hi    \n",
        )
        .unwrap();
        let sensor = slot_power::LidSensor::new(hall.clone(), Some(gpio.clone()));
        assert_eq!(sensor.open(), Some(true));

        let mut input = DeviceInput {
            held: Vec::new(),
            pending: Arc::new(Mutex::new(Vec::new())),
            wake: Arc::new(IdleWake::new()),
            stick: Arc::new(AtomicBool::new(false)),
            right_stick: Arc::new(AtomicBool::new(false)),
            hall: Some(sensor),
            lid_shut: Some(true),
            next_lid_poll: 0,
            lid_wake_until: None,
            touch: None,
        };
        // Simulate quick open where driver left hallkey stuck at 0 while physical GPIO is hi.
        std::fs::write(&hall, "0\n").unwrap();
        let evs = input.poll(0);
        assert_eq!(evs, vec![RawEvent::Up(Btn::Lid)]);
        assert_eq!(input.lid_shut, Some(false));

        // Even after sync_lid_state(false), stale hallkey=0 with raw GPIO hi never re-closes.
        input.sync_lid_state(false);
        input.pending.lock().unwrap().push(RawEvent::Down(Btn::Lid));
        assert!(input.poll(1000).is_empty());
        assert_eq!(input.lid_shut, Some(false));

        // Real close (raw GPIO lo) fires immediately once wake grace ends.
        input.lid_wake_until = None;
        std::fs::write(
            &gpio,
            " gpio-135 (                    |hall switch         ) in  lo    \n",
        )
        .unwrap();
        assert_eq!(input.poll(2000), vec![RawEvent::Down(Btn::Lid)]);
        assert_eq!(input.lid_shut, Some(true));
    }
}
