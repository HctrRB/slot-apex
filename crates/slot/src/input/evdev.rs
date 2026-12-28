use std::path::{Path, PathBuf};

use slot_input::{Btn, RawEvent};

pub const EVENT_BYTES: usize = 24;

pub const EV_SYN: u16 = 0x00;
pub const SYN_REPORT: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_SW: u16 = 0x05;
pub const SW_LID: u16 = 0x00;

pub const EV_ABS: u16 = 0x03;
pub const ABS_HAT0X: u16 = 0x10;
pub const ABS_HAT0Y: u16 = 0x11;
pub const ABS_LSX: u16 = 0x02;
pub const ABS_LSY: u16 = 0x03;
pub const ABS_RSX: u16 = 0x04;
pub const ABS_RSY: u16 = 0x05;
pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const ABS_Z: u16 = 0x02;
pub const ABS_RZ: u16 = 0x05;
pub const ABS_GAS: u16 = 0x09;
pub const ABS_BRAKE: u16 = 0x0a;

pub const STICK_DEADZONE: i32 = 2048;
pub const STICK_RELEASE_DEADZONE: i32 = 1536;
pub const DSOS_STICK_DEADZONE: i32 = 900;

/// Calibration metadata read from `EVIOCGABS(axis)` for external Bluetooth/USB gamepads.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct AxisCal {
    pub center: i32,
    pub deadzone: i32,
    pub min: i32,
    pub max: i32,
}

impl AxisCal {
    pub fn from_abs_range(min: i32, max: i32, flat: i32) -> Self {
        let span = max.saturating_sub(min);
        let center = min + span / 2;
        let default_dz = (span / 5).max(16);
        let deadzone = flat.max(default_dz);
        Self {
            center,
            deadzone,
            min,
            max,
        }
    }

    pub fn tilt(&self, value: i32) -> i32 {
        let delta = value.saturating_sub(self.center);
        if delta > self.deadzone {
            1
        } else if delta < -self.deadzone {
            -1
        } else {
            0
        }
    }

    pub fn trigger_pressed(&self, value: i32) -> bool {
        let span = self.max.saturating_sub(self.min);
        if span <= 0 {
            return value > 0;
        }
        value > self.min + span / 2
    }
}

#[cfg(unix)]
pub fn read_abs_cal(file: &std::fs::File, axis: u16) -> Option<AxisCal> {
    use std::os::unix::io::AsRawFd;
    let mut absinfo = [0i32; 6];
    let len = std::mem::size_of_val(&absinfo) as u64;
    let request = (2u64 << 30) | (len << 16) | ((b'E' as u64) << 8) | (0x40 + u64::from(axis));
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), request as _, absinfo.as_mut_ptr()) };
    if rc < 0 {
        return None;
    }
    let [_val, min, max, _fuzz, flat, _res] = absinfo;
    (max > min).then(|| AxisCal::from_abs_range(min, max, flat))
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Keymap {
    #[default]
    BaseOs,
    DsOs,
    ExternalGamepad,
}

impl Keymap {
    pub fn from_is_dsos(flag: Option<&str>) -> Keymap {
        match flag {
            Some("1") => Keymap::DsOs,
            _ => Keymap::BaseOs,
        }
    }

    pub fn of_system() -> Keymap {
        Keymap::from_is_dsos(crate::baseos::var(IS_DSOS).as_deref())
    }

    pub fn of_release(env: Option<String>, release: &Path) -> Keymap {
        Keymap::from_is_dsos(crate::baseos::var_in(IS_DSOS, env, release).as_deref())
    }

    pub fn btn(self, code: u16) -> Option<Btn> {
        match self {
            Keymap::BaseOs => code_to_btn(code),
            Keymap::DsOs => dsos_code_to_btn(code),
            Keymap::ExternalGamepad => external_code_to_btn(code),
        }
    }

    pub fn to_raw(self, ev: Ev) -> Option<RawEvent> {
        let btn = match ev.kind {
            EV_KEY => self.btn(ev.code)?,
            EV_SW if ev.code == SW_LID => Btn::Lid,
            _ => return None,
        };
        match ev.value {
            0 => Some(RawEvent::Up(btn)),
            1 => Some(RawEvent::Down(btn)),
            _ => None,
        }
    }

    pub fn held_from_bits(self, bits: &[u8]) -> Vec<Btn> {
        bits.iter()
            .enumerate()
            .flat_map(|(i, byte)| {
                (0..8)
                    .filter(move |b| byte & (1 << b) != 0)
                    .map(move |b| i * 8 + b)
            })
            .filter_map(|code| u16::try_from(code).ok().and_then(|c| self.btn(c)))
            .collect()
    }

