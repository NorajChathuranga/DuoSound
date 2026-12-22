//! Bluetooth render-endpoint classification.
//!
//! Everything here is decided from Windows device properties (enumerator name,
//! form factor, container ID, Bluetooth service GUID hint) and never from the
//! user-visible device name. The classification is deliberately pure so it can
//! be unit tested without audio hardware.
//!
//! Windows normally exposes a Bluetooth headset as two render endpoints:
//!
//! - **Stereo (A2DP)**: enumerator `BTHENUM`, service `0000110B` (AudioSink).
//! - **Hands-Free (HFP)**: enumerator `BTHHFENUM` (or `BTHENUM` with an HFP
//!   service GUID), low-quality mono and call-oriented.

use serde::{Deserialize, Serialize};

/// Bus type of a render endpoint.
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

impl BusType {
    pub fn is_bluetooth(self) -> bool {
        matches!(self, BusType::Bluetooth | BusType::BluetoothLe)
    }

    pub fn label(self) -> &'static str {
        match self {
            BusType::Bluetooth => "Bluetooth",
            BusType::BluetoothLe => "Bluetooth LE",
            BusType::Usb => "USB",
            BusType::Wired => "Wired",
            BusType::Virtual => "Virtual",
            BusType::Unknown => "Unknown",
        }
    }
}

/// Bluetooth audio profile of a render endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BtProfile {
    /// A2DP (stereo music) endpoint.
    Stereo,
    /// Hands-Free Profile endpoint (low-quality mono; may force earbuds into call mode).
    HandsFree,
}

impl BtProfile {
    pub fn label(self) -> &'static str {
        match self {
            BtProfile::Stereo => "Stereo (A2DP)",
            BtProfile::HandsFree => "Hands-Free (HFP)",
        }
    }
}

/// Classify the bus from the endpoint's enumerator name.
///
/// Enumerator names are stable Windows identifiers; the friendly device name
/// is never used.
pub fn classify_bus(enumerator: &str) -> BusType {
    match enumerator.trim().to_ascii_uppercase().as_str() {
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
/// Evidence used:
/// - `BTHHFENUM` is Windows' Hands-Free Profile audio enumerator.
/// - `BTHENUM` with the A2DP AudioSink service GUID (`0000110B`) is stereo.
/// - A service GUID of `0000111E` / `0000111F` / `00001108` / `00001112`
///   indicates HFP.
pub fn classify_bt_profile(enumerator: &str, service_hint: Option<&str>) -> Option<BtProfile> {
    let e = enumerator.trim().to_ascii_uppercase();
    if e == "BTHHFENUM" {
        return Some(BtProfile::HandsFree);
    }
    if e == "BTHENUM" {
        if let Some(hint) = service_hint {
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

/// Human-readable form-factor name (`PKEY_AudioEndpoint_FormFactor`).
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

/// Windows assigns an all-zero / all-`F` container GUID as a sentinel to
/// endpoints whose container is not meaningful; several unrelated onboard
/// devices can share it, so it must never be used for grouping.
pub fn is_meaningful_container(cid: &str) -> bool {
    let u = cid.trim().to_ascii_uppercase();
    !(u == "00000000-0000-0000-0000-000000000000" || u == "00000000-0000-0000-FFFF-FFFFFFFFFFFF")
}

/// Warnings that follow from the endpoint's bus/profile classification.
pub fn profile_warnings(profile: Option<BtProfile>, bus: BusType) -> Vec<String> {
    let mut warnings = Vec::new();
    match profile {
        Some(BtProfile::HandsFree) => warnings.push(
            "Hands-Free (HFP) endpoint: low-quality mono, and opening it can force the earbuds into call mode. Prefer the Stereo (A2DP) endpoint."
                .to_string(),
        ),
        None if bus == BusType::BluetoothLe => warnings.push(
            "Bluetooth LE endpoint (BTHLEENUM): LE Audio profile is not identified on this adapter."
                .to_string(),
        ),
        _ => {}
    }
    if bus == BusType::Virtual {
        warnings.push(
            "Virtual audio device: playback may be captured or processed by another application."
                .to_string(),
        );
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_classification_uses_enumerator_only() {
        assert_eq!(classify_bus("BTHENUM"), BusType::Bluetooth);
        assert_eq!(classify_bus("bthenum"), BusType::Bluetooth);
        assert_eq!(classify_bus("BTHHFENUM"), BusType::Bluetooth);
        assert_eq!(classify_bus("BTHLEENUM"), BusType::BluetoothLe);
        assert_eq!(classify_bus("USB"), BusType::Usb);
        assert_eq!(classify_bus("HDAUDIO"), BusType::Wired);
        assert_eq!(classify_bus("ROOT"), BusType::Virtual);
        assert_eq!(classify_bus("SOMETHINGELSE"), BusType::Unknown);
        // A Bluetooth-sounding name must not change the answer.
        assert_eq!(classify_bus("AirPods Pro"), BusType::Unknown);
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
        let warnings = profile_warnings(Some(BtProfile::HandsFree), BusType::Bluetooth);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Hands-Free"));
        assert!(profile_warnings(Some(BtProfile::Stereo), BusType::Bluetooth).is_empty());
    }

    #[test]
    fn virtual_devices_get_a_warning() {
        let warnings = profile_warnings(None, BusType::Virtual);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Virtual"));
    }
}
