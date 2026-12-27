//! Boot video playback (`.slotvid` native LZ4+RGB565+PCM container, plus optional `ffmpeg` pipe).
//!
//! Container format (`SLVD` v1, little-endian):
//! - Header (32 bytes):
//!   - `magic`: `[u8; 4]` = `b"SLVD"`
//!   - `version`: `u8` = `1`
//!   - `pixel_format`: `u8` = `1` (RGB565 LE)
//!   - `channels`: `u8` = `1` or `2` (S16LE PCM)
//!   - `flags`: `u8` = `0`
//!   - `width`: `u16`
//!   - `height`: `u16`
//!   - `fps_num`: `u16`
//!   - `fps_den`: `u16`
//!   - `frame_count`: `u32`
//!   - `sample_rate`: `u32`
//!   - `audio_raw_len`: `u32`
//!   - `audio_comp_len`: `u32`
//! - Frame table: `frame_count * u32` (compressed byte lengths)
//! - Frame payloads: raw LZ4 blocks (no size prefix; uncompressed length is `width * height * 2`)
//! - Audio payload: raw LZ4 block (uncompressed length is `audio_raw_len`)

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

pub const MAGIC: &[u8; 4] = b"SLVD";
pub const VERSION: u8 = 1;
pub const PIXEL_RGB565: u8 = 1;
pub const HEADER_LEN: usize = 32;
pub const BOOT_DIR: &str = "Boot";
pub const DEFAULT_VIDEO: &str = "System/boot/default.slotvid";
pub const LAST_VIDEO_FILE: &str = "Config/boot_video.last";
pub const MAX_DIMENSION: u32 = 1280;
pub const MAX_FRAMES: u32 = 1800; // 30s @ 60fps safety cap
pub const MAX_AUDIO_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_FRAME_COMP_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: u8,
    pub pixel_format: u8,
    pub channels: u8,
    pub flags: u8,
    pub width: u16,
    pub height: u16,
    pub fps_num: u16,
    pub fps_den: u16,
    pub frame_count: u32,
    pub sample_rate: u32,
    pub audio_raw_len: u32,
    pub audio_comp_len: u32,
}

impl Header {
    pub fn parse(buf: &[u8]) -> Result<Self, String> {
        if buf.len() < HEADER_LEN {
            return Err("boot video header too short".into());
        }
        if &buf[0..4] != MAGIC {
            return Err("invalid boot video magic (expected SLVD)".into());
        }
        let version = buf[4];
        if version != VERSION {
            return Err(format!("unsupported boot video version {version}"));
        }
        let pixel_format = buf[5];
        if pixel_format != PIXEL_RGB565 {
            return Err(format!("unsupported pixel format {pixel_format}"));
        }
        let channels = buf[6];
        if channels != 1 && channels != 2 {
            return Err(format!("unsupported audio channels {channels}"));
        }
        let flags = buf[7];
        let width = u16::from_le_bytes([buf[8], buf[9]]);
        let height = u16::from_le_bytes([buf[10], buf[11]]);
        let fps_num = u16::from_le_bytes([buf[12], buf[13]]);
        let fps_den = u16::from_le_bytes([buf[14], buf[15]]);
        let frame_count = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]);
        let sample_rate = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
        let audio_raw_len = u32::from_le_bytes([buf[24], buf[25], buf[26], buf[27]]);
        let audio_comp_len = u32::from_le_bytes([buf[28], buf[29], buf[30], buf[31]]);

        if width == 0
            || height == 0
            || width as u32 > MAX_DIMENSION
            || height as u32 > MAX_DIMENSION
        {
            return Err(format!("invalid boot video dimensions {width}x{height}"));
        }
        if fps_num == 0 || fps_den == 0 {
            return Err("invalid boot video frame rate".into());
        }
        if frame_count == 0 || frame_count > MAX_FRAMES {
            return Err(format!("invalid boot video frame count {frame_count}"));
        }
        if audio_raw_len as usize > MAX_AUDIO_BYTES || audio_comp_len as usize > MAX_AUDIO_BYTES {
            return Err("boot video audio exceeds limit".into());
        }
        Ok(Self {
            version,
            pixel_format,
            channels,
            flags,
            width,
            height,
            fps_num,
            fps_den,
            frame_count,
            sample_rate,
            audio_raw_len,
            audio_comp_len,
        })
    }

    pub fn to_bytes(&self) -> [u8; HEADER_LEN] {
        let mut out = [0u8; HEADER_LEN];
        out[0..4].copy_from_slice(MAGIC);
        out[4] = self.version;
        out[5] = self.pixel_format;
        out[6] = self.channels;
        out[7] = self.flags;
        out[8..10].copy_from_slice(&self.width.to_le_bytes());
        out[10..12].copy_from_slice(&self.height.to_le_bytes());
        out[12..14].copy_from_slice(&self.fps_num.to_le_bytes());
        out[14..16].copy_from_slice(&self.fps_den.to_le_bytes());
        out[16..20].copy_from_slice(&self.frame_count.to_le_bytes());
        out[20..24].copy_from_slice(&self.sample_rate.to_le_bytes());
        out[24..28].copy_from_slice(&self.audio_raw_len.to_le_bytes());
        out[28..32].copy_from_slice(&self.audio_comp_len.to_le_bytes());
        out
    }

    pub fn frame_bytes_rgb565(&self) -> usize {
        self.width as usize * self.height as usize * 2
    }

    pub fn frame_duration_secs(&self) -> f64 {
        self.fps_den as f64 / self.fps_num as f64
    }
}

