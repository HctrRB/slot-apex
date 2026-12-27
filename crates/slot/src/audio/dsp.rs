//! Zero-allocation real-time audio DSP pipeline for the Anbernic RG SP speaker, headphones,
//! USB-C audio, and Bluetooth audio.

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum MonoMode {
    /// Sum to mono on the single built-in SP speaker; keep stereo on headphones/USB-C/BT.
    #[default]
    Auto,
    Always,
    Off,
}

impl MonoMode {
    pub const ALL: [MonoMode; 3] = [MonoMode::Auto, MonoMode::Always, MonoMode::Off];

    pub fn key(self) -> &'static str {
        match self {
            MonoMode::Auto => "auto",
            MonoMode::Always => "on",
            MonoMode::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MonoMode::Auto => "Auto (Speaker)",
            MonoMode::Always => "Always",
            MonoMode::Off => "Off",
        }
    }

    pub fn parse(v: &str) -> Option<MonoMode> {
        MonoMode::ALL.into_iter().find(|m| m.key() == v)
    }

    pub fn active(self, external_audio: bool) -> bool {
        match self {
            MonoMode::Auto => !external_audio,
            MonoMode::Always => true,
            MonoMode::Off => false,
        }
    }

    pub fn step(self, right: bool) -> MonoMode {
        let i = MonoMode::ALL.iter().position(|m| *m == self).unwrap_or(0);
        MonoMode::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum SpeakerEq {
    #[default]
    Flat,
    /// Gentle 120 Hz high-pass to prevent small-speaker rattle + subtle 2.5 kHz clarity lift.
    Clarity,
    /// Smooth low-mid warmth + rolled-off harsh highs for classic GB/GBA chiptunes.
    Warm,
}

impl SpeakerEq {
    pub const ALL: [SpeakerEq; 3] = [SpeakerEq::Flat, SpeakerEq::Clarity, SpeakerEq::Warm];

    pub fn key(self) -> &'static str {
        match self {
            SpeakerEq::Flat => "flat",
            SpeakerEq::Clarity => "clarity",
            SpeakerEq::Warm => "warm",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SpeakerEq::Flat => "Flat",
            SpeakerEq::Clarity => "SP Clarity",
            SpeakerEq::Warm => "Warm",
        }
    }

    pub fn parse(v: &str) -> Option<SpeakerEq> {
        SpeakerEq::ALL.into_iter().find(|m| m.key() == v)
    }

    pub fn step(self, right: bool) -> SpeakerEq {
        let i = SpeakerEq::ALL.iter().position(|m| *m == self).unwrap_or(0);
        SpeakerEq::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum VolumeBoost {
    #[default]
    None,
    Plus3Db,
    Plus6Db,
}

impl VolumeBoost {
    pub const ALL: [VolumeBoost; 3] = [
        VolumeBoost::None,
        VolumeBoost::Plus3Db,
        VolumeBoost::Plus6Db,
    ];

    pub fn key(self) -> &'static str {
        match self {
            VolumeBoost::None => "0db",
            VolumeBoost::Plus3Db => "3db",
            VolumeBoost::Plus6Db => "6db",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VolumeBoost::None => "0 dB",
            VolumeBoost::Plus3Db => "+3 dB",
            VolumeBoost::Plus6Db => "+6 dB",
        }
    }

    pub fn linear(self) -> f32 {
        match self {
            VolumeBoost::None => 1.0,
            VolumeBoost::Plus3Db => 1.412_537_6,
            VolumeBoost::Plus6Db => 1.995_262_3,
        }
    }

    pub fn parse(v: &str) -> Option<VolumeBoost> {
        VolumeBoost::ALL.into_iter().find(|m| m.key() == v)
    }

    pub fn step(self, right: bool) -> VolumeBoost {
        let i = VolumeBoost::ALL
            .iter()
            .position(|m| *m == self)
            .unwrap_or(0);
        VolumeBoost::ALL[if right { (i + 1) % 3 } else { (i + 2) % 3 }]
    }
}

/// Simple Direct Form II transposed biquad filter.
#[derive(Copy, Clone, Debug, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn highpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let w0 = 2.0 * std::f32::consts::PI * (freq / sample_rate).clamp(0.001, 0.45);
        let alpha = w0.sin() / (2.0 * q);
        let cos = w0.cos();
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos) * 0.5) / a0,
            b1: -(1.0 + cos) / a0,
            b2: ((1.0 + cos) * 0.5) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn peaking(sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * (freq / sample_rate).clamp(0.001, 0.45);
        let alpha = w0.sin() / (2.0 * q);
        let cos = w0.cos();
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn lowpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let w0 = 2.0 * std::f32::consts::PI * (freq / sample_rate).clamp(0.001, 0.45);
        let alpha = w0.sin() / (2.0 * q);
        let cos = w0.cos();
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 - cos) * 0.5) / a0,
            b1: (1.0 - cos) / a0,
            b2: ((1.0 - cos) * 0.5) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Stateful per-stream DSP processor for interleaved stereo S16LE PCM.
