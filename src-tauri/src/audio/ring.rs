//! Single-producer / single-consumer frame ring buffer.
//!
//! One capture thread produces canonical frames, one output thread consumes
//! them. The buffer is preallocated; `push`/`pop` do no allocation, take no
//! locks and do not block. Indices are monotonic frame counters; the storage
//! position is the counter masked by `capacity - 1` (capacity is a power of
//! two).
//!
//! `SpscRing` is `Sync` by construction: only one thread may call
//! `push_frames` and only one other thread may call `pop_frames` /
//! `drop_frames`. Those roles never overlap in DuoSound.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::format::CHANNELS;

pub struct SpscRing {
    data: Box<[UnsafeCell<f32>]>,
    capacity_frames: usize,
    mask: usize,
    /// Monotonic frame counters.
    write_frame: AtomicUsize,
    read_frame: AtomicUsize,
    pushed_frames: AtomicU64,
    popped_frames: AtomicU64,
    overflow_frames: AtomicU64,
    underrun_frames: AtomicU64,
}

// SAFETY: the ring is a strict single-producer/single-consumer queue. The
// producer only writes storage positions between the current write and read
// counters; the consumer only reads positions between the read and write
// counters. Release/Acquire pairs on the counters publish the data.
unsafe impl Send for SpscRing {}
unsafe impl Sync for SpscRing {}