/// Converts packed little-endian RGB565 pixels into RGBA8888 (opaque alpha = 255).
pub fn rgb565_to_rgba(src: &[u8], dst: &mut [u8]) {
    let pixels = (src.len() / 2).min(dst.len() / 4);
    for i in 0..pixels {
        let lo = src[i * 2];
        let hi = src[i * 2 + 1];
        let val = u16::from_le_bytes([lo, hi]);
        let r5 = ((val >> 11) & 0x1F) as u8;
        let g6 = ((val >> 5) & 0x3F) as u8;
        let b5 = (val & 0x1F) as u8;
        dst[i * 4] = (r5 << 3) | (r5 >> 2);
        dst[i * 4 + 1] = (g6 << 2) | (g6 >> 4);
        dst[i * 4 + 2] = (b5 << 3) | (b5 >> 2);
        dst[i * 4 + 3] = 255;
    }
}

/// Scales/converts mono or stereo S16LE PCM to stereo 48 kHz S16LE for slot's audio sink.
pub fn resample_audio_to_48k_stereo(
    src_pcm: &[u8],
    src_rate: u32,
    channels: u8,
    target_rate: u32,
    volume_percent: u8,
) -> Vec<i16> {
    if src_pcm.is_empty() || src_rate == 0 || target_rate == 0 {
        return Vec::new();
    }
    let ch = channels.max(1) as usize;
    let bytes_per_frame = ch * 2;
    let src_frames = src_pcm.len() / bytes_per_frame;
    if src_frames == 0 {
        return Vec::new();
    }
    let dst_frames = ((src_frames as u64) * (target_rate as u64) / (src_rate as u64)) as usize;
    let mut out = Vec::with_capacity(dst_frames * 2);
    let gain = crate::audio::volume::gain(volume_percent);
    let ratio = src_rate as f64 / target_rate as f64;
    for i in 0..dst_frames {
        let pos = i as f64 * ratio;
        let idx = (pos as usize).min(src_frames - 1);
        let base = idx * bytes_per_frame;
        let l = i16::from_le_bytes([src_pcm[base], src_pcm[base + 1]]) as f32;
        let r = if ch >= 2 {
            i16::from_le_bytes([src_pcm[base + 2], src_pcm[base + 3]]) as f32
        } else {
            l
        };
        out.push((l * gain).clamp(-32768.0, 32767.0) as i16);
        out.push((r * gain).clamp(-32768.0, 32767.0) as i16);
    }
    out
}