    pub fn held_keys(self, node: &Path) -> Vec<Btn> {
        use std::os::unix::io::AsRawFd;
        let Ok(file) = std::fs::File::open(node) else {
            return Vec::new();
        };
        let mut bits = [0u8; KEY_MAX / 8 + 1];
        let len = bits.len() as u64;
        let request = (2u64 << 30) | (len << 16) | ((b'E' as u64) << 8) | EVIOCGKEY_NR;
        let read = unsafe { libc::ioctl(file.as_raw_fd(), request as _, bits.as_mut_ptr()) };
        match read < 0 {
            true => Vec::new(),
            false => self.held_from_bits(&bits),
        }
    }

    pub fn pick_devices(self, dev: &Path, sys: &Path) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dev) else {
            return Vec::new();
        };
        let mut nodes: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("event"))
            })
            .collect();
        nodes.sort();
        nodes.retain(|node| {
            let Some(name) = node.file_name() else {
                return false;
            };
            self.wanted_node(&sys.join(name).join("device"))
        });
        nodes
    }

    fn wanted_node(self, device: &Path) -> bool {
        let cap = |file: &str| std::fs::read_to_string(device.join("capabilities").join(file));
        let keys = cap("key").unwrap_or_default();
        let lid = cap("sw").is_ok_and(|sw| has_bit(&sw, SW_LID));
        let wanted: &[u16] = match self {
            Keymap::BaseOs => &WANTED,
            Keymap::DsOs => &DSOS_WANTED,
            Keymap::ExternalGamepad => &EXTERNAL_WANTED,
        };
        lid || wanted.iter().any(|bit| has_bit(&keys, *bit))
    }

    pub fn has_stick(self, target: &str) -> bool {
        self == Keymap::DsOs || self == Keymap::ExternalGamepad || has_left_stick(target)
    }

    pub fn has_right_stick(self, target: &str) -> bool {
        self == Keymap::BaseOs && has_right_stick(target)
    }

    pub fn stick_axes(self) -> [u16; 2] {
        match self {
            Keymap::BaseOs => [ABS_LSX, ABS_LSY],
            Keymap::DsOs | Keymap::ExternalGamepad => [ABS_X, ABS_Y],
        }
    }

    pub fn right_stick_axes(self) -> Option<[u16; 2]> {
        match self {
            Keymap::BaseOs => Some([ABS_RSX, ABS_RSY]),
            Keymap::DsOs | Keymap::ExternalGamepad => None,
        }
    }

    fn stick_deadzone(self) -> i32 {
        match self {
            Keymap::BaseOs => STICK_DEADZONE,
            Keymap::DsOs | Keymap::ExternalGamepad => DSOS_STICK_DEADZONE,
        }
    }

    fn stick_release_deadzone(self) -> i32 {
        match self {
            Keymap::BaseOs => STICK_RELEASE_DEADZONE,
            Keymap::DsOs | Keymap::ExternalGamepad => DSOS_STICK_DEADZONE,
        }
    }
}

const IS_DSOS: &str = "IS_DSOS";

const LEFT_STICK_TARGETS: [&str; 6] = [
    "rg34xxsp",
    "rg35xxh",
    "rg35xxpro",
    "rg40xxh",
    "rg40xxv",
    "rgcubexx",
];

const RIGHT_STICK_TARGETS: [&str; 5] = ["rg34xxsp", "rg35xxh", "rg35xxpro", "rg40xxh", "rgcubexx"];

pub fn has_left_stick(target: &str) -> bool {
    LEFT_STICK_TARGETS.contains(&target)
}

pub fn has_right_stick(target: &str) -> bool {
    RIGHT_STICK_TARGETS.contains(&target)
}

#[derive(Default)]
pub struct Hat {
    keymap: Keymap,
    hat: [i32; 2],
    stick: [i32; 2],
    steers: bool,
    rstick: [i32; 2],
    rstick_dirty: bool,
    rstick_dir: Option<Btn>,
    right_stick: bool,
    abs_cal: Option<[AxisCal; 2]>,
    trig_cal: [Option<AxisCal>; 2],
    trig_held: [bool; 2],
}

impl Hat {
    pub fn new(keymap: Keymap) -> Hat {
        Hat {
            keymap,
            steers: keymap == Keymap::ExternalGamepad,
            ..Hat::default()
        }
    }

    pub fn set_abs_cal(&mut self, x: Option<AxisCal>, y: Option<AxisCal>) {
        if let (Some(cx), Some(cy)) = (x, y) {
            self.abs_cal = Some([cx, cy]);
        }
    }

