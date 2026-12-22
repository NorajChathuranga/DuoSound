//! Per-output gain, mute and delay controls.
//!
//! The UI writes atomics; the real-time output thread reads them and ramps the
//! gain per frame so volume changes do not click.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::format::{clamp_volume, SAMPLE_RATE};

/// Maximum per-output delay accepted from the UI.
pub const MAX_DELAY_MS: u32 = 500;

/// Lock-free controls shared between the engine/UI and one output thread.
pub struct OutputControl {
    volume_bits: AtomicU32,
    master_bits: AtomicU32,
    mute: AtomicBool,
    delay_frames: AtomicU32,
}

impl OutputControl {
    pub fn new(volume: f32, delay_ms: u32) -> Self {
        Self {
            volume_bits: AtomicU32::new(clamp_volume(volume).to_bits()),
            master_bits: AtomicU32::new(1.0f32.to_bits()),
            mute: AtomicBool::new(false),
            delay_frames: AtomicU32::new(ms_to_delay_frames(delay_ms)),
        }
    }

    /// Master volume shared by both outputs; multiplies each listener volume.
    pub fn set_master_volume(&self, volume: f32) {
        self.master_bits
            .store(clamp_volume(volume).to_bits(), Ordering::Relaxed);
    }

    pub fn master_volume(&self) -> f32 {
        f32::from_bits(self.master_bits.load(Ordering::Relaxed))
    }

    pub fn set_volume(&self, volume: f32) {
        self.volume_bits
            .store(clamp_volume(volume).to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_mute(&self, mute: bool) {
        self.mute.store(mute, Ordering::Relaxed);
    }

    pub fn muted(&self) -> bool {
        self.mute.load(Ordering::Relaxed)
    }

    pub fn set_delay_ms(&self, delay_ms: u32) {
        self.delay_frames
            .store(ms_to_delay_frames(delay_ms), Ordering::Relaxed);
    }

    pub fn delay_ms(&self) -> u32 {
        let frames = self.delay_frames.load(Ordering::Relaxed);
        (frames as f64 * 1000.0 / SAMPLE_RATE as f64).round() as u32
    }

    pub fn delay_frames(&self) -> usize {
        self.delay_frames.load(Ordering::Relaxed) as usize
    }

    /// Effective linear gain after mute and master volume.
    pub fn effective_gain(&self) -> f32 {
        if self.muted() {
            0.0
        } else {
            self.volume() * self.master_volume()
        }
    }
}

/// Convert a requested delay to frames, clamped to the supported range.
pub fn ms_to_delay_frames(delay_ms: u32) -> u32 {
    let ms = delay_ms.min(MAX_DELAY_MS);
    ((ms as u64 * SAMPLE_RATE as u64) / 1000) as u32
}

/// One-pole gain ramp applied per frame in the output thread.
pub struct GainRamp {
    current: f32,
    coefficient: f32,
}

impl GainRamp {
    pub fn new(initial: f32) -> Self {
        // 5 ms time constant: fast enough to feel immediate, slow enough to
        // suppress zipper noise.
        let coefficient = 1.0 - (-1.0f32 / (0.005 * SAMPLE_RATE as f32)).exp();
        Self {
            current: clamp_volume(initial),
            coefficient,
        }
    }

    #[cfg(test)]
    pub fn current(&self) -> f32 {
        self.current
    }

    /// Apply a per-frame ramp towards `target` to interleaved stereo samples.
    pub fn process(&mut self, samples: &mut [f32], target: f32) {
        let target = clamp_volume(target);
        for frame in samples.chunks_exact_mut(2) {
            self.current += (target - self.current) * self.coefficient;
            frame[0] *= self.current;
            frame[1] *= self.current;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_volume_is_bounded_and_mute_wins() {
        let control = OutputControl::new(0.5, 0);
        assert_eq!(control.volume(), 0.5);
        assert_eq!(control.effective_gain(), 0.5);
        control.set_master_volume(0.5);
        assert_eq!(control.effective_gain(), 0.25);
        control.set_volume(4.0);
        assert_eq!(control.volume(), 1.0);
        assert_eq!(control.effective_gain(), 0.5);
        control.set_mute(true);
        assert_eq!(control.effective_gain(), 0.0);
        control.set_mute(false);
        control.set_master_volume(1.0);
        assert_eq!(control.effective_gain(), 1.0);
    }

    #[test]
    fn delay_is_clamped_to_the_supported_maximum() {
        assert_eq!(ms_to_delay_frames(0), 0);
        assert_eq!(ms_to_delay_frames(10), 480);
        assert_eq!(ms_to_delay_frames(500), 24_000);
        assert_eq!(ms_to_delay_frames(9_999), 24_000);
        let control = OutputControl::new(1.0, 25);
        assert_eq!(control.delay_ms(), 25);
        assert_eq!(control.delay_frames(), 1200);
    }

    #[test]
    fn gain_ramp_approaches_the_target_without_overshoot() {
        let mut ramp = GainRamp::new(0.0);
        let mut samples = vec![1.0f32; 2 * 4800];
        ramp.process(&mut samples, 1.0);
        assert!(ramp.current() > 0.9);
        assert!(ramp.current() <= 1.0);
        assert!(samples.iter().all(|sample| (0.0..=1.0).contains(sample)));
        assert!(samples[0] < samples[samples.len() - 1]);
    }

    #[test]
    fn mute_ramps_to_silence() {
        let mut ramp = GainRamp::new(1.0);
        let mut samples = vec![1.0f32; 2 * 9600];
        ramp.process(&mut samples, 0.0);
        assert!(ramp.current() < 0.01);
        assert!(samples[samples.len() - 1] < 0.01);
    }
}
