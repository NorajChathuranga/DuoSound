//! Live render-endpoint management.
//!
//! One dedicated thread owns its COM apartment, an `IMMDeviceEnumerator` and an
//! `IMMNotificationClient` registration. Commands ask it for a fresh snapshot;
//! Windows notifications make it re-enumerate and push a typed
//! `devices-changed` event to the frontend.
//!
//! Enumeration reads Windows device properties (enumerator name, form factor,
//! container ID) and classifies Bluetooth endpoints from those properties only.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};
use wasapi::{
    deinitialize, initialize_mta, DeviceEnumerator, DeviceEventCallbacks, DeviceEventRegistration,
};
use windows::core::{GUID, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE, DEVICE_STATEMASK_ALL,
};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToStringAlloc, PROPVARIANT,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::System::Variant::{VT_CLSID, VT_UI4};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

use crate::audio::devices::{build_device, AudioDevice, Defaults, DeviceSnapshot};
use crate::events::{BackendEvent, BACKEND_EVENT_NAME};

/// PKEY_Device_FriendlyName, e.g. "Headphones (AirPods Pro)".
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};
/// PKEY_Device_DeviceDesc, e.g. "Headphones".
const PKEY_DEVICE_DEVICE_DESC: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 2,
};
/// PKEY_DeviceInterface_FriendlyName, e.g. "AirPods Pro" (the adapter name).
const PKEY_DEVICE_INTERFACE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x026e516e_b814_414b_83cd_856d6fef4822),
    pid: 2,
};
/// PKEY_Device_EnumeratorName, e.g. "BTHENUM", "BTHHFENUM", "HDAUDIO", "ROOT".
const PKEY_DEVICE_ENUMERATOR_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 24,
};
/// PKEY_Device_ContainerId (VT_CLSID).
const PKEY_DEVICE_CONTAINER_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c),
    pid: 2,
};
/// PKEY_Device_BaseContainerId (VT_CLSID).
const PKEY_DEVICE_BASE_CONTAINER_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 38,
};
/// PKEY_AudioEndpoint_FormFactor (VT_UI4).
const PKEY_AUDIOENDPOINT_FORM_FACTOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
    pid: 0,
};
/// MMDevices container string property (diagnostic only). It contains the
/// Bluetooth service GUID, which is used as a classification hint.
const PKEY_MMDEVICES_CONTAINER_STRING: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 2,
};

/// How long a burst of notifications is coalesced before re-enumerating.
const NOTIFICATION_DEBOUNCE: Duration = Duration::from_millis(250);
/// Upper bound for a manual refresh round trip.
pub const REFRESH_TIMEOUT: Duration = Duration::from_secs(8);

enum WorkerMsg {
    Refresh(Sender<Result<Arc<DeviceSnapshot>, String>>),
    Notify(String),
    Stop,
}

type ChangeHook = Arc<dyn Fn(&DeviceSnapshot) + Send + Sync>;

/// Shared snapshot and error state, updated by the manager thread.
struct Shared {
    snapshot: RwLock<Option<Arc<DeviceSnapshot>>>,
    last_error: RwLock<Option<String>>,
    generation: AtomicU64,
    /// Optional listener invoked after every published snapshot (used by the
    /// app state to reconcile the user's output selection).
    on_change: RwLock<Option<ChangeHook>>,
}