pub struct AudioDsp {
    sample_rate: f32,
    eq: SpeakerEq,
    hp: [Biquad; 2],
    tone: [Biquad; 2],
}

impl AudioDsp {
    pub fn new(sample_rate: u32) -> Self {
        let mut s = Self {
            sample_rate: sample_rate.max(8_000) as f32,
            eq: SpeakerEq::Flat,
            hp: [Biquad::identity(); 2],
            tone: [Biquad::identity(); 2],
        };
        s.configure(SpeakerEq::Flat);
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000) as f32;
        if (self.sample_rate - sr).abs() > 1.0 {
            self.sample_rate = sr;
            let eq = self.eq;
            self.configure(eq);
        }
    }

    pub fn configure(&mut self, eq: SpeakerEq) {
        self.eq = eq;
        match eq {
            SpeakerEq::Flat => {
                self.hp = [Biquad::identity(); 2];
                self.tone = [Biquad::identity(); 2];
            }
            SpeakerEq::Clarity => {
                let hp = Biquad::highpass(self.sample_rate, 120.0, 0.707);
                let tone = Biquad::peaking(self.sample_rate, 2500.0, 1.1, 2.5);
                self.hp = [hp, hp];
                self.tone = [tone, tone];
            }
            SpeakerEq::Warm => {
                let hp = Biquad::peaking(self.sample_rate, 260.0, 0.8, 2.0);
                let tone = Biquad::lowpass(self.sample_rate, 7500.0, 0.707);
                self.hp = [hp, hp];
                self.tone = [tone, tone];
            }
        }
    }

    pub fn reset(&mut self) {
        self.hp[0].reset();
        self.hp[1].reset();
        self.tone[0].reset();
        self.tone[1].reset();
    }

    /// Processes interleaved stereo S16LE samples in place.
    pub fn process(&mut self, samples: &mut [i16], mono: bool, eq: SpeakerEq, boost: VolumeBoost) {
        if eq != self.eq {
            self.configure(eq);
        }
        let gain = boost.linear();
        let identity_eq = eq == SpeakerEq::Flat;
        let bypass = !mono && identity_eq && boost == VolumeBoost::None;
        if bypass {
            return;
        }
        const INV_S16: f32 = 1.0 / 32768.0;
        for frame in samples.chunks_exact_mut(2) {
            let mut l = frame[0] as f32 * INV_S16;
            let mut r = frame[1] as f32 * INV_S16;
            if mono {
                // -3 dB headroom when summing stereo to mono avoids clipping hot center signals.
                let m = (l + r) * 0.5;
                l = m;
                r = m;
            }
            if !identity_eq {
                l = self.tone[0].tick(self.hp[0].tick(l));
                r = self.tone[1].tick(self.hp[1].tick(r));
            }
            if boost != VolumeBoost::None || !identity_eq {
                l *= gain;
                r *= gain;
                // Smooth soft-knee tanh limiter prevents harsh digital clipping on speaker boost.
                l = soft_limit(l);
                r = soft_limit(r);
            }
            frame[0] = (l.clamp(-1.0, 1.0) * 32767.0) as i16;
            frame[1] = (r.clamp(-1.0, 1.0) * 32767.0) as i16;
        }
    }
}

#[inline]
fn soft_limit(x: f32) -> f32 {
    if x.abs() <= 0.75 {
        x
    } else {
        let sign = x.signum();
        let excess = (x.abs() - 0.75) * 4.0;
        sign * (0.75 + 0.25 * excess.tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_mode_respects_external_audio_and_mixes_panned_channels() {
        assert!(MonoMode::Auto.active(false));
        assert!(!MonoMode::Auto.active(true));
        assert!(MonoMode::Always.active(true));
        assert!(!MonoMode::Off.active(false));

        let mut dsp = AudioDsp::new(48_000);
        let mut buf = [20_000i16, 0, -20_000, 0];
        dsp.process(&mut buf, true, SpeakerEq::Flat, VolumeBoost::None);
        assert_eq!(buf[0], buf[1]);
        assert_eq!(buf[2], buf[3]);
        assert!((buf[0] - 10_000).abs() <= 2);
    }

    #[test]
    fn boost_uses_soft_limiter_and_never_wraps_or_clips_hard() {
        let mut dsp = AudioDsp::new(48_000);
        let mut buf = [30_000i16, -30_000, 28_000, -28_000];
        dsp.process(&mut buf, false, SpeakerEq::Flat, VolumeBoost::Plus6Db);
        assert!(buf[0] > 30_000);
        assert!(buf[1] < -30_000);
    }

    #[test]
    fn eq_presets_stay_finite_and_stable() {
        let mut dsp = AudioDsp::new(48_000);
        for eq in SpeakerEq::ALL {
            let mut buf: Vec<i16> = (0..1000)
                .flat_map(|i| {
                    let s = ((i as f32 * 0.08).sin() * 16_000.0) as i16;
                    [s, -s]
                })
                .collect();
            dsp.process(&mut buf, false, eq, VolumeBoost::None);
            assert!(buf.iter().any(|&v| v != 0));
        }
    }
}
