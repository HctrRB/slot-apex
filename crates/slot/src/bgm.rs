//! Zero-bloat ambient shelf background music player (`Music/BGM/*.wav`).
//!
//! Plays 16-bit PCM WAV tracks natively with zero extra dependencies, looping cleanly, supporting
//! shuffle, volume scaling, and smooth fade-out/in around game launches.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const BGM_DIR: &str = "Music/BGM";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WavTrack {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples_stereo_48k: Vec<i16>,
}

/// Lists supported `.wav` BGM files in `Music/BGM/`.
pub fn list_tracks(root: &Path) -> Vec<PathBuf> {
    let mut tracks: Vec<PathBuf> = fs::read_dir(root.join(BGM_DIR))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && !slot_store::is_hidden(p)
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        })
        .collect();
    tracks.sort();
    tracks
}

/// Parses a standard uncompressed 16-bit PCM RIFF/WAVE file and converts it to 48 kHz stereo.
pub fn load_wav(path: &Path, volume_percent: u8) -> Result<WavTrack, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    // Safety cap: 32 MB per ambient loop track.
    file.take(32 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("wav read: {e}"))?;
    parse_wav_bytes(&bytes, volume_percent)
}

pub fn parse_wav_bytes(bytes: &[u8], volume_percent: u8) -> Result<WavTrack, String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid WAV header".into());
    }
    let mut pos = 12usize;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut audio_format = 0u16;
    let mut data: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        if pos + size > bytes.len() {
            break;
        }
        let chunk = &bytes[pos..pos + size];
        if id == b"fmt " && chunk.len() >= 16 {
            audio_format = u16::from_le_bytes([chunk[0], chunk[1]]);
            channels = u16::from_le_bytes([chunk[2], chunk[3]]);
            sample_rate = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            bits_per_sample = u16::from_le_bytes([chunk[14], chunk[15]]);
        } else if id == b"data" {
            data = Some(chunk);
        }
        pos += size + (size & 1);
    }

    if audio_format != 1 || bits_per_sample != 16 || (channels != 1 && channels != 2) {
        return Err("only 16-bit mono/stereo PCM WAV is supported".into());
    }
    let pcm = data.ok_or_else(|| "WAV missing data chunk".to_string())?;
    let samples = crate::boot_video::resample_audio_to_48k_stereo(
        pcm,
        sample_rate,
        channels as u8,
        crate::audio::OUTPUT_HZ,
        volume_percent,
    );
    Ok(WavTrack {
        sample_rate,
        channels,
        samples_stereo_48k: samples,
    })
}

/// Applies a smooth linear fade multiplier (`0.0..=1.0`) to interleaved stereo samples.
pub fn apply_fade(samples: &mut [i16], gain: f32) {
    let g = gain.clamp(0.0, 1.0);
    if (g - 1.0).abs() < 0.001 {
        return;
    }
    for s in samples.iter_mut() {
        *s = (*s as f32 * g) as i16;
    }
}

/// Streaming ambient BGM controller for `Session` — zero CPU/allocations when disabled or playing a game.
pub struct BgmPlayer {
    enabled: bool,
    volume: u8,
    shuffle: bool,
    tracks: Vec<PathBuf>,
    track_idx: usize,
    samples: Vec<i16>,
    cursor: usize,
    buf: Vec<i16>,
}

impl Default for BgmPlayer {
    fn default() -> Self {
        Self {
            enabled: false,
            volume: 45,
            shuffle: true,
            tracks: Vec::new(),
            track_idx: 0,
            samples: Vec::new(),
            cursor: 0,
            buf: Vec::new(),
        }
    }
}