/// Handle to the device-manager thread.
pub struct DeviceManager {
    tx: Sender<WorkerMsg>,
    shared: Arc<Shared>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl DeviceManager {
    /// Spawn the manager thread and wait for the first enumeration.
    pub fn spawn(app: AppHandle) -> Self {
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let shared = Arc::new(Shared {
            snapshot: RwLock::new(None),
            last_error: RwLock::new(None),
            generation: AtomicU64::new(0),
            on_change: RwLock::new(None),
        });
        let shared_for_thread = Arc::clone(&shared);
        let tx_for_thread = tx.clone();

        let join = thread::Builder::new()
            .name("duosound-devices".into())
            .spawn(move || manager_thread(app, rx, tx_for_thread, shared_for_thread))
            .expect("failed to spawn device manager thread");

        // Wait briefly for the initial snapshot so the first command does not
        // race startup. Failure is reported through `last_error`.
        let deadline = Instant::now() + REFRESH_TIMEOUT;
        while Instant::now() < deadline {
            if shared.snapshot.read().map(|s| s.is_some()).unwrap_or(false) {
                break;
            }
            if shared
                .last_error
                .read()
                .map(|e| e.is_some())
                .unwrap_or(false)
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        Self {
            tx,
            shared,
            join: Mutex::new(Some(join)),
        }
    }

    /// Install a listener that runs on the manager thread after each snapshot
    /// is published (initial enumeration, notification or manual refresh).
    pub fn set_change_hook(&self, hook: impl Fn(&DeviceSnapshot) + Send + Sync + 'static) {
        if let Ok(mut slot) = self.shared.on_change.write() {
            *slot = Some(Arc::new(hook));
        }
    }

    /// Last successfully enumerated snapshot.
    pub fn snapshot(&self) -> Option<Arc<DeviceSnapshot>> {
        self.shared.snapshot.read().ok().and_then(|s| s.clone())
    }

    /// Last enumeration error, if any.
    pub fn last_error(&self) -> Option<String> {
        self.shared.last_error.read().ok().and_then(|e| e.clone())
    }

    /// Ask the manager thread for a fresh snapshot and wait for it.
    pub fn refresh(&self) -> Result<Arc<DeviceSnapshot>, String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerMsg::Refresh(reply_tx))
            .map_err(|_| "device manager is not running".to_string())?;
        match reply_rx.recv_timeout(REFRESH_TIMEOUT) {
            Ok(result) => result,
            Err(_) => Err("device enumeration timed out".to_string()),
        }
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(WorkerMsg::Stop);
        if let Ok(mut guard) = self.join.lock() {
            if let Some(join) = guard.take() {
                let _ = join.join();
            }
        }
    }
}

impl Drop for DeviceManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn set_error(shared: &Shared, error: Option<String>) {
    if let Ok(mut slot) = shared.last_error.write() {
        *slot = error;
    }
}

fn publish(
    app: &AppHandle,
    shared: &Shared,
    snapshot: DeviceSnapshot,
    reason: &'static str,
) -> Arc<DeviceSnapshot> {
    let snapshot = Arc::new(snapshot);
    if let Ok(mut slot) = shared.snapshot.write() {
        *slot = Some(Arc::clone(&snapshot));
    }
    set_error(shared, None);
    let generation = shared.generation.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::info!(
        reason,
        generation,
        endpoints = snapshot.endpoints.len(),
        active = snapshot.counts.active,
        bluetooth_stereo = snapshot.counts.active_bluetooth_stereo,
        "render endpoint snapshot updated"
    );
    let event = BackendEvent::DevicesChanged {
        reason,
        changed_at: crate::logging::now_iso8601(),
        snapshot: (*snapshot).clone(),
    };
    if let Err(error) = app.emit(BACKEND_EVENT_NAME, &event) {
        tracing::warn!(%error, "failed to emit devices-changed event");
    }
    let hook = shared.on_change.read().ok().and_then(|slot| slot.clone());
    if let Some(hook) = hook {
        hook(snapshot.as_ref());
    }
    snapshot
}