/// Encodes RGB565 frames and optional S16LE PCM into a `.slotvid` byte buffer (used by tests & tools).
#[allow(clippy::too_many_arguments)]
pub fn encode_slotvid(
    width: u16,
    height: u16,
    fps_num: u16,
    fps_den: u16,
    frames_rgb565: &[Vec<u8>],
    sample_rate: u32,
    channels: u8,
    pcm_s16le: &[u8],
) -> Vec<u8> {
    let comp_frames: Vec<Vec<u8>> = frames_rgb565
        .iter()
        .map(|f| lz4_flex::block::compress(f))
        .collect();
    let comp_audio = if pcm_s16le.is_empty() {
        Vec::new()
    } else {
        lz4_flex::block::compress(pcm_s16le)
    };
    let header = Header {
        version: VERSION,
        pixel_format: PIXEL_RGB565,
        channels: channels.clamp(1, 2),
        flags: 0,
        width,
        height,
        fps_num,
        fps_den,
        frame_count: frames_rgb565.len() as u32,
        sample_rate,
        audio_raw_len: pcm_s16le.len() as u32,
        audio_comp_len: comp_audio.len() as u32,
    };
    let mut out = Vec::new();
    out.extend_from_slice(&header.to_bytes());
    for cf in &comp_frames {
        out.extend_from_slice(&(cf.len() as u32).to_le_bytes());
    }
    for cf in &comp_frames {
        out.extend_from_slice(cf);
    }
    out.extend_from_slice(&comp_audio);
    out
}

/// Streaming decoder for a `.slotvid` file.
pub struct SlotVid {
    pub header: Header,
    file: File,
    frame_sizes: Vec<u32>,
    next_frame: usize,
    raw_rgb565: Vec<u8>,
    comp_buf: Vec<u8>,
    audio_offset: u64,
}

impl SlotVid {
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut hbuf = [0u8; HEADER_LEN];
        file.read_exact(&mut hbuf)
            .map_err(|e| format!("boot video header: {e}"))?;
        let header = Header::parse(&hbuf)?;

        let mut frame_sizes = Vec::with_capacity(header.frame_count as usize);
        let mut payload_bytes: u64 = 0;
        let mut sz_buf = [0u8; 4];
        for _ in 0..header.frame_count {
            file.read_exact(&mut sz_buf)
                .map_err(|e| format!("boot video frame table: {e}"))?;
            let sz = u32::from_le_bytes(sz_buf);
            if sz == 0 || sz as usize > MAX_FRAME_COMP_BYTES {
                return Err(format!("invalid compressed frame size {sz}"));
            }
            payload_bytes += sz as u64;
            frame_sizes.push(sz);
        }

        let audio_offset = HEADER_LEN as u64 + header.frame_count as u64 * 4 + payload_bytes;
        let meta_len = file
            .metadata()
            .map_err(|e| format!("boot video stat: {e}"))?
            .len();
        let expected_min = audio_offset + header.audio_comp_len as u64;
        if meta_len < expected_min {
            return Err("truncated boot video file".into());
        }