    pub fn set_trigger_cal(&mut self, left: Option<AxisCal>, right: Option<AxisCal>) {
        self.trig_cal = [left, right];
    }

    pub fn takes(&self, ev: Ev) -> bool {
        match ev.kind {
            EV_ABS => true,
            EV_SYN => ev.code == SYN_REPORT,
            EV_KEY => self.key_axis(ev.code).is_some(),
            _ => false,
        }
    }

    fn key_axis(&self, code: u16) -> Option<(usize, i32)> {
        match self.keymap.btn(code)? {
            Btn::Up => Some((1, -1)),
            Btn::Down => Some((1, 1)),
            Btn::Left => Some((0, -1)),
            Btn::Right => Some((0, 1)),
            _ => None,
        }
    }

    pub fn steer_with_stick(&mut self, on: bool) {
        self.steers = on;
    }

    pub fn enable_right_stick(&mut self, on: bool) {
        self.right_stick = on;
    }

    pub fn feed(&mut self, ev: Ev) -> Vec<RawEvent> {
        if ev.kind == EV_SYN && ev.code == SYN_REPORT {
            return self.sync_right_stick();
        }
        if ev.kind == EV_ABS {
            if self.keymap == Keymap::ExternalGamepad {
                let trig = match ev.code {
                    ABS_Z | ABS_BRAKE => Some((0usize, Btn::L2)),
                    ABS_RZ | ABS_GAS => Some((1usize, Btn::R2)),
                    _ => None,
                };
                if let Some((idx, btn)) = trig {
                    let cal = self.trig_cal[idx].unwrap_or(AxisCal {
                        center: 127,
                        deadzone: 64,
                        min: 0,
                        max: 255,
                    });
                    let down = cal.trigger_pressed(ev.value);
                    if down != self.trig_held[idx] {
                        self.trig_held[idx] = down;
                        return vec![if down {
                            RawEvent::Down(btn)
                        } else {
                            RawEvent::Up(btn)
                        }];
                    }
                    return Vec::new();
                }
            }
            if let Some([rsx, rsy]) = self.keymap.right_stick_axes() {
                if ev.code == rsx || ev.code == rsy {
                    return self.feed_right_stick(ev.code == rsy, ev.value);
                }
            }
        }
        let deadzone = self.keymap.stick_deadzone();
        let tilt_axis = |axis: usize, v: i32| match self.abs_cal {
            Some(cals) => cals[axis].tilt(v),
            None => match v {
                v if v > deadzone => 1,
                v if v < -deadzone => -1,
                _ => 0,
            },
        };
        let steer = |axis: usize, v: i32| {
            if self.steers || self.keymap == Keymap::ExternalGamepad {
                tilt_axis(axis, v)
            } else {
                0
            }
        };
        let [stick_x, stick_y] = self.keymap.stick_axes();
        let (axis, from_stick, value) = match ev.kind {
            EV_KEY => {
                let Some((axis, way)) = self.key_axis(ev.code) else {
                    return Vec::new();
                };
                match ev.value {
                    1 => (axis, false, way),
                    0 if self.hat[axis] == way => (axis, false, 0),
                    _ => return Vec::new(),
                }
            }
            EV_ABS => match ev.code {
                ABS_HAT0X => (0, false, ev.value.signum()),
                ABS_HAT0Y => (1, false, ev.value.signum()),
                c if c == stick_x => (0, true, steer(0, ev.value)),
                c if c == stick_y => (1, true, steer(1, ev.value)),
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        let was = self.held(axis);
        match from_stick {
            true => self.stick[axis] = value,
            false => self.hat[axis] = value,
        }
        let now = self.held(axis);
        if now == was {
            return Vec::new();
        }
        let ends = [[Btn::Left, Btn::Right], [Btn::Up, Btn::Down]][axis];
        let btn = |v: i32| ends[usize::from(v > 0)];
        let mut out = Vec::new();
        if was != 0 {
            out.push(RawEvent::Up(btn(was)));
        }
        if now != 0 {
            out.push(RawEvent::Down(btn(now)));
        }
        out
    }

    fn held(&self, axis: usize) -> i32 {
        match self.hat[axis] {
            0 => self.stick[axis],
            hat => hat,
        }
    }

    fn feed_right_stick(&mut self, y_axis: bool, value: i32) -> Vec<RawEvent> {
        if !self.right_stick {
            self.rstick = [0, 0];
            self.rstick_dirty = false;
            return self
                .rstick_dir
                .take()
                .into_iter()
                .map(RawEvent::Up)
                .collect();
        }
        self.rstick[usize::from(y_axis)] = value;
        self.rstick_dirty = true;
        Vec::new()
    }

    fn sync_right_stick(&mut self) -> Vec<RawEvent> {
        if !self.right_stick {
            self.rstick = [0, 0];
            self.rstick_dirty = false;
            return self
                .rstick_dir
                .take()
                .into_iter()
                .map(RawEvent::Up)
                .collect();
        }
        if !self.rstick_dirty {
            return Vec::new();
        }
        self.rstick_dirty = false;
        let [rx, ry] = self.rstick;
        let engage = self.keymap.stick_deadzone().unsigned_abs();
        let release = self.keymap.stick_release_deadzone();
        let (ax, ay) = (rx.unsigned_abs(), ry.unsigned_abs());
        let now = if ax.max(ay) > engage {
            if ax > ay {
                Some(if rx > 0 {
                    Btn::RStickRight
                } else {
                    Btn::RStickLeft
                })
            } else if ay > ax {
                Some(if ry > 0 {
                    Btn::RStickDown
                } else {
                    Btn::RStickUp
                })
            } else {
                match self.rstick_dir {
                    Some(Btn::RStickRight) if rx > 0 => Some(Btn::RStickRight),
                    Some(Btn::RStickLeft) if rx < 0 => Some(Btn::RStickLeft),
                    Some(Btn::RStickDown) if ry > 0 => Some(Btn::RStickDown),
                    Some(Btn::RStickUp) if ry < 0 => Some(Btn::RStickUp),
                    _ => Some(if ry > 0 {
                        Btn::RStickDown
                    } else {
                        Btn::RStickUp
                    }),
                }
            }
        } else {
            self.rstick_dir.filter(|cur| match cur {
                Btn::RStickRight => rx > release,
                Btn::RStickLeft => rx < -release,
                Btn::RStickDown => ry > release,
                Btn::RStickUp => ry < -release,
                _ => false,
            })
        };
        if now == self.rstick_dir {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(was) = self.rstick_dir {
            out.push(RawEvent::Up(was));
        }
        if let Some(btn) = now {
            out.push(RawEvent::Down(btn));
        }
        self.rstick_dir = now;
        out
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Ev {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

pub fn decode(bytes: &[u8]) -> Option<Ev> {
    let packet: &[u8; EVENT_BYTES] = bytes.get(..EVENT_BYTES)?.try_into().ok()?;
    Some(Ev {
        kind: u16::from_le_bytes([packet[16], packet[17]]),
        code: u16::from_le_bytes([packet[18], packet[19]]),
        value: i32::from_le_bytes([packet[20], packet[21], packet[22], packet[23]]),
    })
}

const KEY_MAX: usize = 0x2ff;
const EVIOCGKEY_NR: u64 = 0x18;

pub fn dsos_code_to_btn(code: u16) -> Option<Btn> {
    Some(match code {
        0x131 => Btn::A,
        0x130 => Btn::B,
        0x133 => Btn::X,
        0x134 => Btn::Y,
        0x136 => Btn::L1,
        0x137 => Btn::R1,
        0x138 => Btn::L2,
        0x139 => Btn::R2,
        0x13a => Btn::Select,
        0x13b => Btn::Start,
        0x135 => Btn::Menu,
        0x220 => Btn::Up,
        0x221 => Btn::Down,
        0x222 => Btn::Left,
        0x223 => Btn::Right,
        115 => Btn::VolUp,
        114 => Btn::VolDown,
        116 => Btn::Power,
        _ => return None,
    })
}

const DSOS_WANTED: [u16; 18] = [
    0x130, 0x131, 0x133, 0x134, 0x135, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x220, 0x221,
    0x222, 0x223, 115, 114, 116,
];

pub fn code_to_btn(code: u16) -> Option<Btn> {
    Some(match code {
        0x130 => Btn::A,
        0x131 => Btn::B,
        0x132 => Btn::Y,
        0x133 => Btn::X,
        0x134 => Btn::L1,
        0x135 => Btn::R1,
        0x136 => Btn::Select,
        0x137 => Btn::Start,
        0x138 => Btn::Menu,
        0x139 => Btn::L3,
        0x13a => Btn::L2,
        0x13b => Btn::R2,
        0x13c => Btn::R3,
        115 => Btn::VolUp,
        114 => Btn::VolDown,
        116 => Btn::Power,
        _ => return None,
    })
}

const WANTED: [u16; 17] = [
    0x130, 0x131, 0x132, 0x133, 0x134, 0x135, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c,
    0x162, 115, 114, 116,
];

pub fn external_code_to_btn(code: u16) -> Option<Btn> {
    Some(match code {
        0x131 => Btn::A,      // BTN_EAST (Switch/Nintendo A position)
        0x130 => Btn::B,      // BTN_SOUTH
        0x133 => Btn::X,      // BTN_NORTH
        0x134 => Btn::Y,      // BTN_WEST
        0x136 => Btn::L1,     // BTN_TL
        0x137 => Btn::R1,     // BTN_TR
        0x138 => Btn::L2,     // BTN_TL2
        0x139 => Btn::R2,     // BTN_TR2
        0x13a => Btn::Select, // BTN_SELECT
        0x13b => Btn::Start,  // BTN_START
        0x13c => Btn::Menu,   // BTN_MODE (Guide/Home)
        0x13d => Btn::L3,     // BTN_THUMBL
        0x13e => Btn::R3,     // BTN_THUMBR
        0x220 => Btn::Up,
        0x221 => Btn::Down,
        0x222 => Btn::Left,
        0x223 => Btn::Right,
        _ => return None,
    })
}

const EXTERNAL_WANTED: [u16; 17] = [
    0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e,
    0x220, 0x221, 0x222, 0x223,
];

/// Returns true when `node` exposes standard Linux gamepad `BTN_SOUTH` (`0x130`)
/// (used by hotplug to detect newly connected Bluetooth or USB-C OTG controllers).
pub fn is_external_gamepad(sys: &Path, node: &Path) -> bool {
    let Some(name) = node.file_name() else {
        return false;
    };
    let device = sys.join(name).join("device");
    let keys = std::fs::read_to_string(device.join("capabilities/key")).unwrap_or_default();
    has_bit(&keys, 0x130)
}

pub use slot_power::has_bit;

pub fn device_name(sys: &Path, node: &Path) -> String {
    node.file_name()
        .and_then(|n| std::fs::read_to_string(sys.join(n).join("device/name")).ok())
        .map(|n| n.trim().to_string())
        .unwrap_or_else(|| node.display().to_string())
}

#[cfg(test)]
mod external_gamepad_tests {
    use super::*;

    #[test]
    fn maps_standard_bluetooth_gamepad_buttons_and_calibrated_axes() {
        let km = Keymap::ExternalGamepad;
        assert_eq!(km.btn(0x131), Some(Btn::A));
        assert_eq!(km.btn(0x130), Some(Btn::B));
        assert_eq!(km.btn(0x13c), Some(Btn::Menu));
        assert_eq!(km.btn(0x220), Some(Btn::Up));

        let mut hat = Hat::new(km);
        // 0..255 DualSense/8BitDo style stick
        let c = AxisCal::from_abs_range(0, 255, 10);
        hat.set_abs_cal(Some(c), Some(c));
        assert_eq!(
            hat.feed(Ev {
                kind: EV_ABS,
                code: ABS_X,
                value: 127
            }),
            vec![]
        );
        assert_eq!(
            hat.feed(Ev {
                kind: EV_ABS,
                code: ABS_X,
                value: 250
            }),
            vec![RawEvent::Down(Btn::Right)]
        );
        assert_eq!(
            hat.feed(Ev {
                kind: EV_ABS,
                code: ABS_X,
                value: 128
            }),
            vec![RawEvent::Up(Btn::Right)]
        );

        // -32768..32767 Xbox style calibration
        let xb = AxisCal::from_abs_range(-32768, 32767, 2000);
        hat.set_abs_cal(Some(xb), Some(xb));
        assert_eq!(xb.tilt(0), 0);
        assert_eq!(xb.tilt(-30000), -1);

        // Analog triggers ABS_Z / ABS_RZ -> L2 / R2 edges
        hat.set_trigger_cal(
            Some(AxisCal::from_abs_range(0, 1023, 0)),
            Some(AxisCal::from_abs_range(0, 255, 0)),
        );
        assert_eq!(
            hat.feed(Ev {
                kind: EV_ABS,
                code: ABS_Z,
                value: 800
            }),
            vec![RawEvent::Down(Btn::L2)]
        );
        assert_eq!(
            hat.feed(Ev {
                kind: EV_ABS,
                code: ABS_Z,
                value: 100
            }),
            vec![RawEvent::Up(Btn::L2)]
        );
        assert_eq!(
            hat.feed(Ev {
                kind: EV_ABS,
                code: ABS_RZ,
                value: 220
            }),
            vec![RawEvent::Down(Btn::R2)]
        );
    }
}
