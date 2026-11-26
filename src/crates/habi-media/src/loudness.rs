// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! Loudness as the platforms measure it: integrated loudness after
//! ITU-R BS.1770 (K-weighting, 400 ms blocks overlapping by three
//! quarters, the absolute gate at -70 LUFS and the relative one 10 LU
//! under the mean), and the bus that brings a mix to a target.
//!
//! The export mixes once to measure and once to write. The second pass
//! carries one gain for the whole mix, so the dynamics the edit was given
//! stay as they were, and a limiter under the ceiling for the peaks the
//! gain pushes over. That is what `loudnorm`'s linear mode does with two
//! passes; done here it needs no second parse of `loudnorm`'s report.

use crate::audio::{AudioBus, MIX_RATE};

/// The loudness the platforms play at, in LUFS: YouTube, Instagram,
/// TikTok and Spotify all normalise near it.
pub const PLATFORM_TARGET: f64 = -14.0;

/// The ceiling the limiter holds the peaks under, in dBFS. A sample peak,
/// not a true peak; a dB and a half leaves room for the encoder's overs.
pub const CEILING_DB: f64 = -1.5;

/// The furthest the bus turns a mix up or down, in dB. A mix further off
/// than this is a mistake the user should hear rather than one hidden.
pub const MAX_GAIN_DB: f64 = 20.0;

/// One second-order section, in the direct form the filter runs in.
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The K-weighting at [`MIX_RATE`]: the head's high shelf, then the
/// low cut, with BS.1770's own coefficients for 48 kHz.
fn k_weighting() -> [Biquad; 2] {
    [
        Biquad {
            b: [
                1.535_124_859_586_97,
                -2.691_696_189_406_38,
                1.198_392_810_852_85,
            ],
            a: [-1.690_659_293_182_41, 0.732_480_774_215_85],
            z: [0.0; 2],
        },
        Biquad {
            b: [1.0, -2.0, 1.0],
            a: [-1.990_047_454_833_98, 0.990_072_250_366_21],
            z: [0.0; 2],
        },
    ]
}

/// Integrated loudness of a stereo mix, fed a run of samples at a time.
pub struct Meter {
    filters: [[Biquad; 2]; 2],
    /// Squared, weighted samples summed over each 100 ms step so far.
    steps: Vec<f64>,
    /// The step being summed, and how many frames are in it.
    current: f64,
    filled: usize,
}

/// Frames in one 100 ms step: a block is four of them.
const STEP: usize = (MIX_RATE / 10) as usize;

impl Default for Meter {
    fn default() -> Self {
        Meter {
            filters: [k_weighting(), k_weighting()],
            steps: Vec::new(),
            current: 0.0,
            filled: 0,
        }
    }
}

impl Meter {
    /// Takes interleaved stereo frames at [`MIX_RATE`], full scale at one.
    pub fn push(&mut self, left: f64, right: f64) {
        let mut energy = 0.0;
        for (channel, sample) in [left, right].into_iter().enumerate() {
            let [shelf, cut] = &mut self.filters[channel];
            let weighted = cut.run(shelf.run(sample));
            energy += weighted * weighted;
        }
        self.current += energy;
        self.filled += 1;
        if self.filled == STEP {
            self.steps.push(self.current);
            self.current = 0.0;
            self.filled = 0;
        }
    }

    /// Takes interleaved 16-bit little-endian stereo bytes, as
    /// [`crate::audio::mix_pcm`] writes them.
    pub fn push_pcm(&mut self, bytes: &[u8]) {
        for frame in bytes.chunks_exact(4) {
            let left = f64::from(i16::from_le_bytes([frame[0], frame[1]])) / 32768.0;
            let right = f64::from(i16::from_le_bytes([frame[2], frame[3]])) / 32768.0;
            self.push(left, right);
        }
    }