        let raw_len = header.frame_bytes_rgb565();
        Ok(Self {
            header,
            file,
            frame_sizes,
            next_frame: 0,
            raw_rgb565: vec![0u8; raw_len],
            comp_buf: Vec::new(),
            audio_offset,
        })
    }

    /// Reads and decompresses the entire audio track into `48 kHz` stereo S16LE samples.
    pub fn read_audio_48k_stereo(&mut self, volume_percent: u8) -> Result<Vec<i16>, String> {
        use std::io::{Seek, SeekFrom};
        if self.header.audio_raw_len == 0 || self.header.audio_comp_len == 0 || volume_percent == 0
        {
            return Ok(Vec::new());
        }
        let saved_pos = self
            .file
            .stream_position()
            .map_err(|e| format!("boot video seek: {e}"))?;
        self.file
            .seek(SeekFrom::Start(self.audio_offset))
            .map_err(|e| format!("boot video seek audio: {e}"))?;
        let mut comp = vec![0u8; self.header.audio_comp_len as usize];
        self.file
            .read_exact(&mut comp)
            .map_err(|e| format!("boot video read audio: {e}"))?;
        self.file
            .seek(SeekFrom::Start(saved_pos))
            .map_err(|e| format!("boot video restore seek: {e}"))?;

        let mut raw = vec![0u8; self.header.audio_raw_len as usize];
        lz4_flex::block::decompress_into(&comp, &mut raw)
            .map_err(|e| format!("boot video audio lz4: {e}"))?;
        Ok(resample_audio_to_48k_stereo(
            &raw,
            self.header.sample_rate,
            self.header.channels,
            crate::audio::OUTPUT_HZ,
            volume_percent,
        ))
    }

    /// Decodes the next video frame as RGBA8888 into `rgba_out`. Returns `false` at EOF.
    pub fn next_frame_rgba(&mut self, rgba_out: &mut Vec<u8>) -> Result<bool, String> {
        if self.next_frame >= self.frame_sizes.len() {
            return Ok(false);
        }
        let sz = self.frame_sizes[self.next_frame] as usize;
        self.next_frame += 1;
        self.comp_buf.resize(sz, 0);
        self.file
            .read_exact(&mut self.comp_buf)
            .map_err(|e| format!("boot video frame read: {e}"))?;
        lz4_flex::block::decompress_into(&self.comp_buf, &mut self.raw_rgb565)
            .map_err(|e| format!("boot video frame lz4: {e}"))?;
        let need = self.header.width as usize * self.header.height as usize * 4;
        rgba_out.resize(need, 255);
        rgb565_to_rgba(&self.raw_rgb565, rgba_out);
        Ok(true)
    }
}

/// Optional `ffmpeg` subprocess pipe decoder for user `.mp4`/`.webm`/`.mkv`/`.mov`/`.gif` files.
pub struct FfmpegPipe {
    pub width: u16,
    pub height: u16,
    pub fps: f64,
    child: Child,
    stdout: ChildStdout,
    rgb565: Vec<u8>,
}

impl FfmpegPipe {
    pub fn find_ffmpeg(root: &Path) -> Option<PathBuf> {
        let local = root.join("System/bin/ffmpeg");
        if local.is_file() {
            return Some(local);
        }
        let paths = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join("ffmpeg");
            if cand.is_file() {
                return Some(cand);
            }
        }
        None
    }

    pub fn spawn(
        root: &Path,
        path: &Path,
        width: u16,
        height: u16,
        fps: u16,
    ) -> Result<Self, String> {
        let bin = Self::find_ffmpeg(root).ok_or_else(|| {
            "ffmpeg not installed; convert video in Gamebit Boot Video Studio".to_string()
        })?;
        let scale = format!(
            "scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,fps={fps}"
        );
        let mut child = Command::new(bin)
            .args(["-v", "error", "-i"])
            .arg(path)
            .args([
                "-vf", &scale, "-t", "15", "-f", "rawvideo", "-pix_fmt", "rgb565le", "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("ffmpeg spawn: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ffmpeg stdout unavailable".to_string())?;
        Ok(Self {
            width,
            height,
            fps: fps as f64,
            child,
            stdout,
            rgb565: vec![0u8; width as usize * height as usize * 2],
        })
    }

    pub fn next_frame_rgba(&mut self, rgba_out: &mut Vec<u8>) -> Result<bool, String> {
        match self.stdout.read_exact(&mut self.rgb565) {
            Ok(()) => {
                let need = self.width as usize * self.height as usize * 4;
                rgba_out.resize(need, 255);
                rgb565_to_rgba(&self.rgb565, rgba_out);
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
            Err(e) => Err(format!("ffmpeg read: {e}")),
        }
    }
}

impl Drop for FfmpegPipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub enum BootDecoder {
    SlotVid(SlotVid),
    Ffmpeg(FfmpegPipe),
}

impl BootDecoder {
    pub fn dimensions(&self) -> (u16, u16) {
        match self {
            BootDecoder::SlotVid(v) => (v.header.width, v.header.height),
            BootDecoder::Ffmpeg(f) => (f.width, f.height),
        }
    }

    pub fn frame_duration_secs(&self) -> f64 {
        match self {
            BootDecoder::SlotVid(v) => v.header.frame_duration_secs(),
            BootDecoder::Ffmpeg(f) => 1.0 / f.fps.max(1.0),
        }
    }

    pub fn next_frame_rgba(&mut self, rgba_out: &mut Vec<u8>) -> Result<bool, String> {
        match self {
            BootDecoder::SlotVid(v) => v.next_frame_rgba(rgba_out),
            BootDecoder::Ffmpeg(f) => f.next_frame_rgba(rgba_out),
        }
    }

    pub fn take_audio_48k_stereo(&mut self, volume_percent: u8) -> Vec<i16> {
        match self {
            BootDecoder::SlotVid(v) => v.read_audio_48k_stereo(volume_percent).unwrap_or_default(),
            BootDecoder::Ffmpeg(_) => Vec::new(),
        }
    }
}

pub fn is_supported_ext(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "slotvid" | "mp4" | "webm" | "mkv" | "mov" | "gif"
        )
    })
}

