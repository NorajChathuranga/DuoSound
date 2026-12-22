//! Canonical audio format and the test-tone generator used by the spike.
//!
//! Canonical internal format for DuoSound (and this spike):
//!   48 000 Hz, 2 channels, interleaved 32-bit float little-endian PCM.
//! Every output stream asks WASAPI shared mode to auto-convert from this format
//! (AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY).

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
pub const BYTES_PER_SAMPLE: usize = 4;
pub const FRAME_BYTES: usize = CHANNELS * BYTES_PER_SAMPLE;
pub const CANONICAL_FORMAT_DESC: &str = "48000 Hz, 2 channels, interleaved f32 (canonical)";

/// Default amplitude (about -14 dBFS) so tones are clearly audible but not harsh.
pub const DEFAULT_AMPLITUDE: f64 = 0.2;
/// Fade-in length in frames (10 ms at 48 kHz) to avoid a start click.
pub const DEFAULT_RAMP_FRAMES: u64 = 480;

/// A phase-continuous sine generator that writes interleaved stereo f32 LE bytes.
#[derive(Debug, Clone)]
pub struct ToneGen {
    phase: f64,
    freq: f64,
    target_amp: f64,
    ramp_frames: u64,
    frames_done: u64,
}

impl ToneGen {
    pub fn new(freq: f64, target_amp: f64, ramp_frames: u64) -> Self {
        Self {
            phase: 0.0,
            freq,
            target_amp,
            ramp_frames,
            frames_done: 0,
        }
    }

    /// Change the tone frequency without resetting phase (avoids a click).
    pub fn set_freq(&mut self, freq: f64) {
        if freq.is_finite() && freq > 0.0 {
            self.freq = freq;
        }
    }

    #[allow(dead_code)]
    pub fn freq(&self) -> f64 {
        self.freq
    }

    /// Fill `out` with `frames` stereo frames. `out` must be at least
    /// `frames * FRAME_BYTES` long; any extra bytes are untouched.
    ///
    /// Real-time safe: no allocation, no locks, no syscalls.
    pub fn fill(&mut self, frames: usize, out: &mut [u8]) {
        debug_assert!(out.len() >= frames * FRAME_BYTES);
        let phase_inc = std::f64::consts::TAU * self.freq / SAMPLE_RATE as f64;
        let ramp = self.ramp_frames.max(1);
        for i in 0..frames {
            // Linear fade-in over the first `ramp` frames.
            let amp = if self.frames_done < ramp {
                self.target_amp * (self.frames_done as f64 / ramp as f64)
            } else {
                self.target_amp
            };
            let sample = (self.phase.sin() * amp) as f32;
            let bytes = sample.to_le_bytes();
            let base = i * FRAME_BYTES;
            out[base..base + 4].copy_from_slice(&bytes);
            out[base + 4..base + 8].copy_from_slice(&bytes);
            self.phase += phase_inc;
            if self.phase >= std::f64::consts::TAU {
                self.phase -= std::f64::consts::TAU;
            }
            self.frames_done += 1;
        }
    }

    #[allow(dead_code)]
    pub fn frames_done(&self) -> u64 {
        self.frames_done
    }
}

/// Parse a frequency from a CLI flag, validating a sane audible range.
pub fn parse_frequency(s: &str) -> Result<f64, String> {
    let v: f64 = s
        .trim()
        .parse()
        .map_err(|_| format!("'{s}' is not a number"))?;
    if !v.is_finite() || !(40.0..=16_000.0).contains(&v) {
        return Err(format!(
            "frequency {v} Hz is outside the supported test range 40..=16000 Hz"
        ));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(buf: &[u8]) -> Vec<f32> {
        buf.chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    #[test]
    fn generates_stereo_interleaved_frames() {
        let mut gen = ToneGen::new(440.0, 0.2, 1);
        let mut buf = vec![0u8; 100 * FRAME_BYTES];
        gen.fill(100, &mut buf);
        let s = samples(&buf);
        assert_eq!(s.len(), 200);
        for pair in s.chunks_exact(2) {
            assert_eq!(pair[0], pair[1], "left and right must be identical");
        }
        assert!(s.iter().any(|v| v.abs() > 0.1));
        assert_eq!(gen.frames_done(), 100);
    }

    #[test]
    fn frequency_is_accurate() {
        let freq = 440.0;
        let mut gen = ToneGen::new(freq, 0.2, 1);
        let frames = SAMPLE_RATE as usize; // one second
        let mut buf = vec![0u8; frames * FRAME_BYTES];
        gen.fill(frames, &mut buf);
        let s: Vec<f32> = samples(&buf).into_iter().step_by(2).collect();
        // Count positive-going zero crossings.
        let mut crossings = 0;
        for w in s.windows(2) {
            if w[0] <= 0.0 && w[1] > 0.0 {
                crossings += 1;
            }
        }
        assert!(
            (crossings as i64 - freq as i64).abs() <= 1,
            "expected ~{freq} crossings, got {crossings}"
        );
    }

    #[test]
    fn ramp_in_avoids_start_click() {
        let mut gen = ToneGen::new(440.0, 0.2, 480);
        let mut buf = vec![0u8; 480 * FRAME_BYTES];
        gen.fill(480, &mut buf);
        let s = samples(&buf);
        assert!(s[0].abs() < 1e-6, "first sample must start at zero");
        assert!(s[1].abs() < 1e-6);
        // Peak near the end of the ramp should approach the target amplitude.
        let peak = s
            .iter()
            .step_by(2)
            .skip(400)
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.15, "ramp should reach near target, got {peak}");
    }

    #[test]
    fn set_freq_keeps_phase_continuous() {
        let mut gen = ToneGen::new(440.0, 0.2, 1);
        let mut buf = vec![0u8; 200 * FRAME_BYTES];
        gen.fill(100, &mut buf);
        let before = samples(&buf[..100 * FRAME_BYTES]).last().copied().unwrap();
        gen.set_freq(660.0);
        gen.fill(1, &mut buf[..FRAME_BYTES]);
        let after = samples(&buf[..FRAME_BYTES])[0];
        // One sample step at 660 Hz can move at most ~0.017 at 0.2 amplitude.
        assert!(
            (after - before).abs() < 0.02,
            "click detected: {before} -> {after}"
        );
    }

    #[test]
    fn rejects_invalid_frequencies() {
        assert!(parse_frequency("440").is_ok());
        assert!(parse_frequency("0").is_err());
        assert!(parse_frequency("abc").is_err());
        assert!(parse_frequency("30000").is_err());
    }
}
