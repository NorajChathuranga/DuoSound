//! MMDevice render-endpoint enumeration and Bluetooth classification.
//!
//! Classification uses Windows device properties (enumerator name, form factor,
//! container ID) and never the user-visible device name.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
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

use crate::env::wide;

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
/// PKEY_DeviceInterface_FriendlyName, e.g. "AirPods Pro" (the adapter/device name).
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
/// The MMDevices "device instance / container" string property that Windows
/// writes into the registry, e.g.
/// "{1}.BTHENUM\{0000110B-...}_LOCALMFG&005D\7&E3DBDFB&0&F4B460B2DC10_C00000000".
/// It is not a public PKEY in the `windows` crate, but it is readable through
/// IPropertyStore and is very useful for diagnostics (it contains the service
/// GUID and Bluetooth address). Recorded only as diagnostic detail; grouping
/// uses PKEY_Device_ContainerId.
const PKEY_MMDEVICES_CONTAINER_STRING: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndpointState {
    Active,
    Disabled,
    NotPresent,
    Unplugged,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BusType {
    Bluetooth,
    BluetoothLe,
    Usb,
    Wired,
    Virtual,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BtProfile {
    /// A2DP (stereo music) endpoint: enumerator BTHENUM, service 0000110B/0000110A.
    Stereo,
    /// Hands-Free Profile endpoint: enumerator BTHHFENUM (low-quality mono, may force earbuds into HFP).
    HandsFree,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDevice {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub device_desc: String,
    pub adapter_name: String,
    pub state: EndpointState,
    pub state_raw: u32,
    pub is_available: bool,
    pub is_default_console: bool,
    pub is_default_multimedia: bool,
    pub is_default_communications: bool,
    pub is_default: bool,
    pub enumerator: String,
    pub form_factor: u32,
    pub form_factor_name: String,
    pub container_id: Option<String>,
    pub base_container_id: Option<String>,
    pub mmdevices_container: Option<String>,
    pub bus: BusType,
    pub profile: Option<BtProfile>,
    /// Other endpoint indices that share the same container ID.
    pub same_container_indices: Vec<usize>,
    pub warnings: Vec<String>,
}

impl AudioDevice {
    pub fn is_bluetooth(&self) -> bool {
        matches!(self.bus, BusType::Bluetooth | BusType::BluetoothLe)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContainerGroup {
    pub container_id: String,
    pub endpoint_indices: Vec<usize>,
    pub device_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointSnapshot {
    pub generated_at: String,
    pub evidence_label: String,
    pub endpoints: Vec<AudioDevice>,
    pub container_groups: Vec<ContainerGroup>,
    pub defaults: Defaults,
    pub counts: EndpointCounts,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Defaults {
    pub console: Option<String>,
    pub multimedia: Option<String>,
    pub communications: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EndpointCounts {
    pub total_render_endpoints: usize,
    pub active: usize,
    pub active_bluetooth_stereo: usize,
    pub active_bluetooth_hands_free: usize,
    pub active_bluetooth_le: usize,
    pub active_non_bluetooth: usize,
}

/// Convert a WASAPI device state bitmask to the public state enum.
pub fn parse_state(raw: u32) -> EndpointState {
    match raw & 0x0f {
        0x1 => EndpointState::Active,
        0x2 => EndpointState::Disabled,
        0x4 => EndpointState::NotPresent,
        0x8 => EndpointState::Unplugged,
        _ => EndpointState::Unknown,
    }
}

pub fn classify_bus(enumerator: &str) -> BusType {
    match enumerator.to_ascii_uppercase().as_str() {
        "BTHENUM" | "BTHHFENUM" => BusType::Bluetooth,
        "BTHLE" | "BTHLEENUM" => BusType::BluetoothLe,
        "USB" => BusType::Usb,
        "HDAUDIO" | "INTELAUDIO" | "PCI" => BusType::Wired,
        "ROOT" | "SWD" | "VIRTUAL" | "VAD" | "WDM" => BusType::Virtual,
        _ => BusType::Unknown,
    }
}

/// Classify a Bluetooth render endpoint as A2DP (Stereo) or Hands-Free (HFP).
///
/// Evidence used (never the friendly device name):
/// - Enumerator `BTHHFENUM` is Windows' Hands-Free Profile audio enumerator.
/// - Enumerator `BTHENUM` with the A2DP AudioSink service GUID (0000110B) is stereo.
/// - A service GUID of 0000111E/0000111F/00001108/00001112 indicates HFP.
pub fn classify_bt_profile(enumerator: &str, container_hint: Option<&str>) -> Option<BtProfile> {
    let e = enumerator.to_ascii_uppercase();
    if e == "BTHHFENUM" {
        return Some(BtProfile::HandsFree);
    }
    if e == "BTHENUM" {
        if let Some(hint) = container_hint {
            let h = hint.to_ascii_uppercase();
            if h.contains("0000111E")
                || h.contains("0000111F")
                || h.contains("00001108")
                || h.contains("00001112")
            {
                return Some(BtProfile::HandsFree);
            }
        }
        return Some(BtProfile::Stereo);
    }
    None
}

pub fn form_factor_name(ff: u32) -> String {
    match ff {
        0 => "RemoteNetworkDevice".into(),
        1 => "Speakers".into(),
        2 => "LineLevel".into(),
        3 => "Headphones".into(),
        4 => "Microphone".into(),
        5 => "Headset".into(),
        6 => "Handset".into(),
        7 => "UnknownDigitalPassthrough".into(),
        8 => "SPDIF".into(),
        9 => "DigitalAudioDisplayDevice".into(),
        10 => "UnknownFormFactor".into(),
        other => format!("Unknown({other})"),
    }
}

/// Windows assigns the all-zero / all-`F` container GUID as a sentinel to
/// endpoints whose container is not meaningful (several unrelated onboard
/// devices can share it). Such IDs must never be used for grouping.
pub fn is_meaningful_container(cid: &str) -> bool {
    let u = cid.to_ascii_uppercase();
    !(u == "00000000-0000-0000-0000-000000000000" || u == "00000000-0000-0000-FFFF-FFFFFFFFFFFF")
}

pub fn profile_warnings(profile: Option<BtProfile>, enumerator: &str, bus: BusType) -> Vec<String> {
    let mut w = Vec::new();
    match profile {
        Some(BtProfile::HandsFree) => w.push(
            "Hands-Free (HFP) endpoint: low-quality mono; opening it can force the earbuds into call mode. Prefer the Stereo (A2DP) endpoint."
                .to_string(),
        ),
        None if bus == BusType::BluetoothLe => w.push(
            "Bluetooth LE endpoint (BTHLEENUM): LE Audio profile is not identified by this spike."
                .to_string(),
        ),
        _ => {}
    }
    if enumerator.eq_ignore_ascii_case("BTHENUM") && profile == Some(BtProfile::Stereo) && false {
        // placeholder branch kept intentionally empty; classification lives above
    }
    w
}

// ---------------------------------------------------------------------------
// Property-store helpers
// ---------------------------------------------------------------------------

fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: p is a NUL-terminated UTF-16 string allocated by the COM caller
    // (e.g. PropVariantToStringAlloc or GetId); it is freed with CoTaskMemFree.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
        s
    }
}

fn prop_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: store and key are valid; GetValue returns an owned PROPVARIANT
    // that we clear before returning.
    unsafe {
        let mut prop: PROPVARIANT = store.GetValue(key).ok()?;
        let res = PropVariantToStringAlloc(&prop).ok().map(|p| take_pwstr(p));
        let _ = PropVariantClear(&mut prop);
        res.filter(|s| !s.is_empty())
    }
}

fn prop_u32(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<u32> {
    // SAFETY: reading the VT_UI4 arm of the returned PROPVARIANT only after
    // checking its vt tag; prop is cleared before returning.
    unsafe {
        let mut prop: PROPVARIANT = store.GetValue(key).ok()?;
        let vt = prop.Anonymous.Anonymous.vt;
        let val = if vt == VT_UI4 {
            Some(prop.Anonymous.Anonymous.Anonymous.ulVal)
        } else {
            None
        };
        let _ = PropVariantClear(&mut prop);
        val
    }
}

fn prop_clsid(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: reading the VT_CLSID arm (a pointer to a GUID owned by the
    // PROPVARIANT) only after checking vt; formatted before clearing prop.
    unsafe {
        let mut prop: PROPVARIANT = store.GetValue(key).ok()?;
        let vt = prop.Anonymous.Anonymous.vt;
        let val = if vt == VT_CLSID {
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
        val
    }
}

fn read_device_props(dev: &IMMDevice) -> DeviceProps {
    let store = match unsafe { dev.OpenPropertyStore(STGM_READ) } {
        Ok(s) => s,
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

// ---------------------------------------------------------------------------
// Enumeration
// ---------------------------------------------------------------------------

fn default_ids(enumerator: &IMMDeviceEnumerator) -> Defaults {
    let mut d = Defaults::default();
    // SAFETY: standard MMDevice calls on a valid enumerator; returned PWSTRs
    // are freed by take_pwstr.
    unsafe {
        if let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
            if let Ok(id) = dev.GetId() {
                d.console = Some(take_pwstr(id));
            }
        }
        if let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
            if let Ok(id) = dev.GetId() {
                d.multimedia = Some(take_pwstr(id));
            }
        }
        if let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eCommunications) {
            if let Ok(id) = dev.GetId() {
                d.communications = Some(take_pwstr(id));
            }
        }
    }
    d
}

/// Enumerate every render endpoint in every state (active, disabled, not
/// present, unplugged) through MMDevice, then classify each one.
///
/// Caller must have COM initialized (MTA is fine).
pub fn enumerate_render_endpoints() -> Result<EndpointSnapshot> {
    // SAFETY: COM is initialized by the caller; all returned COM objects are
    // released before this function returns.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .context("CoCreateInstance(MMDeviceEnumerator) failed")?;
        let collection = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATEMASK_ALL))
            .context("EnumAudioEndpoints(eRender, ALL) failed")?;
        let count = collection
            .GetCount()
            .context("IMMDeviceCollection::GetCount failed")?;
        let defaults = default_ids(&enumerator);

        let mut endpoints = Vec::with_capacity(count as usize);
        for i in 0..count {
            let dev = collection
                .Item(i)
                .with_context(|| format!("Item({i}) failed"))?;
            let id = take_pwstr(dev.GetId().context("IMMDevice::GetId failed")?);
            let state_raw = dev.GetState().map(|s| s.0).unwrap_or(0);
            let state = parse_state(state_raw);
            let p = read_device_props(&dev);
            let enumerator_name = p.enumerator.unwrap_or_default();
            let container_hint = p
                .mmdevices_container
                .as_deref()
                .or(p.base_container_id.as_deref());
            let bus = classify_bus(&enumerator_name);
            let profile = classify_bt_profile(&enumerator_name, container_hint);
            let form_factor = p.form_factor.unwrap_or(10);
            let warnings = profile_warnings(profile, &enumerator_name, bus);

            endpoints.push(AudioDevice {
                index: i as usize,
                id: id.clone(),
                name: p
                    .name
                    .or_else(|| p.device_desc.clone())
                    .unwrap_or_else(|| format!("Unknown endpoint {i}")),
                device_desc: p.device_desc.unwrap_or_default(),
                adapter_name: p.adapter_name.unwrap_or_default(),
                state,
                state_raw,
                is_available: state == EndpointState::Active,
                is_default_console: defaults.console.as_deref() == Some(id.as_str()),
                is_default_multimedia: defaults.multimedia.as_deref() == Some(id.as_str()),
                is_default_communications: defaults.communications.as_deref() == Some(id.as_str()),
                is_default: defaults.console.as_deref() == Some(id.as_str())
                    || defaults.multimedia.as_deref() == Some(id.as_str()),
                enumerator: enumerator_name,
                form_factor,
                form_factor_name: form_factor_name(form_factor),
                container_id: p.container_id,
                base_container_id: p.base_container_id,
                mmdevices_container: p.mmdevices_container,
                bus,
                profile,
                same_container_indices: Vec::new(),
                warnings,
            });
        }

        // Group endpoints that share a meaningful container ID.
        let mut container_groups: Vec<ContainerGroup> = Vec::new();
        for ep in &endpoints {
            if let Some(cid) = &ep.container_id {
                if !is_meaningful_container(cid) {
                    continue;
                }
                if let Some(g) = container_groups.iter_mut().find(|g| &g.container_id == cid) {
                    g.endpoint_indices.push(ep.index);
                    g.device_names.push(ep.name.clone());
                } else {
                    container_groups.push(ContainerGroup {
                        container_id: cid.clone(),
                        endpoint_indices: vec![ep.index],
                        device_names: vec![ep.name.clone()],
                    });
                }
            }
        }
        for ep in &mut endpoints {
            if let Some(cid) = &ep.container_id {
                if !is_meaningful_container(cid) {
                    continue;
                }
                if let Some(g) = container_groups.iter().find(|g| &g.container_id == cid) {
                    ep.same_container_indices = g
                        .endpoint_indices
                        .iter()
                        .copied()
                        .filter(|&x| x != ep.index)
                        .collect();
                }
            }
        }

        let counts = EndpointCounts {
            total_render_endpoints: endpoints.len(),
            active: endpoints.iter().filter(|e| e.is_available).count(),
            active_bluetooth_stereo: endpoints
                .iter()
                .filter(|e| {
                    e.is_available
                        && e.bus == BusType::Bluetooth
                        && e.profile == Some(BtProfile::Stereo)
                })
                .count(),
            active_bluetooth_hands_free: endpoints
                .iter()
                .filter(|e| e.is_available && e.profile == Some(BtProfile::HandsFree))
                .count(),
            active_bluetooth_le: endpoints
                .iter()
                .filter(|e| e.is_available && e.bus == BusType::BluetoothLe)
                .count(),
            active_non_bluetooth: endpoints
                .iter()
                .filter(|e| e.is_available && !e.is_bluetooth())
                .count(),
        };

        Ok(EndpointSnapshot {
            generated_at: chrono::Local::now().to_rfc3339(),
            evidence_label: "VERIFIED-HW".to_string(),
            endpoints,
            container_groups,
            defaults,
            counts,
        })
    }
}

/// Find the friendly label used in reports for the default output.
pub fn find_device<'a>(snapshot: &'a EndpointSnapshot, index: usize) -> Option<&'a AudioDevice> {
    snapshot.endpoints.iter().find(|e| e.index == index)
}

/// Resolve a CLI selector: numeric index, exact device ID, or unique
/// case-insensitive substring of the friendly name / adapter name / device ID.
pub fn resolve_selector(snapshot: &EndpointSnapshot, selector: &str) -> Result<usize> {
    let s = selector.trim();
    if let Ok(idx) = s.parse::<usize>() {
        if snapshot.endpoints.iter().any(|e| e.index == idx) {
            return Ok(idx);
        }
        anyhow::bail!("no render endpoint with index {idx}");
    }
    if let Some(ep) = snapshot.endpoints.iter().find(|e| e.id == s) {
        return Ok(ep.index);
    }
    let needle = s.to_lowercase();
    let matches: Vec<&AudioDevice> = snapshot
        .endpoints
        .iter()
        .filter(|e| {
            e.name.to_lowercase().contains(&needle)
                || e.adapter_name.to_lowercase().contains(&needle)
                || e.device_desc.to_lowercase().contains(&needle)
                || e.id.to_lowercase().contains(&needle)
        })
        .collect();
    match matches.len() {
        0 => anyhow::bail!("no render endpoint matches '{s}'"),
        1 => Ok(matches[0].index),
        _ => {
            let list = matches
                .iter()
                .map(|e| format!("[{}] {} ({:?}, {:?})", e.index, e.name, e.state, e.bus))
                .collect::<Vec<_>>()
                .join("; ");
            anyhow::bail!("selector '{s}' is ambiguous, matches: {list}")
        }
    }
}

/// Unused helper kept for symmetry with `wide` usage in tests.
#[allow(dead_code)]
pub fn wide_pcwstr(s: &str) -> Vec<u16> {
    wide(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_masks_ignore_upper_bits() {
        assert_eq!(parse_state(0x1), EndpointState::Active);
        assert_eq!(parse_state(0x4), EndpointState::NotPresent);
        assert_eq!(parse_state(0x10000004), EndpointState::NotPresent);
        assert_eq!(parse_state(0x20000004), EndpointState::NotPresent);
        assert_eq!(parse_state(0x22000004), EndpointState::NotPresent);
        assert_eq!(parse_state(0x2), EndpointState::Disabled);
        assert_eq!(parse_state(0x8), EndpointState::Unplugged);
        assert_eq!(parse_state(0), EndpointState::Unknown);
    }

    #[test]
    fn bus_classification_by_enumerator_only() {
        assert_eq!(classify_bus("BTHENUM"), BusType::Bluetooth);
        assert_eq!(classify_bus("bthenum"), BusType::Bluetooth);
        assert_eq!(classify_bus("BTHHFENUM"), BusType::Bluetooth);
        assert_eq!(classify_bus("BTHLEENUM"), BusType::BluetoothLe);
        assert_eq!(classify_bus("BTHLE"), BusType::BluetoothLe);
        assert_eq!(classify_bus("USB"), BusType::Usb);
        assert_eq!(classify_bus("HDAUDIO"), BusType::Wired);
        assert_eq!(classify_bus("ROOT"), BusType::Virtual);
        assert_eq!(classify_bus("SWD"), BusType::Virtual);
        assert_eq!(classify_bus("SOMETHINGELSE"), BusType::Unknown);
    }

    #[test]
    fn profile_classification_uses_enumerator_and_service_guid() {
        assert_eq!(
            classify_bt_profile("BTHENUM", None),
            Some(BtProfile::Stereo)
        );
        assert_eq!(
            classify_bt_profile(
                "BTHENUM",
                Some("{1}.BTHENUM\\{0000110B-0000-1000-8000-00805F9B34FB}_LOCALMFG&005D\\7&E3DBDFB&0&F4B460B2DC10_C00000000")
            ),
            Some(BtProfile::Stereo)
        );
        assert_eq!(
            classify_bt_profile("BTHHFENUM", None),
            Some(BtProfile::HandsFree)
        );
        assert_eq!(
            classify_bt_profile(
                "BTHENUM",
                Some("{1}.BTHENUM\\{0000111E-0000-1000-8000-00805F9B34FB}\\x")
            ),
            Some(BtProfile::HandsFree)
        );
        assert_eq!(classify_bt_profile("BTHLEENUM", None), None);
        assert_eq!(classify_bt_profile("HDAUDIO", None), None);
        assert_eq!(classify_bt_profile("ROOT", None), None);
    }

    #[test]
    fn sentinel_containers_are_not_meaningful() {
        assert!(!is_meaningful_container(
            "00000000-0000-0000-FFFF-FFFFFFFFFFFF"
        ));
        assert!(!is_meaningful_container(
            "00000000-0000-0000-0000-000000000000"
        ));
        assert!(is_meaningful_container(
            "94995632-F041-5945-A8B4-D5ECB42C9614"
        ));
    }

    #[test]
    fn hfp_endpoint_produces_warning() {
        let w = profile_warnings(Some(BtProfile::HandsFree), "BTHHFENUM", BusType::Bluetooth);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("Hands-Free"));
        assert!(
            profile_warnings(Some(BtProfile::Stereo), "BTHENUM", BusType::Bluetooth).is_empty()
        );
    }
}