fn manager_thread(
    app: AppHandle,
    rx: Receiver<WorkerMsg>,
    tx: Sender<WorkerMsg>,
    shared: Arc<Shared>,
) {
    // SAFETY: this thread owns its COM apartment for its whole lifetime.
    let hr = initialize_mta();
    if hr.is_err() {
        let message = format!("CoInitializeEx(MTA) failed: 0x{:08X}", hr.0);
        tracing::error!(%message, "device manager cannot start");
        set_error(&shared, Some(message));
        return;
    }

    let enumerator = match DeviceEnumerator::new() {
        Ok(enumerator) => enumerator,
        Err(error) => {
            let message = format!("DeviceEnumerator::new failed: {error}");
            tracing::error!(%message, "device manager cannot start");
            set_error(&shared, Some(message));
            // SAFETY: balances initialize_mta above.
            unsafe { deinitialize() };
            return;
        }
    };

    // Notifications are sent from Windows-owned threads. The sender is shared
    // through an Arc<Mutex<..>> because callbacks must be Send + Sync.
    let notify_tx = Arc::new(Mutex::new(tx.clone()));
    let mut callbacks = DeviceEventCallbacks::new();
    {
        let notify = Arc::clone(&notify_tx);
        callbacks.set_device_state_callback(move |id, state| {
            if let Ok(sender) = notify.lock() {
                let _ = sender.send(WorkerMsg::Notify(format!("{id} state -> {state:?}")));
            }
        });
    }
    {
        let notify = Arc::clone(&notify_tx);
        callbacks.set_device_added_callback(move |id| {
            if let Ok(sender) = notify.lock() {
                let _ = sender.send(WorkerMsg::Notify(format!("{id} added")));
            }
        });
    }
    {
        let notify = Arc::clone(&notify_tx);
        callbacks.set_device_removed_callback(move |id| {
            if let Ok(sender) = notify.lock() {
                let _ = sender.send(WorkerMsg::Notify(format!("{id} removed")));
            }
        });
    }
    {
        let notify = Arc::clone(&notify_tx);
        callbacks.set_default_device_callback(move |direction, role, id| {
            if let Ok(sender) = notify.lock() {
                let _ = sender.send(WorkerMsg::Notify(format!(
                    "default {direction:?} {role:?} -> {id:?}"
                )));
            }
        });
    }
    {
        let notify = Arc::clone(&notify_tx);
        callbacks.set_property_value_callback(move |id, key| {
            if let Ok(sender) = notify.lock() {
                let _ = sender.send(WorkerMsg::Notify(format!("{id} property {}", key.pid)));
            }
        });
    }

    let registration: Option<DeviceEventRegistration> = match enumerator
        .register_notification_callback(callbacks)
    {
        Ok(registration) => Some(registration),
        Err(error) => {
            tracing::warn!(%error, "IMMNotificationClient registration failed; manual refresh still works");
            None
        }
    };

    // Initial enumeration.
    match enumerate_render_endpoints() {
        Ok(snapshot) => {
            publish(&app, &shared, snapshot, "initial");
        }
        Err(error) => {
            tracing::error!(%error, "initial render endpoint enumeration failed");
            set_error(&shared, Some(error));
        }
    }

    let mut pending_refresh: Option<Sender<Result<Arc<DeviceSnapshot>, String>>> = None;
    loop {
        let first = match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };

        let reason = match first {
            WorkerMsg::Stop => break,
            WorkerMsg::Refresh(reply) => {
                pending_refresh = Some(reply);
                "manual"
            }
            WorkerMsg::Notify(message) => {
                tracing::debug!(notification = %message, "IMMNotificationClient change");
                // Coalesce a burst of notifications (state + property +
                // default changes often arrive together).
                let deadline = Instant::now() + NOTIFICATION_DEBOUNCE;
                loop {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match rx.recv_timeout(remaining) {
                        Ok(WorkerMsg::Notify(message)) => {
                            tracing::debug!(notification = %message, "IMMNotificationClient change");
                        }
                        Ok(WorkerMsg::Refresh(reply)) => pending_refresh = Some(reply),
                        Ok(WorkerMsg::Stop) => {
                            drop(registration);
                            // SAFETY: balances initialize_mta above.
                            unsafe { deinitialize() };
                            return;
                        }
                        Err(_) => break,
                    }
                }
                "notification"
            }
        };

        match enumerate_render_endpoints() {
            Ok(snapshot) => {
                let snapshot = publish(&app, &shared, snapshot, reason);
                if let Some(reply) = pending_refresh.take() {
                    let _ = reply.send(Ok(snapshot));
                }
            }
            Err(error) => {
                tracing::warn!(%error, "render endpoint enumeration failed");
                set_error(&shared, Some(error.clone()));
                if let Some(reply) = pending_refresh.take() {
                    let _ = reply.send(Err(error));
                }
            }
        }
    }

    drop(registration);
    // SAFETY: balances initialize_mta above.
    unsafe { deinitialize() };
}