    /// The integrated loudness in LUFS, or None when nothing passed the
    /// gates: silence, or under 400 ms of sound.
    pub fn integrated(&self) -> Option<f64> {
        let blocks: Vec<f64> = self
            .steps
            .windows(4)
            .map(|window| window.iter().sum::<f64>() / (4 * STEP) as f64)
            .collect();
        let loudness = |power: f64| -0.691 + 10.0 * power.log10();
        let mean = |powers: &[f64]| powers.iter().sum::<f64>() / powers.len() as f64;
        let absolute: Vec<f64> = blocks
            .into_iter()
            .filter(|&power| power > 0.0 && loudness(power) > -70.0)
            .collect();
        if absolute.is_empty() {
            return None;
        }
        let gate = loudness(mean(&absolute)) - 10.0;
        let relative: Vec<f64> = absolute
            .into_iter()
            .filter(|&power| loudness(power) > gate)
            .collect();
        (!relative.is_empty()).then(|| loudness(mean(&relative)))
    }
}

/// The bus that takes a mix measured at `measured` LUFS to `target`, over
/// the whole of `duration`: one gain, clamped to [`MAX_GAIN_DB`], and a
/// limiter at [`CEILING_DB`].
pub fn target_bus(measured: f64, target: f64, duration: f64) -> AudioBus {
    let gain = (target - measured).clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    let ceiling = 10f64.powf(CEILING_DB / 20.0);
    AudioBus {
        start: 0.0,
        duration,
        filter_chain: format!(
            "volume={gain:.2}dB,alimiter=limit={ceiling:.4}:attack=5:release=50:level=disabled"
        ),
        strength: 1.0,
        fade_in: 0.0,
        fade_out: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amplitude: f64, seconds: f64) -> Meter {
        let mut meter = Meter::default();
        let frames = (seconds * f64::from(MIX_RATE)) as usize;
        for n in 0..frames {
            let t = n as f64 / f64::from(MIX_RATE);
            let sample = amplitude * (2.0 * std::f64::consts::PI * 1000.0 * t).sin();
            meter.push(sample, sample);
        }
        meter
    }

    /// A 1 kHz sine peaking at -20 dBFS is -23 dB RMS on each channel;
    /// the two channels sum to -20 dB, and K-weighting's +0.69 dB at
    /// 1 kHz cancels the formula's -0.691, so it reads -20.0 LUFS.
    #[test]
    fn a_sine_reads_where_the_standard_puts_it() {
        let amplitude = 10f64.powf(-20.0 / 20.0);
        let lufs = tone(amplitude, 5.0)
            .integrated()
            .expect("a tone is loud enough");
        assert!((lufs - -20.0).abs() < 0.1, "read {lufs:.2} LUFS");
    }

    #[test]
    fn six_db_quieter_reads_six_lu_lower() {
        let loud = tone(0.5, 3.0).integrated().unwrap();
        let quiet = tone(0.25, 3.0).integrated().unwrap();
        assert!(
            (loud - quiet - 6.02).abs() < 0.05,
            "{loud:.2} vs {quiet:.2}"
        );
    }

    #[test]
    fn silence_has_no_loudness() {
        assert_eq!(tone(0.0, 3.0).integrated(), None);
        assert_eq!(tone(0.5, 0.3).integrated(), None);
    }

    #[test]
    fn the_bus_turns_a_quiet_mix_up_to_the_target() {
        let bus = target_bus(-18.6, PLATFORM_TARGET, 90.0);
        assert!(
            bus.filter_chain
                .starts_with("volume=4.60dB,alimiter=limit=0.8414")
        );
        assert!(bus.audible());
        crate::audio::validate_chain(&bus.filter_chain).unwrap();
    }

    #[test]
    fn the_gain_is_clamped() {
        assert!(
            target_bus(-60.0, -14.0, 1.0)
                .filter_chain
                .starts_with("volume=20.00dB")
        );
        assert!(
            target_bus(0.0, -30.0, 1.0)
                .filter_chain
                .starts_with("volume=-20.00dB")
        );
    }
}
