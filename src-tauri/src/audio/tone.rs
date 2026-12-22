//! Generated test signals: a sine test tone and a click-track calibration aid.

use super::format::SAMPLE_RATE;

/// Default test-tone amplitude (linear). Loud enough to be audible on quiet
/// earbuds, quiet enough to be safe.
pub const DEFAULT_AMPLITUDE: f32 = 0.2;
/// Fade-in length that removes the start-up click.
const FADE_FRAMES: u32 = 960; // 20 ms

/// Sine generator with a short fade-in.
pub struct ToneGen {
    phase: f32,
    phase_increment: f32,
    amplitude: f32,
    fade_total: u32,
    fade_remaining: u32,
}

impl ToneGen {
    pub fn new(hz: f32) -> Self {
        let hz = if hz.is_finite() {
            hz.clamp(20.0, 20_000.0)
        } else {
            440.0
        };
        Self {
            phase: 0.0,
            phase_increment: 2.0 * std::f32::consts::PI * hz / SAMPLE_RATE as f32,
            amplitude: DEFAULT_AMPLITUDE,
            fade_total: FADE_FRAMES,
            fade_remaining: FADE_FRAMES,
        }
    }

    #[cfg(test)]
    pub fn hz(&self) -> f32 {
        self.phase_increment * SAMPLE_RATE as f32 / (2.0 * std::f32::consts::PI)
    }

    /// Fill interleaved stereo frames.
    pub fn fill(&mut self, frames: usize, out: &mut [f32]) {
        for frame in out.chunks_exact_mut(2).take(frames) {
            let envelope = if self.fade_remaining > 0 {
                self.fade_remaining -= 1;
                1.0 - (self.fade_remaining as f32 / self.fade_total as f32)
            } else {
                1.0
            };
            let sample = self.phase.sin() * self.amplitude * envelope;
            frame[0] = sample;
            frame[1] = sample;
            self.phase += self.phase_increment;
            if self.phase > 2.0 * std::f32::consts::PI {
                self.phase -= 2.0 * std::f32::consts::PI;
            }
        }
    }
}

/// Click-track generator: a 1 kHz, 20 ms burst once per second, used to align
/// two listeners by ear.
pub struct ClickTrack {
    phase: f32,
    phase_increment: f32,
    click_frames: u32,
    click_remaining: u32,
    frames_until_click: u32,
    interval_frames: u32,
}

impl ClickTrack {
    pub fn new() -> Self {
        let click_frames = (SAMPLE_RATE as f32 * 0.020) as u32;
        let interval_frames = SAMPLE_RATE;
        Self {
            phase: 0.0,
            phase_increment: 2.0 * std::f32::consts::PI * 1_000.0 / SAMPLE_RATE as f32,
            click_frames,
            click_remaining: 0,
            frames_until_click: 0,
            interval_frames,
        }
    }

    pub fn fill(&mut self, frames: usize, out: &mut [f32]) {
        for frame in out.chunks_exact_mut(2).take(frames) {
            if self.frames_until_click == 0 {
                self.frames_until_click = self.interval_frames;
                self.click_remaining = self.click_frames;
                self.phase = 0.0;
            }
            let sample = if self.click_remaining > 0 {
                self.click_remaining -= 1;
                // Short raised-cosine envelope on the burst edges.
                let progress = 1.0 - self.click_remaining as f32 / self.click_frames as f32;
                let envelope = (progress * std::f32::consts::PI).sin().max(0.0);
                let value = self.phase.sin() * 0.35 * envelope;
                self.phase += self.phase_increment;
                value
            } else {
                0.0
            };
            self.frames_until_click = self.frames_until_click.saturating_sub(1);
            frame[0] = sample;
            frame[1] = sample;
        }
    }
}

impl Default for ClickTrack {
    fn default() -> Self {
        Self::new()
    }
}

/// The generated signal used by an output thread.
pub enum Signal {
    Tone(ToneGen),
    Click(ClickTrack),
}

impl Signal {
    pub fn fill(&mut self, frames: usize, out: &mut [f32]) {
        match self {
            Signal::Tone(tone) => tone.fill(frames, out),
            Signal::Click(click) => click.fill(frames, out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(signal: &mut Signal, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * 2];
        signal.fill(frames, &mut out);
        out
    }

    #[test]
    fn sine_has_the_requested_frequency() {
        let mut signal = Signal::Tone(ToneGen::new(440.0));
        let frames = SAMPLE_RATE as usize; // one second
        let out = render(&mut signal, frames);
        let mut crossings = 0i32;
        for pair in out.chunks_exact(2).collect::<Vec<_>>().windows(2) {
            if (pair[0][0] <= 0.0 && pair[1][0] > 0.0) || (pair[0][0] >= 0.0 && pair[1][0] < 0.0) {
                crossings += 1;
            }
        }
        // Two crossings per cycle, 440 cycles per second.
        assert!((crossings - 880).abs() <= 2, "crossings = {crossings}");
    }

    #[test]
    fn sine_stays_within_the_configured_amplitude() {
        let mut signal = Signal::Tone(ToneGen::new(1_000.0));
        let out = render(&mut signal, 4800);
        let max = out.iter().fold(0.0f32, |acc, value| acc.max(value.abs()));
        assert!(max <= DEFAULT_AMPLITUDE + 1e-6);
        assert!(max > DEFAULT_AMPLITUDE * 0.9);
    }

    #[test]
    fn click_track_emits_one_burst_per_second() {
        let mut signal = Signal::Click(ClickTrack::new());
        let out = render(&mut signal, SAMPLE_RATE as usize * 2);
        let first_second = &out[..SAMPLE_RATE as usize * 2];
        let second_second = &out[SAMPLE_RATE as usize * 2..];
        assert!(first_second.iter().any(|value| value.abs() > 0.05));
        assert!(second_second.iter().any(|value| value.abs() > 0.05));
        // The burst is short: most of the second is silent.
        let loud = first_second
            .iter()
            .filter(|value| value.abs() > 0.05)
            .count();
        assert!(loud < (SAMPLE_RATE as usize * 2) / 10);
    }

    #[test]
    fn invalid_frequency_falls_back_to_440_hz() {
        let tone = ToneGen::new(f32::NAN);
        assert!((tone.hz() - 440.0).abs() < 1e-3);
        let tone = ToneGen::new(0.0);
        assert!((tone.hz() - 20.0).abs() < 1e-3);
    }
}
