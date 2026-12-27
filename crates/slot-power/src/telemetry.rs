//! Lightweight hardware telemetry sampler (SoC temperature, battery %, and power draw in Watts).
//!
//! Reads `/sys/class/thermal` and `/sys/class/power_supply` at most once per second so the live
//! technical HUD adds zero frame-loop overhead.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SAMPLE_PERIOD: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TelemetrySnapshot {
    pub temp_c: Option<f32>,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub power_watts: Option<f32>,
}

impl TelemetrySnapshot {
    /// Formats a compact single-line HUD pill, e.g. `"120 FPS · 43°C · 84% 1.3W"`.
    pub fn format_hud(&self, fps: f32) -> String {
        let mut parts = Vec::with_capacity(3);
        if fps > 0.5 {
            parts.push(format!("{fps:.0} FPS"));
        }
        if let Some(t) = self.temp_c {
            parts.push(format!("{t:.0}°C"));
        }
        match (self.battery_pct, self.power_watts) {
            (Some(pct), Some(w)) if w > 0.05 => {
                let sign = if self.charging { "+" } else { "" };
                parts.push(format!("{pct}% {sign}{w:.1}W"));
            }
            (Some(pct), _) => {
                let bolt = if self.charging { "+" } else { "" };
                parts.push(format!("{pct}%{bolt}"));
            }
            (None, Some(w)) if w > 0.05 => parts.push(format!("{w:.1}W")),
            _ => {}
        }
        parts.join("  ")
    }
}

pub struct TelemetrySampler {
    sysfs: PathBuf,
    last_sample: Option<Instant>,
    cached: TelemetrySnapshot,
}

impl Default for TelemetrySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetrySampler {
    pub fn new() -> Self {
        Self::at(Path::new("/sys"))
    }

    pub fn at(sysfs: &Path) -> Self {
        Self {
            sysfs: sysfs.to_path_buf(),
            last_sample: None,
            cached: TelemetrySnapshot::default(),
        }
    }

    pub fn sample(&mut self, now: Instant) -> &TelemetrySnapshot {
        let due = self
            .last_sample
            .is_none_or(|t| now.saturating_duration_since(t) >= SAMPLE_PERIOD);
        if due {
            self.last_sample = Some(now);
            self.cached = read_sysfs(&self.sysfs);
        }
        &self.cached
    }
}

pub fn read_sysfs(sysfs: &Path) -> TelemetrySnapshot {
    let temp_c = read_temp_c(&sysfs.join("class/thermal"));
    let (battery_pct, charging, power_watts) = read_battery(&sysfs.join("class/power_supply"));
    TelemetrySnapshot {
        temp_c,
        battery_pct,
        charging,
        power_watts,
    }
}

fn read_i64(path: &Path) -> Option<i64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn read_temp_c(thermal_dir: &Path) -> Option<f32> {
    for zone in ["thermal_zone0", "thermal_zone1"] {
        if let Some(raw) = read_i64(&thermal_dir.join(zone).join("temp")) {
            let c = if raw.abs() >= 1000 {
                raw as f32 / 1000.0
            } else {
                raw as f32
            };
            if (0.0..130.0).contains(&c) {
                return Some(c);
            }
        }
    }
    None
}

fn read_battery(psy_dir: &Path) -> (Option<u8>, bool, Option<f32>) {
    let Ok(entries) = fs::read_dir(psy_dir) else {
        return (None, false, None);
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let is_bat = fs::read_to_string(dir.join("type")).is_ok_and(|t| t.trim() == "Battery");
        if !is_bat {
            continue;
        }
        let pct = read_i64(&dir.join("capacity")).map(|c| c.clamp(0, 100) as u8);
        let charging = fs::read_to_string(dir.join("status"))
            .is_ok_and(|s| matches!(s.trim(), "Charging" | "Full"));
        let power_watts = if let Some(uw) = read_i64(&dir.join("power_now")) {
            Some((uw.unsigned_abs() as f32) / 1_000_000.0)
        } else if let (Some(uv), Some(ua)) = (
            read_i64(&dir.join("voltage_now")),
            read_i64(&dir.join("current_now")),
        ) {
            let w = (uv.unsigned_abs() as f64 * ua.unsigned_abs() as f64) / 1_000_000_000_000.0;
            Some(w as f32)
        } else {
            None
        };
        return (pct, charging, power_watts.filter(|w| *w < 25.0));
    }
    (None, false, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_temp_battery_and_watts_from_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        let tz = dir.path().join("class/thermal/thermal_zone0");
        let bat = dir.path().join("class/power_supply/axp2202-battery");
        fs::create_dir_all(&tz).unwrap();
        fs::create_dir_all(&bat).unwrap();
        fs::write(tz.join("temp"), "44500\n").unwrap();
        fs::write(bat.join("type"), "Battery\n").unwrap();
        fs::write(bat.join("capacity"), "83\n").unwrap();
        fs::write(bat.join("status"), "Discharging\n").unwrap();
        fs::write(bat.join("voltage_now"), "3950000\n").unwrap();
        fs::write(bat.join("current_now"), "-340000\n").unwrap();

        let mut sampler = TelemetrySampler::at(dir.path());
        let snap = sampler.sample(Instant::now());
        assert_eq!(snap.battery_pct, Some(83));
        assert!(!snap.charging);
        assert!((snap.temp_c.unwrap() - 44.5).abs() < 0.1);
        assert!((snap.power_watts.unwrap() - 1.343).abs() < 0.05);
        let hud = snap.format_hud(119.8);
        assert_eq!(hud, "120 FPS  44°C  83% 1.3W");
    }
}