impl BgmPlayer {
    pub fn configure(&mut self, root: &Path, enabled: bool, volume: u8, shuffle: bool, seed: u64) {
        let vol_changed = self.volume != volume;
        let newly_enabled = enabled && !self.enabled;
        self.enabled = enabled;
        self.volume = volume;
        self.shuffle = shuffle;
        if !enabled {
            self.samples.clear();
            self.tracks.clear();
            self.cursor = 0;
            return;
        }
        if newly_enabled || self.tracks.is_empty() || vol_changed {
            self.tracks = list_tracks(root);
            if self.tracks.is_empty() {
                self.samples.clear();
                return;
            }
            if newly_enabled && shuffle && self.tracks.len() > 1 {
                self.track_idx = (seed as usize) % self.tracks.len();
            } else if self.track_idx >= self.tracks.len() {
                self.track_idx = 0;
            }
            self.load_current();
        }
    }

    pub fn reload_tracks(&mut self, root: &Path) {
        if !self.enabled {
            return;
        }
        let fresh = list_tracks(root);
        if fresh != self.tracks {
            self.tracks = fresh;
            self.track_idx = 0;
            self.load_current();
        }
    }

    fn load_current(&mut self) {
        self.samples.clear();
        self.cursor = 0;
        let n = self.tracks.len();
        for _ in 0..n {
            let path = &self.tracks[self.track_idx % n];
            if let Ok(wav) = load_wav(path, self.volume) {
                if !wav.samples_stereo_48k.is_empty() {
                    self.samples = wav.samples_stereo_48k;
                    return;
                }
            }
            self.track_idx = (self.track_idx + 1) % n;
        }
    }

    fn advance_track(&mut self, seed: u64) {
        let n = self.tracks.len();
        if n <= 1 {
            self.cursor = 0;
            return;
        }
        if self.shuffle {
            let step = 1 + ((seed as usize) % (n - 1));
            self.track_idx = (self.track_idx + step) % n;
        } else {
            self.track_idx = (self.track_idx + 1) % n;
        }
        self.load_current();
    }

    /// Streams at most ~60 ms ahead into `ring` while active on the Shelf.
    pub fn pump(&mut self, ring: &crate::audio::Ring, active: bool, sys_vol: u8, seed: u64) {
        if !self.enabled || !active || self.samples.is_empty() {
            return;
        }
        let rate = ring.sample_rate();
        if rate == 0 || ring.muted() || sys_vol == 0 {
            return;
        }
        // Keep ~40-60 ms buffered (never overfill so game launch cuts cleanly).
        let low_water_frames = (rate as usize) / 16; // ~62.5 ms (3000 frames @ 48 kHz)
        let queued = ring.queued_frames();
        if queued >= low_water_frames {
            return;
        }
        let need_samples = (low_water_frames - queued) * 2;
        self.buf.clear();
        let mut rem = need_samples;
        while rem > 0 && !self.samples.is_empty() {
            let avail = self.samples.len().saturating_sub(self.cursor);
            if avail == 0 {
                self.advance_track(seed);
                if self.samples.is_empty() {
                    break;
                }
                continue;
            }
            let take = rem.min(avail);
            self.buf
                .extend_from_slice(&self.samples[self.cursor..self.cursor + take]);
            self.cursor += take;
            rem -= take;
        }
        if !self.buf.is_empty() {
            crate::audio::volume::apply(&mut self.buf, sys_vol);
            ring.push(&self.buf);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_wav(sample_rate: u32, channels: u16, pcm: &[i16]) -> Vec<u8> {
        let data_len = (pcm.len() * 2) as u32;
        let byte_rate = sample_rate * channels as u32 * 2;
        let block_align = channels * 2;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in pcm {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn parses_valid_wav_and_rejects_corrupt_header() {
        let pcm = [1000i16, -1000, 2000, -2000];
        let wav = make_wav(48_000, 2, &pcm);
        let track = parse_wav_bytes(&wav, 100).unwrap();
        assert_eq!(track.samples_stereo_48k.len(), 4);
        assert_eq!(track.samples_stereo_48k[0], 1000);
        assert!(parse_wav_bytes(b"NOPE", 100).is_err());
    }
}