pub fn is_slotvid(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("slotvid"))
}

/// Lists user boot videos inside `Boot/` (sorted case-insensitively).
pub fn list_videos(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root.join(BOOT_DIR))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && !slot_store::is_hidden(p) && is_supported_ext(p))
        .filter_map(|p| p.file_name()?.to_str().map(str::to_owned))
        .collect();
    names.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    names
}

/// Picks the boot video file path based on user setting (`"default"`, `"random"`, or filename).
pub fn pick_video(root: &Path, selection: &str, seed: u64) -> Option<PathBuf> {
    let sel = selection.trim();
    if sel.eq_ignore_ascii_case("random") {
        let mut videos = list_videos(root);
        let default_path = root.join(DEFAULT_VIDEO);
        if videos.is_empty() {
            return default_path.is_file().then_some(default_path);
        }
        let last = fs::read_to_string(root.join(LAST_VIDEO_FILE))
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if videos.len() > 1 {
            videos.retain(|n| n != &last);
        }
        let idx = (seed as usize) % videos.len();
        let chosen = &videos[idx];
        let last_path = root.join(LAST_VIDEO_FILE);
        let _ = last_path.parent().map(fs::create_dir_all);
        let _ = fs::write(&last_path, chosen);
        return Some(root.join(BOOT_DIR).join(chosen));
    }
    if !sel.is_empty() && !sel.eq_ignore_ascii_case("default") {
        let candidate = root.join(BOOT_DIR).join(sel);
        if candidate.is_file() && !sel.contains(['/', '\\']) && is_supported_ext(&candidate) {
            return Some(candidate);
        }
    }
    let default_path = root.join(DEFAULT_VIDEO);
    default_path.is_file().then_some(default_path)
}

/// Opens the selected boot video (using native `.slotvid` decoder or `ffmpeg` fallback).
pub fn open_boot_video(root: &Path, selection: &str, seed: u64) -> Option<(PathBuf, BootDecoder)> {
    let path = pick_video(root, selection, seed)?;
    if is_slotvid(&path) {
        match SlotVid::open(&path) {
            Ok(v) => Some((path, BootDecoder::SlotVid(v))),
            Err(e) => {
                eprintln!("slot: boot video: {e}");
                None
            }
        }
    } else {
        match FfmpegPipe::spawn(root, &path, 720, 480, 60) {
            Ok(f) => Some((path, BootDecoder::Ffmpeg(f))),
            Err(e) => {
                eprintln!("slot: boot video: {}: {e}", path.display());
                None
            }
        }
    }
}