impl SpscRing {
    /// Create a ring holding at least `capacity_frames` frames. The capacity is
    /// rounded up to the next power of two.
    pub fn new(capacity_frames: usize) -> Self {
        let capacity_frames = capacity_frames.max(2).next_power_of_two();
        let data = (0..capacity_frames * CHANNELS)
            .map(|_| UnsafeCell::new(0.0f32))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            data,
            capacity_frames,
            mask: capacity_frames - 1,
            write_frame: AtomicUsize::new(0),
            read_frame: AtomicUsize::new(0),
            pushed_frames: AtomicU64::new(0),
            popped_frames: AtomicU64::new(0),
            overflow_frames: AtomicU64::new(0),
            underrun_frames: AtomicU64::new(0),
        }
    }

    pub fn capacity_frames(&self) -> usize {
        self.capacity_frames
    }

    pub fn available_frames(&self) -> usize {
        let write = self.write_frame.load(Ordering::Acquire);
        let read = self.read_frame.load(Ordering::Acquire);
        write.wrapping_sub(read)
    }

    #[cfg(test)]
    pub fn free_frames(&self) -> usize {
        self.capacity_frames.saturating_sub(self.available_frames())
    }

    pub fn pushed_frames(&self) -> u64 {
        self.pushed_frames.load(Ordering::Relaxed)
    }

    pub fn popped_frames(&self) -> u64 {
        self.popped_frames.load(Ordering::Relaxed)
    }

    pub fn overflow_frames(&self) -> u64 {
        self.overflow_frames.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub fn underrun_frames(&self) -> u64 {
        self.underrun_frames.load(Ordering::Relaxed)
    }

    /// Producer side: append interleaved stereo frames. Returns the number of
    /// frames written; frames that do not fit are dropped and counted.
    pub fn push_frames(&self, samples: &[f32]) -> usize {
        let requested = samples.len() / CHANNELS;
        if requested == 0 {
            return 0;
        }
        let write = self.write_frame.load(Ordering::Relaxed);
        let read = self.read_frame.load(Ordering::Acquire);
        let used = write.wrapping_sub(read);
        let free = self.capacity_frames.saturating_sub(used);
        let frames = requested.min(free);
        for frame in 0..frames {
            let position = (write.wrapping_add(frame)) & self.mask;
            // SAFETY: the producer owns every position in
            // [write, write + free), which cannot be read concurrently.
            unsafe {
                let slot = self.data.as_ptr().add(position * CHANNELS);
                *(*slot).get() = samples[frame * CHANNELS];
                *(*slot.add(1)).get() = samples[frame * CHANNELS + 1];
            }
        }
        self.write_frame
            .store(write.wrapping_add(frames), Ordering::Release);
        self.pushed_frames
            .fetch_add(frames as u64, Ordering::Relaxed);
        if frames < requested {
            self.overflow_frames
                .fetch_add((requested - frames) as u64, Ordering::Relaxed);
        }
        frames
    }

    /// Consumer side: copy up to `out.len() / 2` frames. Returns the number of
    /// frames copied; the rest of `out` is left untouched.
    pub fn pop_frames(&self, out: &mut [f32]) -> usize {
        let requested = out.len() / CHANNELS;
        if requested == 0 {
            return 0;
        }
        let read = self.read_frame.load(Ordering::Relaxed);
        let write = self.write_frame.load(Ordering::Acquire);
        let available = write.wrapping_sub(read);
        let frames = requested.min(available);
        for frame in 0..frames {
            let position = (read.wrapping_add(frame)) & self.mask;
            // SAFETY: the consumer owns every position in [read, read +
            // available), which the producer cannot write concurrently.
            unsafe {
                let slot = self.data.as_ptr().add(position * CHANNELS);
                out[frame * CHANNELS] = *(*slot).get();
                out[frame * CHANNELS + 1] = *(*slot.add(1)).get();
            }
        }
        self.read_frame
            .store(read.wrapping_add(frames), Ordering::Release);
        self.popped_frames
            .fetch_add(frames as u64, Ordering::Relaxed);
        if frames < requested {
            self.underrun_frames
                .fetch_add((requested - frames) as u64, Ordering::Relaxed);
        }
        frames
    }

    /// Consumer side: discard up to `frames` buffered frames (used by the
    /// bounded drift controller to recover from an over-full buffer).
    pub fn drop_frames(&self, frames: usize) -> usize {
        let read = self.read_frame.load(Ordering::Relaxed);
        let write = self.write_frame.load(Ordering::Acquire);
        let available = write.wrapping_sub(read);
        let dropped = frames.min(available);
        self.read_frame
            .store(read.wrapping_add(dropped), Ordering::Release);
        dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    fn frames(values: &[f32]) -> Vec<f32> {
        values.iter().flat_map(|value| [*value, *value]).collect()
    }

    #[test]
    fn push_and_pop_preserve_frame_order() {
        let ring = SpscRing::new(8);
        assert_eq!(ring.push_frames(&frames(&[1.0, 2.0, 3.0])), 3);
        assert_eq!(ring.available_frames(), 3);

        let mut out = vec![0.0f32; 2 * 3];
        assert_eq!(ring.pop_frames(&mut out), 3);
        assert_eq!(out, frames(&[1.0, 2.0, 3.0]));
        assert_eq!(ring.available_frames(), 0);
        assert_eq!(ring.underrun_frames(), 0);
    }

    #[test]
    fn capacity_is_power_of_two_and_overflow_is_counted() {
        let ring = SpscRing::new(5);
        assert_eq!(ring.capacity_frames(), 8);
        let input = frames(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        assert_eq!(ring.push_frames(&input), 8);
        assert_eq!(ring.overflow_frames(), 2);
        assert_eq!(ring.free_frames(), 0);
    }

    #[test]
    fn underrun_is_counted_when_the_consumer_asks_for_more() {
        let ring = SpscRing::new(8);
        ring.push_frames(&frames(&[1.0]));
        let mut out = vec![0.0f32; 2 * 4];
        assert_eq!(ring.pop_frames(&mut out), 1);
        assert_eq!(ring.underrun_frames(), 3);
    }

    #[test]
    fn wraparound_keeps_data_intact() {
        let ring = SpscRing::new(4);
        let mut out = vec![0.0f32; 2 * 4];
        for round in 0..10u32 {
            let input = frames(&[
                round as f32,
                round as f32 + 0.25,
                round as f32 + 0.5,
                round as f32 + 0.75,
            ]);
            assert_eq!(ring.push_frames(&input), 4);
            assert_eq!(ring.pop_frames(&mut out), 4);
            assert_eq!(out, input);
        }
        assert_eq!(ring.underrun_frames(), 0);
        assert_eq!(ring.overflow_frames(), 0);
    }

    #[test]
    fn drop_frames_advances_the_consumer() {
        let ring = SpscRing::new(8);
        ring.push_frames(&frames(&[1.0, 2.0, 3.0, 4.0]));
        assert_eq!(ring.drop_frames(2), 2);
        assert_eq!(ring.available_frames(), 2);
        let mut out = vec![0.0f32; 2 * 2];
        assert_eq!(ring.pop_frames(&mut out), 2);
        assert_eq!(out, frames(&[3.0, 4.0]));
    }

    #[test]
    fn producer_and_consumer_threads_see_a_consistent_stream() {
        let ring = Arc::new(SpscRing::new(1024));
        let producer_ring = Arc::clone(&ring);
        let producer = thread::spawn(move || {
            let mut sent = 0u32;
            while sent < 100_000 {
                let count = (100_000 - sent).min(32) as usize;
                if producer_ring.free_frames() < count {
                    thread::yield_now();
                    continue;
                }
                let chunk: Vec<f32> = (0..count)
                    .flat_map(|i| {
                        let value = (sent as usize + i) as f32;
                        [value, value]
                    })
                    .collect();
                let pushed = producer_ring.push_frames(&chunk);
                assert_eq!(pushed, count, "producer must only push into free frames");
                sent += pushed as u32;
            }
        });

        let mut out = vec![0.0f32; 2 * 128];
        let mut received = 0u32;
        while received < 100_000 {
            let want = ring.available_frames().min(128);
            if want == 0 {
                thread::yield_now();
                continue;
            }
            let popped = ring.pop_frames(&mut out[..want * 2]);
            for frame in 0..popped {
                let value = out[frame * 2];
                assert_eq!(value, received as f32, "frame {received}");
                assert_eq!(out[frame * 2 + 1], value);
                received += 1;
            }
            if popped == 0 {
                thread::yield_now();
            }
        }
        producer.join().expect("producer thread");
        assert_eq!(ring.underrun_frames(), 0);
        assert_eq!(ring.overflow_frames(), 0);
    }
}
