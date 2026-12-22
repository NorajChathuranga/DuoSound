//! Per-output delay line with a preallocated circular buffer.

use super::format::{ms_to_frames, CHANNELS};
use super::gain::MAX_DELAY_MS;

/// Stereo delay line. `process` is allocation-free and lock-free.
pub struct DelayLine {
    buffer: Vec<f32>,
    capacity_frames: usize,
    write_frame: usize,
    delay_frames: usize,
}

impl DelayLine {
    pub fn new(max_delay_ms: u32) -> Self {
        // +1 so a delay equal to the maximum still has a distinct read slot.
        let capacity_frames = ms_to_frames(max_delay_ms.min(MAX_DELAY_MS) as f64) + 1;
        Self {
            buffer: vec![0.0f32; capacity_frames * CHANNELS],
            capacity_frames,
            write_frame: 0,
            delay_frames: 0,
        }
    }

    #[cfg(test)]
    pub fn capacity_frames(&self) -> usize {
        self.capacity_frames
    }

    #[cfg(test)]
    pub fn delay_frames(&self) -> usize {
        self.delay_frames
    }

    /// Set the delay. Values above the buffer capacity are clamped.
    pub fn set_delay_frames(&mut self, frames: usize) {
        self.delay_frames = frames.min(self.capacity_frames - 1);
    }

    #[cfg(test)]
    pub fn set_delay_ms(&mut self, delay_ms: u32) {
        self.set_delay_frames(ms_to_frames(delay_ms.min(MAX_DELAY_MS) as f64));
    }

    /// Delay interleaved stereo samples in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        if self.delay_frames == 0 {
            // Keep the history up to date even while the delay is zero.
            for frame in samples.chunks_exact_mut(CHANNELS) {
                let write = self.write_frame;
                self.buffer[write * CHANNELS] = frame[0];
                self.buffer[write * CHANNELS + 1] = frame[1];
                self.write_frame = (write + 1) % self.capacity_frames;
            }
            return;
        }

        for frame in samples.chunks_exact_mut(CHANNELS) {
            let read = (self.write_frame + self.capacity_frames - self.delay_frames)
                % self.capacity_frames;
            let left = self.buffer[read * CHANNELS];
            let right = self.buffer[read * CHANNELS + 1];

            let write = self.write_frame;
            self.buffer[write * CHANNELS] = frame[0];
            self.buffer[write * CHANNELS + 1] = frame[1];
            self.write_frame = (write + 1) % self.capacity_frames;

            frame[0] = left;
            frame[1] = right;
        }
    }

    /// Clear the history (used by tests).
    #[cfg(test)]
    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_frame = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse(index: usize, len: usize) -> Vec<f32> {
        let mut data = vec![0.0f32; len * 2];
        data[index * 2] = 1.0;
        data[index * 2 + 1] = 1.0;
        data
    }

    #[test]
    fn zero_delay_is_passthrough() {
        let mut delay = DelayLine::new(100);
        let mut data = vec![0.5f32, -0.5, 0.25, -0.25];
        delay.process(&mut data);
        assert_eq!(data, vec![0.5f32, -0.5, 0.25, -0.25]);
    }

    #[test]
    fn impulse_is_delayed_by_the_configured_number_of_frames() {
        let mut delay = DelayLine::new(100);
        delay.set_delay_frames(2);
        let mut data = impulse(0, 8);
        delay.process(&mut data);
        assert_eq!(data[0], 0.0);
        assert_eq!(data[2 * 2], 1.0);
        assert_eq!(data[2 * 2 + 1], 1.0);
        assert_eq!(data.iter().sum::<f32>(), 2.0);
    }

    #[test]
    fn delay_is_clamped_to_the_buffer() {
        let mut delay = DelayLine::new(1);
        delay.set_delay_frames(usize::MAX);
        assert_eq!(delay.delay_frames(), delay.capacity_frames() - 1);
        delay.set_delay_ms(9_999);
        assert!(delay.delay_frames() < delay.capacity_frames());
    }

    #[test]
    fn reset_clears_history() {
        let mut delay = DelayLine::new(100);
        delay.set_delay_frames(4);
        let mut first = impulse(0, 8);
        delay.process(&mut first);
        delay.reset();
        let mut second = vec![0.0f32; 16];
        delay.process(&mut second);
        assert!(second.iter().all(|sample| *sample == 0.0));
    }
}
