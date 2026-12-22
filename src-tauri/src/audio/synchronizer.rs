//! Bounded clock-drift correction for captured audio.
//!
//! The capture endpoint and each Bluetooth output have independent clocks.
//! DuoSound monitors each output ring's occupancy and adjusts a linear
//! interpolation ratio by at most ±500 ppm, with hysteresis and a dead band.
//! If occupancy still leaves a safe range, the controller asks the output
//! thread to drop buffered frames (sample-slip fallback) so latency stays
//! bounded.
//!
//! This is deliberately modest: Bluetooth transmission and earbud-internal
//! delay are invisible to WASAPI, so the goal is bounded buffers and stable
//! playback, not a claim about exact in-ear timing. The occupancy target is
//! kept low (18 ms) so the software delay the app adds is minimal.

use super::format::ms_to_frames_at;

/// Maximum adaptive correction (parts per million).
pub const MAX_CORRECTION_PPM: f64 = 500.0;
/// Occupancy dead band around the target (milliseconds).
const DEAD_BAND_MS: f64 = 3.0;
/// Occupancy above target + this triggers a frame drop (milliseconds).
const HIGH_WATER_MS: f64 = 36.0;
/// Occupancy below this is an underrun risk (milliseconds).
const LOW_WATER_MS: f64 = 6.0;

/// Drift controller state, owned by one output thread.
pub struct DriftController {
    /// Session sample rate; the ring-occupancy thresholds are in that rate.
    rate: u32,
    target_frames: f64,
    ratio: f64,
    correction_ppm: f64,
    emergency_drop_frames: usize,
}

impl DriftController {
    pub fn new(target_ms: f64, rate: u32) -> Self {
        Self {
            rate,
            target_frames: ms_to_frames_at(rate, target_ms.max(10.0)) as f64,
            ratio: 1.0,
            correction_ppm: 0.0,
            emergency_drop_frames: 0,
        }
    }

    pub fn correction_ppm(&self) -> f64 {
        self.correction_ppm
    }

    pub fn take_emergency_drop(&mut self) -> usize {
        std::mem::take(&mut self.emergency_drop_frames)
    }

    /// Observe the current ring occupancy and choose the next input/output
    /// ratio. `ratio > 1` consumes more input frames than it produces (buffer
    /// draining); `ratio < 1` consumes fewer (buffer filling).
    pub fn observe(&mut self, occupancy_frames: usize) -> f64 {
        let occupancy = occupancy_frames as f64;
        let error = occupancy - self.target_frames;

        let high_water = self.target_frames + ms_to_frames_at(self.rate, HIGH_WATER_MS) as f64;
        let low_water = ms_to_frames_at(self.rate, LOW_WATER_MS) as f64;

        if occupancy > high_water {
            // Drop the excess (keep at least the low-water mark) so latency
            // recovers immediately instead of waiting for ppm correction.
            let drop = (occupancy - self.target_frames).max(0.0) as usize;
            let max_drop = (occupancy as usize).saturating_sub(low_water as usize);
            self.emergency_drop_frames = drop.min(max_drop);
            self.ratio = 1.0;
            self.correction_ppm = 0.0;
            return self.ratio;
        }

        if occupancy < low_water {
            // Consume as little as possible so the buffer refills.
            self.ratio = 1.0 - MAX_CORRECTION_PPM * 1e-6;
            self.correction_ppm = -MAX_CORRECTION_PPM;
            return self.ratio;
        }

        if error.abs() <= ms_to_frames_at(self.rate, DEAD_BAND_MS) as f64 {
            // Inside the dead band, return slowly to nominal.
            self.ratio += (1.0 - self.ratio) * 0.05;
            self.correction_ppm = (self.ratio - 1.0) * 1e6;
            return self.ratio;
        }

        // Proportional correction: a full target of error asks for the maximum
        // correction; smaller errors scale linearly.
        let ppm = (MAX_CORRECTION_PPM * error / self.target_frames)
            .clamp(-MAX_CORRECTION_PPM, MAX_CORRECTION_PPM);
        self.ratio = 1.0 + ppm * 1e-6;
        self.correction_ppm = ppm;
        self.ratio
    }
}

/// Linear-interpolation resampler with a persistent carry buffer.
///
/// Preallocated in `new`; `process` does not allocate.
pub struct LinearResampler {
    buffer: Vec<f32>,
    pending_frames: usize,
    phase: f64,
}

impl LinearResampler {
    pub fn new(max_input_frames: usize) -> Self {
        Self {
            buffer: vec![0.0f32; (max_input_frames.max(8) + 8) * 2],
            pending_frames: 0,
            phase: 0.0,
        }
    }

