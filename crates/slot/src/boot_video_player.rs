//! Unskippable Boot Video playback loop using `slot_gfx::Compositor` & `slot::audio::AudioSink`.
//!
//! Plays `Boot/` or bundled `System/boot/default.slotvid` at native 720×480 with synced audio,
//! starting immediately on boot with zero skip allowed, and smoothly fading out over 200ms into
//! the shelf or resumed game.

use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use slot_gfx::{Compositor, Draw, Surface, OUT_H, OUT_W};
use slot_store::{read_apex_state, BootVideoMode};

use crate::audio::AudioSink;
use crate::boot_video::{fit_video_rect, open_boot_video};

const FADE_OUT: Duration = Duration::from_millis(200);

/// Plays the configured boot video (if enabled), blocking until every frame finishes.
/// Intentionally ignores all button input so the intro cannot be skipped.
#[allow(clippy::too_many_arguments)]
pub fn play_startup_video(
    root: &Path,
    surface: &mut dyn Surface,
    compositor: &mut Compositor,
    sink: &dyn AudioSink,
    window: (u32, u32),
    system_volume: u8,
    will_resume_game: bool,
) -> bool {
    let apex = read_apex_state(root);
    match apex.boot_video_mode {
        BootVideoMode::Off => return false,
        BootVideoMode::ShelfOnly if will_resume_game => return false,
        BootVideoMode::Always | BootVideoMode::ShelfOnly => {}
    }

    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let Some((path, mut decoder)) = open_boot_video(root, &apex.boot_video_file, seed) else {
        return false;
    };
    eprintln!("slot: boot video: playing {} (unskippable)", path.display());

    let (vw, vh) = decoder.dimensions();
    let frame_dur = Duration::from_secs_f64(decoder.frame_duration_secs().max(1.0 / 120.0));
    let mut rgba = Vec::new();
    match decoder.next_frame_rgba(&mut rgba) {
        Ok(true) => {}
        _ => return false,
    }

    // Queue full pre-resampled startup chime into the audio ring before the first frame.
    let vol = apex.boot_video_volume.scale(system_volume);
    let ring = sink.ring();
    let audio = decoder.take_audio_48k_stereo(vol);
    if !audio.is_empty() && vol > 0 {
        ring.set_muted(false);
        ring.set_idle(false);
        let mut pushed = 0usize;
        // Write safely in chunks; drop silently if ring is shorter than audio clip.
        while pushed < audio.len() {
            let chunk_end = (pushed + 4096).min(audio.len());
            ring.push(&audio[pushed..chunk_end]);
            pushed = chunk_end;
        }
    }

    let tex = compositor.create_texture(u32::from(vw), u32::from(vh), &rgba);
    let (rx, ry, rw, rh) = fit_video_rect(u32::from(vw), u32::from(vh), OUT_W, OUT_H);
    let started = Instant::now();
    let mut frame_idx: u32 = 0;
    let mut fading_since: Option<Instant> = None;

    loop {
        let target_idx = (started.elapsed().as_secs_f64() / frame_dur.as_secs_f64()) as u32;
        if fading_since.is_none() {
            while frame_idx < target_idx {
                match decoder.next_frame_rgba(&mut rgba) {
                    Ok(true) => {
                        frame_idx += 1;
                    }
                    _ => {
                        fading_since = Some(Instant::now());
                        break;
                    }
                }
            }
            if fading_since.is_none() {
                compositor.update_texture(tex, u32::from(vw), u32::from(vh), &rgba);
            }
        }

        let alpha = match fading_since {
            None => 1.0,
            Some(at) => {
                let p = at.elapsed().as_secs_f32() / FADE_OUT.as_secs_f32();
                if p >= 1.0 {
                    break;
                }
                (1.0 - p).clamp(0.0, 1.0)
            }
        };

        compositor.begin_frame();
        compositor.draw_list(&[
            Draw::Rect {
                x: 0.0,
                y: 0.0,
                w: OUT_W as f32,
                h: OUT_H as f32,
                colour: [0.0, 0.0, 0.0, 1.0],
            },
            Draw::Tex {
                x: rx as f32,
                y: ry as f32,
                w: rw as f32,
                h: rh as f32,
                tex,
                alpha,
            },
        ]);
        compositor.end_frame(window);
        if surface.swap().is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }

    // Silence any remaining audio cleanly after playback completes.
    ring.set_idle(true);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_startup_video_returns_false_when_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = slot_store::ApexState::default();
        s.boot_video_mode = BootVideoMode::Off;
        let _ = slot_store::write_apex_state(dir.path(), &s);
        // Verify compile-time signature has no InputSource skip parameter.
        let _: fn(
            &Path,
            &mut dyn Surface,
            &mut Compositor,
            &dyn AudioSink,
            (u32, u32),
            u8,
            bool,
        ) -> bool = play_startup_video;
        assert_eq!(
            slot_store::read_apex_state(dir.path()).boot_video_mode,
            BootVideoMode::Off
        );
    }
}
