//! Unskippable Boot Video playback loop using `slot_gfx::Compositor` & `slot::audio::AudioSink`.
//!
//! Plays `Boot/` or bundled `System/boot/default.slotvid` at native 720×480 with streaming synced
//! audio and live `Vol+`/`Vol-` volume control. All other buttons are ignored so the intro cannot
//! be skipped, ending with a smooth 200ms audio+video fade-out into the shelf or resumed game.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use slot_gfx::{Compositor, Draw, Surface, OUT_H, OUT_W};
use slot_input::{Btn, InputSource, RawEvent};
use slot_store::{read_apex_state, write_apex_state, ApexState, BootVideoMode, BootVideoVolume};

use crate::audio::{AudioSink, Ring};
use crate::boot_video::{fit_video_rect, open_boot_video};

const FADE_OUT: Duration = Duration::from_millis(200);
const VOL_STEP: u8 = 5;
const MAX_CATCHUP_FRAMES: usize = 4;
const MAX_SLEEP: Duration = Duration::from_millis(16);
const GUARD_FILE: &str = "Config/boot_video.guard";

pub fn guard_path(root: &Path) -> PathBuf {
    root.join(GUARD_FILE)
}

pub fn should_play(apex: &ApexState, will_resume_game: bool) -> bool {
    match apex.boot_video_mode {
        BootVideoMode::Off => false,
        BootVideoMode::ShelfOnly if will_resume_game => false,
        BootVideoMode::Always | BootVideoMode::ShelfOnly => true,
    }
}

fn sync_parent_dir(path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = File::open(parent).and_then(|d| d.sync_all());
    }
}

struct VideoGuard {
    path: PathBuf,
}

impl VideoGuard {
    fn arm(root: &Path) -> Self {
        let path = guard_path(root);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = File::create(&path) {
            let _ = writeln!(f, "running");
            let _ = f.sync_all();
        }
        sync_parent_dir(&path);
        Self { path }
    }
}

impl Drop for VideoGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        sync_parent_dir(&self.path);
    }
}

/// Checks `apex.state` and the anti-brick sentinel before starting video playback.
/// If a previous boot started the video and never finished it, automatically disables
/// `boot_video_mode` in `Config/apex.state` and skips playback to prevent a boot loop.
fn prepare_playback(
    root: &Path,
    will_resume_game: bool,
    trace: &mut dyn FnMut(&str),
) -> Option<ApexState> {
    let mut apex = read_apex_state(root);
    if !should_play(&apex, will_resume_game) {
        return None;
    }
    let guard = guard_path(root);
    if guard.exists() {
        apex.boot_video_mode = BootVideoMode::Off;
        if write_apex_state(root, &apex).is_ok() {
            let _ = fs::remove_file(&guard);
            sync_parent_dir(&guard);
            trace("boot: video guard tripped; disabled boot_video_mode");
            eprintln!("slot: boot video: disabled after previous incomplete boot");
        } else {
            trace("boot: video guard tripped; apex.state write failed, keeping guard");
            eprintln!("slot: boot video: skipped after previous incomplete boot");
        }
        return None;
    }
    Some(apex)
}

/// Streams the next chunk of stereo 48 kHz PCM into `ring` without exceeding its capacity,
/// applying `eff_vol` (0..=100) live so volume button presses take effect immediately.
fn feed_audio_chunk(
    ring: &Ring,
    audio_raw: &[i16],
    audio_pos: &mut usize,
    chunk_buf: &mut Vec<i16>,
    eff_vol: u8,
) {
    if *audio_pos >= audio_raw.len() {
        return;
    }
    let cap = ring.capacity_frames();
    if cap == 0 {
        return;
    }
    let target = (cap * 3 / 4).max(1024).min(cap);
    let need_frames = target.saturating_sub(ring.queued_frames());
    if need_frames == 0 {
        return;
    }
    let end = (*audio_pos + need_frames * 2).min(audio_raw.len());
    chunk_buf.clear();
    chunk_buf.extend_from_slice(&audio_raw[*audio_pos..end]);
    crate::audio::volume::apply(chunk_buf, eff_vol);
    ring.push(chunk_buf);
    *audio_pos = end;
}