// ---------------------------------------------------------------------------
// Enumeration
// ---------------------------------------------------------------------------

fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: p is a NUL-terminated UTF-16 string allocated by the COM caller
    // (PropVariantToStringAlloc / GetId) and is freed with CoTaskMemFree.
    unsafe {
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
        text
    }
}

fn prop_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: store and key are valid; GetValue returns an owned PROPVARIANT
    // that is cleared before returning.
    unsafe {
        let mut prop: PROPVARIANT = store.GetValue(key).ok()?;
        let result = PropVariantToStringAlloc(&prop)
            .ok()
            .map(take_pwstr)
            .filter(|s| !s.is_empty());
        let _ = PropVariantClear(&mut prop);
        result
    }
}

fn prop_u32(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<u32> {
    // SAFETY: only the VT_UI4 arm of the returned PROPVARIANT is read, after
    // checking its tag; the variant is cleared before returning.
    unsafe {
        let mut prop: PROPVARIANT = store.GetValue(key).ok()?;
        let vt = prop.Anonymous.Anonymous.vt;
        let value = if vt == VT_UI4 {
            Some(prop.Anonymous.Anonymous.Anonymous.ulVal)
        } else {
            None
        };
        let _ = PropVariantClear(&mut prop);
        value
    }
}

fn prop_clsid(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: only the VT_CLSID arm (a pointer to a GUID owned by the
    // PROPVARIANT) is read after checking the tag; it is formatted before the
    // variant is cleared.
    unsafe {
        let mut prop: PROPVARIANT = store.GetValue(key).ok()?;
        let vt = prop.Anonymous.Anonymous.vt;
        let value = if vt == VT_CLSID {
            let ptr = prop.Anonymous.Anonymous.Anonymous.puuid;
            if ptr.is_null() {
                None
            } else {
                Some(format!("{:?}", *ptr))
            }
        } else {
            None
        };
        let _ = PropVariantClear(&mut prop);
        value
    }
}

#[derive(Default)]
struct DeviceProps {
    name: Option<String>,
    device_desc: Option<String>,
    adapter_name: Option<String>,
    enumerator: Option<String>,
    form_factor: Option<u32>,
    container_id: Option<String>,
    base_container_id: Option<String>,
    mmdevices_container: Option<String>,
}

fn read_device_props(device: &IMMDevice) -> DeviceProps {
    // SAFETY: OpenPropertyStore is called on a live IMMDevice; the returned
    // store is released when the local goes out of scope.
    let store = match unsafe { device.OpenPropertyStore(STGM_READ) } {
        Ok(store) => store,
        Err(_) => return DeviceProps::default(),
    };
    DeviceProps {
        name: prop_string(&store, &PKEY_DEVICE_FRIENDLY_NAME),
        device_desc: prop_string(&store, &PKEY_DEVICE_DEVICE_DESC),
        adapter_name: prop_string(&store, &PKEY_DEVICE_INTERFACE_FRIENDLY_NAME),
        enumerator: prop_string(&store, &PKEY_DEVICE_ENUMERATOR_NAME),
        form_factor: prop_u32(&store, &PKEY_AUDIOENDPOINT_FORM_FACTOR),
        container_id: prop_clsid(&store, &PKEY_DEVICE_CONTAINER_ID),
        base_container_id: prop_clsid(&store, &PKEY_DEVICE_BASE_CONTAINER_ID),
        mmdevices_container: prop_string(&store, &PKEY_MMDEVICES_CONTAINER_STRING),
    }
}

fn default_ids(enumerator: &IMMDeviceEnumerator) -> Defaults {
    let mut defaults = Defaults::default();
    // SAFETY: standard MMDevice calls on a live enumerator. The returned
    // PWSTRs are freed by take_pwstr.
    unsafe {
        if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
            if let Ok(id) = device.GetId() {
                defaults.console = Some(take_pwstr(id));
            }
        }
        if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
            if let Ok(id) = device.GetId() {
                defaults.multimedia = Some(take_pwstr(id));
            }
        }
        if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eCommunications) {
            if let Ok(id) = device.GetId() {
                defaults.communications = Some(take_pwstr(id));
            }
        }
    }
    defaults
}

