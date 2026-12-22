//! Canonical internal audio format and small conversion helpers.
//!
//! DuoSound processes audio as **48 kHz, stereo, interleaved `f32`**. Every
//! WASAPI stream is opened in shared mode with `AUTOCONVERTPCM |
//! SRC_DEFAULT_QUALITY`, so Windows converts between this canonical format and
//! the endpoint mix format. No custom rate conversion is done for the output
//! path; only the bounded drift resampler (see `synchronizer`) adjusts by a few
//! hundred ppm.

/// Canonical sample rate.
pub const SAMPLE_RATE: u32 = 48_000;
/// Canonical channel count (stereo).
pub const CHANNELS: usize = 2;
/// `f32` samples per frame.
pub const SAMPLES_PER_FRAME: usize = CHANNELS;
/// Bytes per canonical frame.
pub const FRAME_BYTES: usize = SAMPLES_PER_FRAME * std::mem::size_of::<f32>();

/// Human-readable canonical format, shown in diagnostics and docs.
pub const CANONICAL_FORMAT_DESC: &str = "48000 Hz, 2 ch, 32-bit float, interleaved";

/// Convert a frame count to bytes.
pub const fn frames_to_bytes(frames: usize) -> usize {
    frames * FRAME_BYTES
}

/// Convert a frame count to milliseconds.
pub fn frames_to_ms(frames: usize) -> f64 {
    frames as f64 * 1000.0 / SAMPLE_RATE as f64
}

/// Convert milliseconds to a frame count (rounded down).
pub fn ms_to_frames(ms: f64) -> usize {
    (ms.max(0.0) * SAMPLE_RATE as f64 / 1000.0) as usize
}

/// Clamp a requested linear volume to the supported range.
pub fn clamp_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Peak absolute sample value.
pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |max, sample| {
        let value = sample.abs();
        if value.is_finite() && value > max {
            value
        } else {
            max
        }
    })
}

/// Upper bound for requested shared-mode buffer duration (milliseconds).
pub const MAX_SHARED_BUFFER_MS: f64 = 50.0;
/// Fallback shared-mode buffer duration when the device period is unknown
/// (milliseconds). This matches Windows' typical 10 ms engine period.
pub const FALLBACK_SHARED_BUFFER_MS: f64 = 10.0;

/// Convert a duration in milliseconds to WASAPI `hns` units (100 ns).
pub fn ms_to_hns(ms: f64) -> i64 {
    (ms * 10_000.0).round() as i64
}

/// Choose the shared-mode WASAPI buffer duration (`hns`) from the
/// `get_device_period()` pair `(default_period, min_period)`.
///
/// Windows runs shared-mode streams on its own engine period; requesting the
/// device default period (typically 10 ms) instead of a large fixed buffer
/// keeps software latency low. The result is never below the reported minimum
/// period, capped at [`MAX_SHARED_BUFFER_MS`], and falls back to
/// [`FALLBACK_SHARED_BUFFER_MS`] when the period is unavailable (for example
/// on a process-loopback client, where `get_device_period` is documented not
/// to work and the period is ignored).
pub fn shared_buffer_hns(period_hns: Option<(i64, i64)>) -> i64 {
    let fallback = ms_to_hns(FALLBACK_SHARED_BUFFER_MS);
    let max = ms_to_hns(MAX_SHARED_BUFFER_MS);
    let Some((default_period, min_period)) = period_hns else {
        return fallback;
    };
    let mut chosen = if default_period > 0 {
        default_period
    } else {
        fallback
    };
    if min_period > 0 && chosen < min_period {
        chosen = min_period;
    }
    chosen.min(max).max(ms_to_hns(1.0))
}

/// Convert a linear peak to dBFS, with a floor for digital silence.
pub fn db_fs(peak: f32) -> f32 {
    if peak <= 0.0 {
        -120.0
    } else {
        (20.0 * peak.log10()).max(-120.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_and_byte_math_matches_canonical_format() {
        assert_eq!(FRAME_BYTES, 8);
        assert_eq!(frames_to_bytes(480), 3840);
        assert_eq!(ms_to_frames(1000.0), 48_000);
        assert_eq!(ms_to_frames(10.0), 480);
        assert!((frames_to_ms(480) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn volume_clamping_rejects_nan_and_out_of_range() {
        assert_eq!(clamp_volume(0.5), 0.5);
        assert_eq!(clamp_volume(-1.0), 0.0);
        assert_eq!(clamp_volume(2.0), 1.0);
        assert_eq!(clamp_volume(f32::NAN), 0.0);
        assert_eq!(clamp_volume(f32::INFINITY), 0.0);
    }

    #[test]
    fn shared_buffer_uses_device_period_and_stays_bounded() {
        // Typical 10 ms default / 3 ms minimum period → 10 ms.
        assert_eq!(shared_buffer_hns(Some((100_000, 30_000))), 100_000);
        // 20 ms default period is respected.
        assert_eq!(shared_buffer_hns(Some((200_000, 100_000))), 200_000);
        // Never below the minimum period.
        assert_eq!(shared_buffer_hns(Some((50_000, 100_000))), 100_000);
        // Large defaults are capped at 50 ms to keep latency bounded.
        assert_eq!(shared_buffer_hns(Some((10_000_000, 100_000))), 500_000);
        // Unavailable / nonsensical periods fall back to 10 ms.
        assert_eq!(shared_buffer_hns(None), 100_000);
        assert_eq!(shared_buffer_hns(Some((0, 0))), 100_000);
        assert_eq!(shared_buffer_hns(Some((-1, -1))), 100_000);
        assert_eq!(shared_buffer_hns(Some((0, 200_000))), 200_000);
    }

    #[test]
    fn peak_and_db_are_sane() {
        assert_eq!(peak(&[0.0, -0.5, 0.25]), 0.5);
        assert_eq!(peak(&[]), 0.0);
        assert!((db_fs(1.0) - 0.0).abs() < 1e-6);
        assert!((db_fs(0.5) + 6.0206).abs() < 1e-3);
        assert_eq!(db_fs(0.0), -120.0);
    }
}