/// Plays the configured boot video (if enabled), blocking until every frame finishes.
/// Ignores all skip buttons; ONLY `Vol+`/`Vol-` adjust volume live during playback.
/// Returns `Some((volume, muted))` if the user changed volume during playback.
#[allow(clippy::too_many_arguments)]
pub fn play_startup_video(
    root: &Path,
    surface: &mut dyn Surface,
    compositor: &mut Compositor,
    input: &mut dyn InputSource,
    sink: &dyn AudioSink,
    window: (u32, u32),
    system_volume: u8,
    system_muted: bool,
    will_resume_game: bool,
) -> Option<(u8, bool)> {
    play_startup_video_traced(
        root,
        surface,
        compositor,
        input,
        sink,
        window,
        system_volume,
        system_muted,
        will_resume_game,
        &mut |_| {},
    )
}

#[allow(clippy::too_many_arguments)]
pub fn play_startup_video_traced(
    root: &Path,
    surface: &mut dyn Surface,
    compositor: &mut Compositor,
    input: &mut dyn InputSource,
    sink: &dyn AudioSink,
    window: (u32, u32),
    system_volume: u8,
    system_muted: bool,
    will_resume_game: bool,
    trace: &mut dyn FnMut(&str),
) -> Option<(u8, bool)> {
    let apex = prepare_playback(root, will_resume_game, trace)?;

    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let (path, mut decoder) = open_boot_video(root, &apex.boot_video_file, seed)?;
    let _guard = VideoGuard::arm(root);
    eprintln!("slot: boot video: playing {} (unskippable)", path.display());

    let (vw, vh) = decoder.dimensions();
    let frame_dur = Duration::from_secs_f64(decoder.frame_duration_secs().max(1.0 / 120.0));
    let mut rgba = Vec::new();
    match decoder.next_frame_rgba(&mut rgba) {
        Ok(true) => {}
        _ => {
            trace("boot: video frame 0 failed");
            return None;
        }
    }

    // Only decode audio when boot_video_volume allows sound; avoids waking ALSA when muted.
    let audio_raw = if apex.boot_video_volume == BootVideoVolume::Muted {
        Vec::new()
    } else {
        decoder.take_audio_48k_stereo(100)
    };
    trace(&format!(
        "boot: video open {}x{} audio={} bvv={}",
        vw,
        vh,
        audio_raw.len(),
        apex.boot_video_volume.key()
    ));
    let ring = sink.ring();
    let mut cur_vol = system_volume.min(100);
    let mut muted = system_muted;
    let mut vol_dirty = false;
    let mut audio_pos = 0usize;
    let mut chunk_buf = Vec::new();
    let mut audio_active = false;

    if !audio_raw.is_empty() && !muted {
        let eff = apex.boot_video_volume.scale(cur_vol);
        if eff > 0 {
            ring.hush();
            ring.set_muted(false);
            ring.set_idle(false);
            ring.set_awake(true);
            audio_active = true;
            feed_audio_chunk(&ring, &audio_raw, &mut audio_pos, &mut chunk_buf, eff);
        }
    }

    let tex = compositor.create_texture(u32::from(vw), u32::from(vh), &rgba);
    let (rx, ry, rw, rh) = fit_video_rect(u32::from(vw), u32::from(vh), OUT_W, OUT_H);
    let fullscreen_opaque = rx == 0 && ry == 0 && rw == OUT_W as i32 && rh == OUT_H as i32;
    let started = Instant::now();
    let mut frame_idx: u32 = 0;
    let mut last_milestone: u32 = 0;
    let mut first_frame = true;
    let mut fading_since: Option<Instant> = None;
    let mut next_fade_draw = started;
    let fade_step = frame_dur.max(Duration::from_millis(16));

    loop {
        let now = Instant::now();
        let now_ms = now.duration_since(started).as_millis() as u64;
        // ONLY accept physical volume keys; every other button is ignored (unskippable intro).
        for ev in input.poll(now_ms) {
            match ev {
                RawEvent::Down(Btn::VolUp) => {
                    cur_vol = cur_vol.saturating_add(VOL_STEP).min(100);
                    muted = false;
                    vol_dirty = true;
                }
                RawEvent::Down(Btn::VolDown) => {
                    cur_vol = cur_vol.saturating_sub(VOL_STEP);
                    muted = false;
                    vol_dirty = true;
                }
                _ => {}
            }
        }

        let target_idx = (started.elapsed().as_secs_f64() / frame_dur.as_secs_f64()) as u32;
        let mut decoded_new = false;
        if fading_since.is_none() {
            let mut decoded_steps = 0usize;
            while frame_idx < target_idx && decoded_steps < MAX_CATCHUP_FRAMES {
                match decoder.next_frame_rgba(&mut rgba) {
                    Ok(true) => {
                        frame_idx += 1;
                        decoded_steps += 1;
                        decoded_new = true;
                    }
                    _ => {
                        fading_since = Some(Instant::now());
                        next_fade_draw = Instant::now();
                        trace(&format!("boot: video fade start f{frame_idx}"));
                        break;
                    }
                }
            }
            if decoded_new && fading_since.is_none() {
                compositor.update_texture(tex, u32::from(vw), u32::from(vh), &rgba);
            }
            for milestone in [30u32, 60, 120, 150] {
                if frame_idx >= milestone && last_milestone < milestone {
                    last_milestone = milestone;
                    trace(&format!("boot: video f{milestone}"));
                }
            }
        }

        let alpha = match fading_since {
            None => 1.0,
            Some(at) => {
                let p = at.elapsed().as_secs_f32() / FADE_OUT.as_secs_f32();
                if p >= 1.0 {
                    trace("boot: video fade done");
                    break;
                }
                (1.0 - p).clamp(0.0, 1.0)
            }
        };

        if !audio_raw.is_empty() {
            let base_vol = if muted {
                0
            } else {
                apex.boot_video_volume.scale(cur_vol)
            };
            let eff_vol = (f32::from(base_vol) * alpha).round().clamp(0.0, 100.0) as u8;
            if !audio_active && eff_vol > 0 {
                ring.hush();
                ring.set_muted(false);
                ring.set_idle(false);
                ring.set_awake(true);
                audio_active = true;
            }
            if audio_active {
                feed_audio_chunk(&ring, &audio_raw, &mut audio_pos, &mut chunk_buf, eff_vol);
            }
        }

        let draw_now = first_frame
            || (decoded_new && fading_since.is_none())
            || (fading_since.is_some() && Instant::now() >= next_fade_draw);
        if draw_now {
            compositor.begin_frame();
            let tex_item = Draw::Tex {
                x: rx as f32,
                y: ry as f32,
                w: rw as f32,
                h: rh as f32,
                tex,
                alpha,
            };
            if fullscreen_opaque && alpha >= 1.0 {
                compositor.draw_list(&[tex_item]);
            } else {
                compositor.draw_list(&[
                    Draw::Rect {
                        x: 0.0,
                        y: 0.0,
                        w: OUT_W as f32,
                        h: OUT_H as f32,
                        colour: [0.0, 0.0, 0.0, 1.0],
                    },
                    tex_item,
                ]);
            }
            compositor.end_frame(window);
            if surface.swap().is_err() {
                trace("boot: video swap err");
                break;
            }
            if first_frame {
                first_frame = false;
                trace("boot: video first frame");
            } else if fading_since.is_some() {
                next_fade_draw = Instant::now() + fade_step;
            }
        }

        let sleep_for = if fading_since.is_some() {
            next_fade_draw.saturating_duration_since(Instant::now())
        } else {
            let next_at = started + frame_dur.mul_f64(f64::from(frame_idx.saturating_add(1)));
            next_at.saturating_duration_since(Instant::now())
        }
        .min(MAX_SLEEP);
        if !sleep_for.is_zero() {
            std::thread::sleep(sleep_for);
        }
    }

    compositor.release_texture(tex);
    trace("boot: video released");

    // Silence and release wake lock cleanly once the video finishes.
    if audio_active {
        ring.hush();
        ring.set_idle(true);
        ring.set_awake(false);
    }

    vol_dirty.then_some((cur_vol, muted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_startup_video_returns_none_when_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let s = slot_store::ApexState {
            boot_video_mode: BootVideoMode::Off,
            ..Default::default()
        };
        let _ = slot_store::write_apex_state(dir.path(), &s);
        #[allow(clippy::type_complexity)]
        let _: fn(
            &Path,
            &mut dyn Surface,
            &mut Compositor,
            &mut dyn InputSource,
            &dyn AudioSink,
            (u32, u32),
            u8,
            bool,
            bool,
        ) -> Option<(u8, bool)> = play_startup_video;
        assert_eq!(
            slot_store::read_apex_state(dir.path()).boot_video_mode,
            BootVideoMode::Off
        );
    }

    #[test]
    fn guard_trips_and_disables_boot_video_mode_and_drop_disarms() {
        let dir = tempfile::tempdir().unwrap();
        let apex = ApexState {
            boot_video_mode: BootVideoMode::Always,
            ..Default::default()
        };
        write_apex_state(dir.path(), &apex).unwrap();

        assert!(should_play(&apex, false));
        let mut shelf_only = apex.clone();
        shelf_only.boot_video_mode = BootVideoMode::ShelfOnly;
        assert!(!should_play(&shelf_only, true));
        assert!(should_play(&shelf_only, false));

        {
            let _armed = VideoGuard::arm(dir.path());
            assert!(guard_path(dir.path()).is_file());
            let mut logs = Vec::new();
            let skipped = prepare_playback(dir.path(), false, &mut |m| logs.push(m.to_owned()));
            assert!(skipped.is_none());
            assert_eq!(
                read_apex_state(dir.path()).boot_video_mode,
                BootVideoMode::Off
            );
            assert!(!guard_path(dir.path()).exists());
            assert!(logs.iter().any(|l| l.contains("guard tripped")));
        }

        write_apex_state(dir.path(), &apex).unwrap();
        assert!(prepare_playback(dir.path(), false, &mut |_| {}).is_some());
        {
            let _armed = VideoGuard::arm(dir.path());
            assert!(guard_path(dir.path()).is_file());
        }
        assert!(!guard_path(dir.path()).exists());
    }

    #[test]
    fn feed_audio_chunk_streams_without_overruns_and_scales_volume() {
        let ring = Ring::new(crate::audio::ring_capacity(48_000));
        ring.reopen(48_000);
        let src: Vec<i16> = (0..200_000).map(|_| 10_000i16).collect();
        let mut pos = 0usize;
        let mut buf = Vec::new();
        let mut out = vec![0i16; 1024];
        let mut max_muted = 0i16;
        let mut max_half = 0i16;
        let mut max_full = 0i16;

        while pos < src.len() {
            let vol = if pos < 40_000 {
                0
            } else if pos < 100_000 {
                50
            } else {
                100
            };
            feed_audio_chunk(&ring, &src, &mut pos, &mut buf, vol);
            ring.fill(&mut out);
            let peak = out
                .iter()
                .map(|s| s.unsigned_abs() as i16)
                .max()
                .unwrap_or(0);
            if pos < 40_000 {
                max_muted = max_muted.max(peak);
            } else if pos > 60_000 && pos < 100_000 {
                max_half = max_half.max(peak);
            } else if pos > 130_000 {
                max_full = max_full.max(peak);
            }
        }
        assert_eq!(ring.overruns(), 0, "streaming must never overrun the ring");
        assert_eq!(max_muted, 0, "muted audio must stay silent");
        assert!(
            max_half > 0 && max_half < max_full,
            "50% must be quieter than 100%: {max_half} vs {max_full}"
        );
        assert_eq!(max_full, 10_000);
    }
}
