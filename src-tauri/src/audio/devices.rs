//! Playback-endpoint model, grouping and output-selection validation.
//!
//! The structures here are the typed contract between the Rust backend and the
//! React frontend. Enumeration itself lives in [`super::device_manager`].

use serde::{Deserialize, Serialize};

use crate::bluetooth::devices::{
    classify_bt_profile, classify_bus, form_factor_name, is_meaningful_container, profile_warnings,
    BtProfile, BusType,
};

/// Public endpoint state derived from `IMMDevice::GetState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndpointState {
    Active,
    Disabled,
    NotPresent,
    Unplugged,
    Unknown,
}

impl EndpointState {
    pub fn label(self) -> &'static str {
        match self {
            EndpointState::Active => "Active",
            EndpointState::Disabled => "Disabled",
            EndpointState::NotPresent => "Not present",
            EndpointState::Unplugged => "Unplugged",
            EndpointState::Unknown => "Unknown",
        }
    }
}

/// Convert the WASAPI state bitmask to the public state enum. Upper bits carry
/// flags and must be ignored.
pub fn parse_state(raw: u32) -> EndpointState {
    match raw & 0x0f {
        0x1 => EndpointState::Active,
        0x2 => EndpointState::Disabled,
        0x4 => EndpointState::NotPresent,
        0x8 => EndpointState::Unplugged,
        _ => EndpointState::Unknown,
    }
}

/// One Windows render endpoint, described without ever using its name for
/// classification.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub adapter_name: String,
    pub device_desc: String,
    pub state: EndpointState,
    pub state_raw: u32,
    pub is_available: bool,
    pub is_default: bool,
    pub is_default_console: bool,
    pub is_default_multimedia: bool,
    pub is_default_communications: bool,
    pub bus: BusType,
    pub bus_label: String,
    pub profile: Option<BtProfile>,
    pub profile_label: Option<String>,
    pub container_id: Option<String>,
    pub enumerator: String,
    pub form_factor: u32,
    pub form_factor_name: String,
    /// IDs of other endpoints that share this endpoint's meaningful container.
    pub same_container_ids: Vec<String>,
    pub warnings: Vec<String>,
}

impl AudioDevice {
    pub fn is_bluetooth(&self) -> bool {
        self.bus.is_bluetooth()
    }

    pub fn is_hands_free(&self) -> bool {
        self.profile == Some(BtProfile::HandsFree)
    }
}

/// For a Bluetooth Hands-Free (HFP) endpoint, find the active Stereo (A2DP)
/// endpoint of the same physical device (same meaningful container ID).
///
/// Returns `None` when `id` is not a Hands-Free endpoint or no active Stereo
/// profile of that device is present. This lets a stored HFP selection be
/// remapped to the high-quality profile instead of opening HFP (mono, extra
/// delay, call-mode switch).
pub fn stereo_equivalent(snapshot: &DeviceSnapshot, id: &str) -> Option<String> {
    let endpoint = snapshot.endpoint(id)?;
    if !endpoint.is_hands_free() {
        return None;
    }
    let container = endpoint
        .container_id
        .as_deref()
        .filter(|cid| is_meaningful_container(cid))?;
    let candidates: Vec<&AudioDevice> = snapshot
        .endpoints
        .iter()
        .filter(|candidate| {
            candidate.id != endpoint.id
                && candidate.is_available
                && candidate.bus == BusType::Bluetooth
                && candidate.profile == Some(BtProfile::Stereo)
                && candidate.container_id.as_deref() == Some(container)
        })
        .collect();
    candidates
        .iter()
        .find(|candidate| {
            !endpoint.adapter_name.is_empty() && candidate.adapter_name == endpoint.adapter_name
        })
        .or_else(|| candidates.first())
        .map(|candidate| candidate.id.clone())
}

/// Endpoints that belong to the same physical device (for example the Stereo
/// and Hands-Free profiles of one headset).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerGroup {
    pub container_id: String,
    pub endpoint_ids: Vec<String>,
    pub endpoint_names: Vec<String>,
}

/// Default endpoint IDs for the three Windows roles.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Defaults {
    pub console: Option<String>,
    pub multimedia: Option<String>,
    pub communications: Option<String>,
}

