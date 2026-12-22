//! MMCSS ("Pro Audio") registration helper for audio threads.
//!
//! A failure is never fatal: the stream keeps running without the priority
//! boost and the status is reported in diagnostics.

use windows::core::w;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority,
    AVRT_PRIORITY_HIGH,
};

/// Registers the current thread with the MMCSS "Pro Audio" task.
/// Returns the handle on success, or a human-readable reason on failure.
pub fn enter_pro_audio() -> (Option<HANDLE>, Option<String>) {
    let mut task_index: u32 = 0;
    // SAFETY: `w!("Pro Audio")` is a static NUL-terminated UTF-16 literal and
    // `task_index` is a valid out pointer as required by the API.
    match unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) } {
        Ok(handle) => {
            // Best effort: raise the priority within the task. Failure is not fatal.
            let _ = unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_HIGH) };
            (Some(handle), None)
        }
        Err(error) => (
            None,
            Some(format!("AvSetMmThreadCharacteristicsW failed: {error}")),
        ),
    }
}

/// Leaves the MMCSS task for a handle returned by [`enter_pro_audio`].
///
/// SAFETY: `handle` must come from `enter_pro_audio` on the current thread.
pub unsafe fn leave_pro_audio(handle: HANDLE) {
    let _ = AvRevertMmThreadCharacteristics(handle);
}