/// Computes the aspect-preserving destination rectangle inside a `(win_w, win_h)` screen.
pub fn fit_video_rect(vid_w: u32, vid_h: u32, win_w: u32, win_h: u32) -> (i32, i32, i32, i32) {
    if vid_w == 0 || vid_h == 0 || win_w == 0 || win_h == 0 {
        return (0, 0, win_w as i32, win_h as i32);
    }
    let scale = (win_w as f32 / vid_w as f32).min(win_h as f32 / vid_h as f32);
    let w = (vid_w as f32 * scale).round() as i32;
    let h = (vid_h as f32 * scale).round() as i32;
    let x = (win_w as i32 - w) / 2;
    let y = (win_h as i32 - h) / 2;
    (x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slotvid_roundtrip_decodes_frames_and_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.slotvid");
        let w = 4u16;
        let h = 2u16;
        // Pure red in RGB565 (0xF800) and pure blue (0x001F).
        let mut f0 = Vec::with_capacity(16);
        let mut f1 = Vec::with_capacity(16);
        for _ in 0..8 {
            f0.extend_from_slice(&0xF800u16.to_le_bytes());
            f1.extend_from_slice(&0x001Fu16.to_le_bytes());
        }
        let mut pcm = Vec::new();
        for _ in 0..48 {
            pcm.extend_from_slice(&1000i16.to_le_bytes());
            pcm.extend_from_slice(&(-1000i16).to_le_bytes());
        }
        let bytes = encode_slotvid(w, h, 60, 1, &[f0, f1], 48_000, 2, &pcm);
        fs::write(&path, bytes).unwrap();

        let mut vid = SlotVid::open(&path).unwrap();
        assert_eq!(vid.header.width, 4);
        assert_eq!(vid.header.height, 2);
        assert_eq!(vid.header.frame_count, 2);
        let audio = vid.read_audio_48k_stereo(100).unwrap();
        assert_eq!(audio.len(), 96);
        assert_eq!(audio[0], 1000);
        assert_eq!(audio[1], -1000);

        let mut rgba = Vec::new();
        assert!(vid.next_frame_rgba(&mut rgba).unwrap());
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        assert!(vid.next_frame_rgba(&mut rgba).unwrap());
        assert_eq!(&rgba[0..4], &[0, 0, 255, 255]);
        assert!(!vid.next_frame_rgba(&mut rgba).unwrap());
    }

    #[test]
    fn corrupt_and_truncated_headers_fail_safely() {
        assert!(Header::parse(b"NOPE").is_err());
        assert!(Header::parse(&[0u8; 32]).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.slotvid");
        fs::write(&path, b"SLVD\x01\x01\x02\x00").unwrap();
        assert!(SlotVid::open(&path).is_err());
    }

    #[test]
    fn random_selection_avoids_repeating_previous_video() {
        let dir = tempfile::tempdir().unwrap();
        let boot = dir.path().join("Boot");
        fs::create_dir_all(&boot).unwrap();
        fs::write(boot.join("alpha.slotvid"), b"a").unwrap();
        fs::write(boot.join("beta.slotvid"), b"b").unwrap();

        let first = pick_video(dir.path(), "random", 0).unwrap();
        let first_name = first.file_name().unwrap().to_str().unwrap().to_string();
        let second = pick_video(dir.path(), "random", 0).unwrap();
        let second_name = second.file_name().unwrap().to_str().unwrap().to_string();
        assert_ne!(first_name, second_name);
    }

    #[test]
    fn fit_rect_preserves_aspect_ratio() {
        assert_eq!(fit_video_rect(720, 480, 720, 480), (0, 0, 720, 480));
        assert_eq!(fit_video_rect(640, 480, 720, 480), (40, 0, 640, 480));
        assert_eq!(fit_video_rect(1280, 720, 720, 480), (0, 37, 720, 405));
    }

    #[test]
    fn bundled_default_slotvid_decodes_cleanly_with_audio() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../card/System/boot/default.slotvid");
        assert!(
            path.is_file(),
            "missing bundled default.slotvid at {}",
            path.display()
        );
        let mut vid = SlotVid::open(&path).expect("open default.slotvid");
        assert_eq!(vid.header.width, 720);
        assert_eq!(vid.header.height, 480);
        assert_eq!(vid.header.fps_num, 60);
        assert!(vid.header.frame_count >= 120);
        let audio = vid.read_audio_48k_stereo(100).expect("decode audio");
        assert!(!audio.is_empty());
        assert!(audio.iter().any(|&s| s.abs() > 100));
        let mut rgba = Vec::new();
        assert!(vid.next_frame_rgba(&mut rgba).expect("frame 0"));
        assert_eq!(rgba.len(), 720 * 480 * 4);
    }
}