/// Aggregate counts used by the UI and diagnostics.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointCounts {
    pub total: usize,
    pub active: usize,
    pub active_bluetooth_stereo: usize,
    pub active_bluetooth_hands_free: usize,
    pub active_bluetooth_le: usize,
    pub active_non_bluetooth: usize,
}

/// A full, immutable snapshot of the render endpoints at one instant.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSnapshot {
    pub generated_at: String,
    /// Snapshot is produced from live MMDevice properties, so it is hardware
    /// evidence rather than a simulation.
    pub evidence: &'static str,
    pub endpoints: Vec<AudioDevice>,
    pub container_groups: Vec<ContainerGroup>,
    pub defaults: Defaults,
    pub counts: EndpointCounts,
}

impl DeviceSnapshot {
    /// Recompute container grouping and counts for an endpoint list.
    pub fn finalize(mut endpoints: Vec<AudioDevice>, defaults: Defaults) -> Self {
        // Group by meaningful container ID.
        let mut groups: Vec<ContainerGroup> = Vec::new();
        for endpoint in &endpoints {
            let Some(container_id) = &endpoint.container_id else {
                continue;
            };
            if !is_meaningful_container(container_id) {
                continue;
            }
            match groups.iter_mut().find(|g| &g.container_id == container_id) {
                Some(group) => {
                    group.endpoint_ids.push(endpoint.id.clone());
                    group.endpoint_names.push(endpoint.name.clone());
                }
                None => groups.push(ContainerGroup {
                    container_id: container_id.clone(),
                    endpoint_ids: vec![endpoint.id.clone()],
                    endpoint_names: vec![endpoint.name.clone()],
                }),
            }
        }

        for endpoint in &mut endpoints {
            endpoint.same_container_ids.clear();
            let Some(container_id) = &endpoint.container_id else {
                continue;
            };
            if !is_meaningful_container(container_id) {
                continue;
            }
            if let Some(group) = groups.iter().find(|g| &g.container_id == container_id) {
                endpoint.same_container_ids = group
                    .endpoint_ids
                    .iter()
                    .filter(|id| **id != endpoint.id)
                    .cloned()
                    .collect();
            }
        }

        let counts = EndpointCounts {
            total: endpoints.len(),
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
                .filter(|e| e.is_available && e.is_hands_free())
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

        Self {
            generated_at: chrono::Local::now().to_rfc3339(),
            evidence: "VERIFIED-HW",
            endpoints,
            container_groups: groups,
            defaults,
            counts,
        }
    }

    pub fn endpoint(&self, id: &str) -> Option<&AudioDevice> {
        self.endpoints.iter().find(|e| e.id == id)
    }

    pub fn active(&self) -> impl Iterator<Item = &AudioDevice> {
        self.endpoints.iter().filter(|e| e.is_available)
    }
}

/// Build an endpoint from already-read properties. Kept separate from COM so
/// the classification path can be tested with plain data.
#[allow(clippy::too_many_arguments)]
pub fn build_device(
    id: String,
    name: String,
    adapter_name: String,
    device_desc: String,
    state_raw: u32,
    enumerator: String,
    form_factor: u32,
    container_id: Option<String>,
    service_hint: Option<&str>,
    defaults: &Defaults,
) -> AudioDevice {
    let state = parse_state(state_raw);
    let bus = classify_bus(&enumerator);
    let profile = classify_bt_profile(&enumerator, service_hint);
    let mut warnings = profile_warnings(profile, bus);
    if state != EndpointState::Active {
        warnings.push(format!(
            "Endpoint is {}; it cannot be used until it is active.",
            state.label().to_ascii_lowercase()
        ));
    }
    AudioDevice {
        is_default: defaults.console.as_deref() == Some(id.as_str())
            || defaults.multimedia.as_deref() == Some(id.as_str()),
        is_default_console: defaults.console.as_deref() == Some(id.as_str()),
        is_default_multimedia: defaults.multimedia.as_deref() == Some(id.as_str()),
        is_default_communications: defaults.communications.as_deref() == Some(id.as_str()),
        is_available: state == EndpointState::Active,
        bus_label: bus.label().to_string(),
        profile_label: profile.map(|p| p.label().to_string()),
        state,
        state_raw,
        id,
        name,
        adapter_name,
        device_desc,
        bus,
        profile,
        container_id,
        enumerator,
        form_factor,
        form_factor_name: form_factor_name(form_factor),
        same_container_ids: Vec::new(),
        warnings,
    }
}

/// The user's two chosen outputs. `None` means "not selected yet".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSelection {
    pub a: Option<String>,
    pub b: Option<String>,
}