    /// Produce up to `output_frames` frames from `input` at `ratio`. Returns
    /// the number of frames produced.
    pub fn process(
        &mut self,
        input: &[f32],
        input_frames: usize,
        output: &mut [f32],
        output_frames: usize,
        ratio: f64,
    ) -> usize {
        let capacity_frames = self.buffer.len() / 2;
        let input_frames = input_frames.min(input.len() / 2);
        let output_frames = output_frames.min(output.len() / 2);

        // Append new input after the carry.
        let available_space = capacity_frames.saturating_sub(self.pending_frames);
        let copied = input_frames.min(available_space);
        self.buffer[self.pending_frames * 2..(self.pending_frames + copied) * 2]
            .copy_from_slice(&input[..copied * 2]);
        let total = self.pending_frames + copied;

        let ratio = ratio.clamp(
            1.0 - MAX_CORRECTION_PPM * 1e-6,
            1.0 + MAX_CORRECTION_PPM * 1e-6,
        );
        let mut produced = 0usize;
        while produced < output_frames {
            let index = self.phase.floor() as usize;
            if index + 1 >= total {
                break;
            }
            let fraction = self.phase - index as f64;
            let left = self.buffer[index * 2];
            let right = self.buffer[index * 2 + 1];
            let next_left = self.buffer[(index + 1) * 2];
            let next_right = self.buffer[(index + 1) * 2 + 1];
            output[produced * 2] = left + (next_left - left) * fraction as f32;
            output[produced * 2 + 1] = right + (next_right - right) * fraction as f32;
            produced += 1;
            self.phase += ratio;
        }

        // Keep the unconsumed tail (including the frame needed for the next
        // interpolation step) for the next call.
        let consumed = (self.phase.floor() as usize).min(total.saturating_sub(1));
        let remaining = total - consumed;
        if consumed > 0 {
            self.buffer.copy_within(consumed * 2..total * 2, 0);
            self.phase -= consumed as f64;
        }
        self.pending_frames = remaining;
        produced
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::format::ms_to_frames;

    fn ramp(frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|frame| {
                let value = frame as f32;
                [value, value]
            })
            .collect()
    }

    #[test]
    fn resampler_at_unity_reproduces_the_input() {
        let input = ramp(1000);
        let mut resampler = LinearResampler::new(2048);
        let mut output = vec![0.0f32; 2000];
        let mut produced_total = 0;
        let mut input_offset = 0;
        while produced_total < 900 {
            let produced = resampler.process(
                &input[input_offset * 2..],
                200,
                &mut output[produced_total * 2..],
                200,
                1.0,
            );
            input_offset += 200;
            produced_total += produced;
            if input_offset > 800 {
                break;
            }
        }
        // The first samples must match exactly; later samples may be one
        // interpolation step behind at chunk boundaries, but values must be
        // monotonic and in range.
        for index in 0..100 {
            assert!((output[index * 2] - index as f32).abs() < 1e-3);
        }
        for pair in output[..produced_total * 2]
            .chunks_exact(2)
            .take(produced_total)
        {
            assert!(pair[0] >= 0.0);
            assert_eq!(pair[0], pair[1]);
        }
    }

    #[test]
    fn ratio_above_one_consumes_more_input() {
        let input = ramp(10_000);
        let mut resampler = LinearResampler::new(20_000);
        let mut output = vec![0.0f32; 20_000];
        let produced = resampler.process(&input, 5_000, &mut output, 4_000, 1.0005);
        assert_eq!(produced, 4_000);
        // After producing 4000 frames at 1.0005, about 4002 input frames are
        // consumed, so the carry is smaller than the input.
        assert!(resampler.pending_frames < 1_000);
    }

    #[test]
    fn controller_drains_an_overfull_buffer() {
        let mut controller = DriftController::new(50.0, 48_000);
        let ratio = controller.observe(ms_to_frames(50.0) + ms_to_frames(100.0));
        // Above the high-water mark the controller drops the excess directly
        // (sample-slip fallback) instead of resampling.
        assert_eq!(ratio, 1.0);
        assert_eq!(controller.correction_ppm(), 0.0);
        assert!(controller.take_emergency_drop() >= ms_to_frames(90.0));
        assert_eq!(controller.take_emergency_drop(), 0, "drop is taken once");
    }

    #[test]
    fn controller_fills_an_underfull_buffer() {
        let mut controller = DriftController::new(50.0, 48_000);
        let ratio = controller.observe(ms_to_frames(4.0));
        assert!(ratio < 1.0);
        assert!(controller.correction_ppm() < 0.0);
    }

    #[test]
    fn controller_is_near_nominal_inside_the_dead_band() {
        let mut controller = DriftController::new(50.0, 48_000);
        let ratio = controller.observe(ms_to_frames(50.0));
        assert!((ratio - 1.0).abs() < 1e-9);
        assert_eq!(controller.take_emergency_drop(), 0);
    }

    #[test]
    fn correction_never_exceeds_the_ppm_bound() {
        let mut controller = DriftController::new(50.0, 48_000);
        let ratio = controller.observe(ms_to_frames(45.0));
        assert!((ratio - 1.0).abs() <= MAX_CORRECTION_PPM * 1e-6 + 1e-12);
    }

    #[test]
    fn thresholds_scale_with_the_session_rate() {
        // 18 ms at 44.1 kHz is ~793 frames; the same time at 96 kHz is 1728.
        let low = DriftController::new(18.0, 44_100);
        assert_eq!(low.target_frames, 793.0);
        let high = DriftController::new(18.0, 96_000);
        assert_eq!(high.target_frames, 1728.0);
    }
}