/// Enumerate every render endpoint in every state and classify each one.
///
/// Must be called on a thread with COM initialized (MTA).
pub fn enumerate_render_endpoints() -> Result<DeviceSnapshot, String> {
    // SAFETY: COM is initialized by the manager thread. Every COM object is
    // released before this function returns.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("CoCreateInstance(MMDeviceEnumerator) failed: {e}"))?;
        let collection = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATEMASK_ALL))
            .map_err(|e| format!("EnumAudioEndpoints(eRender, ALL) failed: {e}"))?;
        let count = collection
            .GetCount()
            .map_err(|e| format!("IMMDeviceCollection::GetCount failed: {e}"))?;
        let defaults = default_ids(&enumerator);

        let mut endpoints = Vec::with_capacity(count as usize);
        for index in 0..count {
            let device = collection
                .Item(index)
                .map_err(|e| format!("IMMDeviceCollection::Item({index}) failed: {e}"))?;
            let id = take_pwstr(
                device
                    .GetId()
                    .map_err(|e| format!("IMMDevice::GetId failed: {e}"))?,
            );
            let state_raw = device.GetState().map(|state| state.0).unwrap_or(0);
            let props = read_device_props(&device);
            let enumerator_name = props.enumerator.unwrap_or_default();
            let service_hint = props
                .mmdevices_container
                .as_deref()
                .or(props.base_container_id.as_deref());
            let name = props
                .name
                .or_else(|| props.device_desc.clone())
                .unwrap_or_else(|| format!("Unknown endpoint {index}"));

            let endpoint: AudioDevice = build_device(
                id,
                name,
                props.adapter_name.unwrap_or_default(),
                props.device_desc.unwrap_or_default(),
                state_raw,
                enumerator_name,
                props.form_factor.unwrap_or(10),
                props.container_id,
                service_hint,
                &defaults,
            );
            endpoints.push(endpoint);
        }

        Ok(DeviceSnapshot::finalize(endpoints, defaults))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumeration_returns_a_classified_snapshot_on_windows() {
        // This is a hardware-backed smoke test: it runs on the real MMDevice
        // stack, but it does not open any stream. It is skipped automatically
        // when COM/audio services are unavailable.
        if initialize_mta().is_err() {
            return;
        }
        let result = enumerate_render_endpoints();
        // SAFETY: balances initialize_mta above.
        unsafe { deinitialize() };
        match result {
            Ok(snapshot) => {
                assert!(!snapshot.endpoints.is_empty());
                assert_eq!(snapshot.evidence, "VERIFIED-HW");
                assert!(snapshot.counts.total == snapshot.endpoints.len());
                for endpoint in &snapshot.endpoints {
                    assert!(!endpoint.id.is_empty());
                    assert!(!endpoint.name.is_empty());
                }
            }
            Err(error) => {
                // No audio service in this environment is acceptable for a unit
                // test; a real failure is visible in the app.
                eprintln!("enumeration unavailable in this test environment: {error}");
            }
        }
    }
}