impl OutputSelection {
    /// True when at least one output slot is selected. A single selected
    /// output is a complete session target (for example earbuds-only use);
    /// dual-output sharing simply uses both slots when both are set.
    pub fn has_any(&self) -> bool {
        self.a.is_some() || self.b.is_some()
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.a.iter().chain(self.b.iter()).map(String::as_str)
    }
}

/// Why a requested selection was rejected. Mapped to `AppError` by the command
/// layer so the frontend receives a stable `code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionError {
    NotFound {
        id: String,
    },
    NotActive {
        id: String,
        state: EndpointState,
    },
    SameEndpoint,
    SameContainer {
        name: String,
    },
    /// Hands-Free (HFP) Bluetooth profiles are low-quality mono, add large
    /// delay, and can switch earbuds into call mode. They are never opened.
    HandsFree {
        id: String,
        name: String,
    },
}

/// Validate a requested output selection against a live snapshot.
///
/// Rules:
/// - one or two IDs may be selected (at least one is required to start audio);
/// - every selected ID must exist and be active;
/// - the two IDs (when both are set) must differ;
/// - two profiles of the same physical device (same meaningful container) are
///   rejected, because both listeners would be on one device;
/// - Hands-Free (HFP) Bluetooth endpoints are rejected; only Stereo (A2DP) is
///   used for Bluetooth earbuds.
pub fn validate_selection(
    snapshot: &DeviceSnapshot,
    selection: &OutputSelection,
) -> Result<Vec<String>, SelectionError> {
    let mut warnings = Vec::new();
    let mut endpoints = Vec::new();

    for id in selection.ids() {
        let endpoint = snapshot
            .endpoint(id)
            .ok_or_else(|| SelectionError::NotFound { id: id.to_string() })?;
        if !endpoint.is_available {
            return Err(SelectionError::NotActive {
                id: id.to_string(),
                state: endpoint.state,
            });
        }
        endpoints.push(endpoint);
    }

    if selection.a.is_some() && selection.a == selection.b {
        return Err(SelectionError::SameEndpoint);
    }

    if endpoints.len() == 2 {
        let (a, b) = (endpoints[0], endpoints[1]);
        if let (Some(ca), Some(cb)) = (&a.container_id, &b.container_id) {
            if is_meaningful_container(ca) && ca == cb {
                let name = if !a.adapter_name.is_empty() {
                    a.adapter_name.clone()
                } else {
                    b.adapter_name.clone()
                };
                return Err(SelectionError::SameContainer { name });
            }
        }
    }

    if let Some(endpoint) = endpoints.iter().find(|endpoint| endpoint.is_hands_free()) {
        return Err(SelectionError::HandsFree {
            id: endpoint.id.clone(),
            name: endpoint.name.clone(),
        });
    }

    for endpoint in &endpoints {
        warnings.extend(endpoint.warnings.iter().cloned());
    }

    // The user explicitly selected both a Bluetooth earbud and a non-Bluetooth
    // output. Both will be rendered to; make it easy to notice when the aim is
    // earbuds-only listening.
    if endpoints.len() == 2 {
        let bluetooth = endpoints.iter().find(|endpoint| endpoint.is_bluetooth());
        let wired = endpoints.iter().find(|endpoint| !endpoint.is_bluetooth());
        if let (Some(_bt), Some(other)) = (bluetooth, wired) {
            warnings.push(format!(
                "Both a Bluetooth output and a non-Bluetooth output (\"{}\") are selected. DuoSound will play to both; clear the second output on the Audio Devices page to hear only the Bluetooth earbuds.",
                other.name
            ));
        }
    }

    warnings.sort();
    warnings.dedup();
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Defaults {
        Defaults {
            console: Some("speaker-id".into()),
            multimedia: Some("speaker-id".into()),
            communications: Some("headset-id".into()),
        }
    }

    fn device(
        id: &str,
        name: &str,
        enumerator: &str,
        container: Option<&str>,
        state: u32,
    ) -> AudioDevice {
        build_device(
            id.into(),
            name.into(),
            "Adapter".into(),
            "Device".into(),
            state,
            enumerator.into(),
            3,
            container.map(str::to_string),
            None,
            &defaults(),
        )
    }

    fn snapshot(devices: Vec<AudioDevice>) -> DeviceSnapshot {
        DeviceSnapshot::finalize(devices, defaults())
    }

    #[test]
    fn state_masks_ignore_upper_bits() {
        assert_eq!(parse_state(0x1), EndpointState::Active);
        assert_eq!(parse_state(0x10000004), EndpointState::NotPresent);
        assert_eq!(parse_state(0x20000008), EndpointState::Unplugged);
        assert_eq!(parse_state(0x2), EndpointState::Disabled);
        assert_eq!(parse_state(0), EndpointState::Unknown);
    }

    #[test]
    fn defaults_and_classification_are_derived_from_properties() {
        let speaker = device("speaker-id", "Speakers", "HDAUDIO", Some("c1"), 1);
        assert!(speaker.is_default);
        assert!(speaker.is_default_console);
        assert!(speaker.is_default_multimedia);
        assert!(!speaker.is_default_communications);
        assert_eq!(speaker.bus, BusType::Wired);
        assert!(speaker.profile.is_none());

        let buds = device("buds-id", "Headphones", "BTHENUM", Some("c2"), 1);
        assert_eq!(buds.bus, BusType::Bluetooth);
        assert_eq!(buds.profile, Some(BtProfile::Stereo));
        assert_eq!(buds.profile_label.as_deref(), Some("Stereo (A2DP)"));
    }

    #[test]
    fn containers_group_the_two_profiles_of_one_device() {
        let stereo = device("stereo", "Headphones", "BTHENUM", Some("c2"), 1);
        let hands_free = device("hfp", "Headset", "BTHHFENUM", Some("c2"), 1);
        let other = device("other", "Other", "BTHENUM", Some("c3"), 1);
        let snap = snapshot(vec![stereo, hands_free, other]);

        assert_eq!(snap.container_groups.len(), 2);
        let group = snap
            .container_groups
            .iter()
            .find(|g| g.container_id == "c2")
            .expect("group c2");
        assert_eq!(group.endpoint_ids.len(), 2);
        let stereo = snap.endpoint("stereo").expect("stereo");
        assert_eq!(stereo.same_container_ids, vec!["hfp".to_string()]);
        assert_eq!(snap.counts.active_bluetooth_stereo, 2);
        assert_eq!(snap.counts.active_bluetooth_hands_free, 1);
    }

    #[test]
    fn sentinel_container_is_not_grouped() {
        let a = device(
            "a",
            "A",
            "HDAUDIO",
            Some("00000000-0000-0000-FFFF-FFFFFFFFFFFF"),
            1,
        );
        let b = device(
            "b",
            "B",
            "HDAUDIO",
            Some("00000000-0000-0000-FFFF-FFFFFFFFFFFF"),
            1,
        );
        let snap = snapshot(vec![a, b]);
        assert!(snap.container_groups.is_empty());
        assert!(snap.endpoint("a").expect("a").same_container_ids.is_empty());
    }

    #[test]
    fn selection_rejects_missing_inactive_and_duplicate_endpoints() {
        let snap = snapshot(vec![
            device("a", "A", "BTHENUM", Some("c1"), 1),
            device("b", "B", "BTHENUM", Some("c2"), 1),
            device("c", "C", "BTHENUM", Some("c3"), 8),
        ]);

        assert_eq!(
            validate_selection(
                &snap,
                &OutputSelection {
                    a: Some("a".into()),
                    b: Some("missing".into())
                }
            ),
            Err(SelectionError::NotFound {
                id: "missing".into()
            })
        );
        assert_eq!(
            validate_selection(
                &snap,
                &OutputSelection {
                    a: Some("a".into()),
                    b: Some("c".into())
                }
            ),
            Err(SelectionError::NotActive {
                id: "c".into(),
                state: EndpointState::Unplugged
            })
        );
        assert_eq!(
            validate_selection(
                &snap,
                &OutputSelection {
                    a: Some("a".into()),
                    b: Some("a".into())
                }
            ),
            Err(SelectionError::SameEndpoint)
        );
        assert!(validate_selection(
            &snap,
            &OutputSelection {
                a: Some("a".into()),
                b: Some("b".into())
            }
        )
        .is_ok());
    }

    #[test]
    fn selection_rejects_two_profiles_of_the_same_device() {
        let snap = snapshot(vec![
            device("stereo", "Headphones", "BTHENUM", Some("c2"), 1),
            device("hfp", "Headset", "BTHHFENUM", Some("c2"), 1),
        ]);
        assert_eq!(
            validate_selection(
                &snap,
                &OutputSelection {
                    a: Some("stereo".into()),
                    b: Some("hfp".into())
                }
            ),
            Err(SelectionError::SameContainer {
                name: "Adapter".into()
            })
        );
    }

    #[test]
    fn single_output_selection_is_allowed_and_carries_warnings() {
        let snap = snapshot(vec![
            device("stereo", "Headphones", "BTHENUM", Some("c2"), 1),
            device("speaker", "Speakers", "HDAUDIO", Some("c1"), 1),
        ]);
        let warnings = validate_selection(
            &snap,
            &OutputSelection {
                a: Some("stereo".into()),
                b: None,
            },
        )
        .expect("single output allowed");
        assert!(warnings.is_empty());
        assert!(validate_selection(&snap, &OutputSelection::default()).is_ok());
        assert!(validate_selection(
            &snap,
            &OutputSelection {
                a: None,
                b: Some("stereo".into()),
            }
        )
        .is_ok());
    }

    #[test]
    fn bluetooth_plus_non_bluetooth_selection_warns_about_dual_playback() {
        let snap = snapshot(vec![
            device("stereo", "Headphones", "BTHENUM", Some("c2"), 1),
            device("speaker", "Speakers", "HDAUDIO", Some("c1"), 1),
        ]);
        let warnings = validate_selection(
            &snap,
            &OutputSelection {
                a: Some("stereo".into()),
                b: Some("speaker".into()),
            },
        )
        .expect("allowed with warning");
        assert!(warnings.iter().any(|w| w.contains("non-Bluetooth")));
        assert!(warnings.iter().any(|w| w.contains("Speakers")));
    }

    #[test]
    fn hfp_selection_is_rejected() {
        let snap = snapshot(vec![
            device("stereo", "Headphones", "BTHENUM", Some("c2"), 1),
            device("hfp", "Headset", "BTHHFENUM", Some("c3"), 1),
        ]);
        let error = validate_selection(
            &snap,
            &OutputSelection {
                a: Some("stereo".into()),
                b: Some("hfp".into()),
            },
        )
        .expect_err("HFP rejected");
        assert_eq!(
            error,
            SelectionError::HandsFree {
                id: "hfp".into(),
                name: "Headset".into(),
            }
        );
        let single = validate_selection(
            &snap,
            &OutputSelection {
                a: None,
                b: Some("hfp".into()),
            },
        )
        .expect_err("single HFP rejected");
        assert_eq!(
            single,
            SelectionError::HandsFree {
                id: "hfp".into(),
                name: "Headset".into(),
            }
        );
    }

    #[test]
    fn hfp_endpoint_remaps_to_its_stereo_profile_in_the_same_container() {
        let snap = snapshot(vec![
            device("stereo", "Headphones", "BTHENUM", Some("c2"), 1),
            device("hfp", "Headset", "BTHHFENUM", Some("c2"), 1),
            device("other", "Unrelated", "BTHENUM", Some("c3"), 1),
        ]);
        assert_eq!(stereo_equivalent(&snap, "hfp").as_deref(), Some("stereo"));
        // Only Hands-Free IDs are remapped.
        assert_eq!(stereo_equivalent(&snap, "stereo"), None);
        assert_eq!(stereo_equivalent(&snap, "other"), None);
        assert_eq!(stereo_equivalent(&snap, "missing"), None);
    }

    #[test]
    fn hfp_without_active_stereo_twin_has_no_equivalent() {
        // Stereo twin is unplugged (state 0x8), so there is nothing to remap to.
        let snap = snapshot(vec![
            device("stereo", "Headphones", "BTHENUM", Some("c2"), 8),
            device("hfp", "Headset", "BTHHFENUM", Some("c2"), 1),
        ]);
        assert_eq!(stereo_equivalent(&snap, "hfp"), None);
    }
}
