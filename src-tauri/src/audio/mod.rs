//! Audio device management and the DuoSound audio engine.
//!
//! Layout:
//! - [`devices`]: typed endpoint model, Bluetooth classification helpers and
//!   output-selection validation.
//! - [`device_manager`]: the COM thread that enumerates MMDevice endpoints and
//!   listens for `IMMNotificationClient` changes.
//! - [`format`]: canonical 48 kHz stereo interleaved f32 format.
//! - [`ring`]: lock-free SPSC frame ring buffer.
//! - [`gain`]: per-output volume/mute/delay controls and click-free gain ramp.
//! - [`delay`]: per-output delay line.
//! - [`tone`]: generated test tone and click-track calibration signal.
//! - [`synchronizer`]: bounded clock-drift correction.
//! - [`mmcss`]: MMCSS "Pro Audio" registration helper for audio threads.
//! - [`process_info`]: ToolHelp process snapshot helpers.
//! - [`output`]: one independent shared-mode event-driven WASAPI render stream.
//! - [`capture`]: documented WASAPI loopback capture (process or system).
//! - [`sources`]: shareable source discovery and the feedback guard.
//! - [`engine`]: session lifecycle, per-output controls and live statistics.

pub mod capture;
pub mod delay;
pub mod device_manager;
pub mod devices;
pub mod engine;
pub mod format;
pub mod gain;
pub mod leak;
pub mod mmcss;
pub mod output;
pub mod process_info;
pub mod ring;
pub mod sources;
pub mod synchronizer;
pub mod tone;
