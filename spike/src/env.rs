//! Environment, Bluetooth adapter and LE Audio discoverability probes.
//!
//! Everything here is read-only and uses documented Win32 / WinRT / registry
//! APIs. No audio endpoint is opened in this module.

use serde::{Deserialize, Serialize};
use std::mem::size_of;
use windows::core::{GUID, PCWSTR};
use windows::Devices::Bluetooth::BluetoothAdapter;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW, DIGCF_PRESENT, HDEVINFO,
    SPDRP_DEVICEDESC, SPDRP_DRIVER, SPDRP_FRIENDLYNAME, SPDRP_HARDWAREID, SPDRP_MFG, SPDRP_SERVICE,
    SP_DEVINFO_DATA,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Bluetooth device class GUID `{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}`.
const GUID_DEVCLASS_BLUETOOTH: GUID = GUID::from_u128(0xe0cbf06c_cd8b_4647_bb8a_263b43f0f974);

/// Convert a Rust string to a NUL-terminated UTF-16 buffer for Win32 `W` APIs.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide_buf(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

// ---------------------------------------------------------------------------
// Registry helpers (read-only)
// ---------------------------------------------------------------------------

pub fn reg_string(subkey: &str, value: &str) -> Option<String> {
    let sk = wide(subkey);
    let v = wide(value);
    // SAFETY: valid NUL-terminated UTF-16 strings; the first call only queries
    // the required size, the second fills a buffer of exactly that size.
    unsafe {
        let mut size: u32 = 0;
        let rc = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sk.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        );
        if rc.0 != 0 || size == 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize) / 2 + 1];
        let rc = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sk.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        );
        if rc.0 != 0 {
            return None;
        }
        let s = from_wide_buf(&buf);
        (!s.is_empty()).then_some(s)
    }
}

pub fn reg_dword(subkey: &str, value: &str) -> Option<u32> {
    let sk = wide(subkey);
    let v = wide(value);
    // SAFETY: valid strings; pvdata points to a u32 and pcbdata is its size.
    unsafe {
        let mut data: u32 = 0;
        let mut size: u32 = size_of::<u32>() as u32;
        let rc = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sk.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        );
        (rc.0 == 0).then_some(data)
    }
}

pub fn reg_key_exists(subkey: &str) -> bool {
    let sk = wide(subkey);
    // SAFETY: valid string; the returned handle is closed immediately.
    unsafe {
        let mut hkey = HKEY::default();
        let rc = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sk.as_ptr()),
            None,
            KEY_READ,
            &mut hkey,
        );
        if rc.0 == 0 {
            let _ = RegCloseKey(hkey);
            true
        } else {
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Structures
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsInfo {
    pub product_name: String,
    pub display_version: String,
    pub release_id: String,
    pub build: String,
    pub ubr: Option<u32>,
    pub build_full: String,
    pub edition_id: String,
    pub architecture: String,
    pub caption_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtAdapterInfo {
    pub friendly_name: String,
    pub device_desc: String,
    pub instance_id: String,
    pub manufacturer: String,
    pub service: String,
    pub hardware_ids: Vec<String>,
    pub driver: Option<String>,
    pub driver_desc: Option<String>,
    pub driver_version: Option<String>,
    pub driver_date: Option<String>,
    pub driver_provider: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WinRtBluetoothInfo {
    pub available: bool,
    pub error: Option<String>,
    pub device_id: Option<String>,
    pub bluetooth_address: Option<String>,
    pub classic_supported: Option<bool>,
    pub low_energy_supported: Option<bool>,
    pub central_role_supported: Option<bool>,
    pub peripheral_role_supported: Option<bool>,
    pub advertisement_offload_supported: Option<bool>,
    pub classic_secure_connections_supported: Option<bool>,
    pub low_energy_secure_connections_supported: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LeAudioProbe {
    pub bthleenum_service_present: bool,
    pub bthleenum_image_path: Option<String>,
    pub btha2dp_service_present: bool,
    pub bthhfaud_service_present: bool,
    pub bthhfenum_service_present: bool,
    pub bluetooth_audio_profile_registry_keys: Vec<String>,
    pub le_audio_registry_key_present: bool,
    pub active_btle_render_endpoints: usize,
    pub active_bt_classic_stereo_endpoints: usize,
    pub active_bt_hands_free_endpoints: usize,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvironmentInfo {
    pub collected_at: String,
    pub evidence_label: String,
    pub os: OsInfo,
    pub machine_manufacturer: String,
    pub machine_model: String,
    pub cpu: String,
    pub logical_cpus: Option<u32>,
    pub total_ram_mb: u64,
    pub process_arch: String,
    pub spike_version: String,
    pub rustc_version: Option<String>,
    pub bluetooth_adapters: Vec<BtAdapterInfo>,
    pub bluetooth_winrt: WinRtBluetoothInfo,
    pub le_audio: LeAudioProbe,
    pub notes: Vec<String>,
}

// ---------------------------------------------------------------------------
// Probes
// ---------------------------------------------------------------------------

fn probe_os() -> OsInfo {
    let base = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let product_name = reg_string(base, "ProductName").unwrap_or_else(|| "unknown".into());
    let display_version = reg_string(base, "DisplayVersion").unwrap_or_default();
    let release_id = reg_string(base, "ReleaseId").unwrap_or_default();
    let current_build = reg_string(base, "CurrentBuild").unwrap_or_else(|| "0".into());
    let build_number =
        reg_string(base, "CurrentBuildNumber").unwrap_or_else(|| current_build.clone());
    let ubr = reg_dword(base, "UBR");
    let edition_id = reg_string(base, "EditionID").unwrap_or_default();
    let build_full = match ubr {
        Some(u) => format!("{build_number}.{u}"),
        None => build_number.clone(),
    };
    let architecture = std::env::consts::ARCH.to_string();
    // `ProductName` in the registry still says "Windows 10 ..." on Windows 11;
    // the build number is the authoritative discriminator (>= 22000 is Windows 11).
    let caption_note = match build_number.parse::<u32>() {
        Ok(b) if b >= 22000 && product_name.contains("Windows 10") => format!(
            "Registry ProductName reports '{product_name}' (legacy value kept by Windows 11); build {build_full} is Windows 11."
        ),
        _ => "Registry ProductName and build number agree.".to_string(),
    };
    OsInfo {
        product_name,
        display_version,
        release_id,
        build: build_number,
        ubr,
        build_full,
        edition_id,
        architecture,
        caption_note,
    }
}

fn setupapi_string(hdev: HDEVINFO, data: &SP_DEVINFO_DATA, prop: u32) -> Option<String> {
    let mut buf = [0u8; 2048];
    // SAFETY: hdev/data come from a live device-info set; buf is large enough
    // for the short device property strings we read.
    unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            hdev,
            data,
            windows::Win32::Devices::DeviceAndDriverInstallation::SETUP_DI_REGISTRY_PROPERTY(prop),
            None,
            Some(&mut buf),
            None,
        )
        .ok()?;
    }
    let words: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let s = from_wide_buf(&words);
    (!s.is_empty()).then_some(s)
}

fn setupapi_multi_string(hdev: HDEVINFO, data: &SP_DEVINFO_DATA, prop: u32) -> Vec<String> {
    let mut buf = [0u8; 2048];
    // SAFETY: same as setupapi_string.
    unsafe {
        if SetupDiGetDeviceRegistryPropertyW(
            hdev,
            data,
            windows::Win32::Devices::DeviceAndDriverInstallation::SETUP_DI_REGISTRY_PROPERTY(prop),
            None,
            Some(&mut buf),
            None,
        )
        .is_err()
        {
            return Vec::new();
        }
    }
    let words: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    words
        .split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// SetupAPI's Bluetooth class contains the radio adapters AND one service node
/// for every paired device (AVRCP transport, PAN, phonebook, ...) plus the
/// Microsoft enumerators. Only the radio adapters are relevant to the report,
/// so filter the rest out.
fn is_bt_radio_adapter(instance_id: &str, service: &str) -> bool {
    let id = instance_id.to_ascii_uppercase();
    let svc = service.to_ascii_lowercase();
    for prefix in ["BTHENUM\\", "BTHHFENUM\\", "BTHLE\\", "BTH\\MS_", "ROOT\\"] {
        if id.starts_with(prefix) {
            return false;
        }
    }
    !matches!(
        svc.as_str(),
        "bthenum" | "bthleenum" | "rfcomm" | "bthmodem" | "bthpan"
    )
}

fn probe_bluetooth_adapters() -> (Vec<BtAdapterInfo>, usize) {
    let mut out = Vec::new();
    let mut excluded_other_nodes = 0usize;
    // SAFETY: standard SetupAPI enumeration of the Bluetooth device class;
    // every returned handle is destroyed before returning.
    unsafe {
        let hdev = match SetupDiGetClassDevsW(
            Some(&GUID_DEVCLASS_BLUETOOTH),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT,
        ) {
            Ok(h) => h,
            Err(_) => return (out, excluded_other_nodes),
        };
        let mut index = 0u32;
        loop {
            let mut data: SP_DEVINFO_DATA = std::mem::zeroed();
            data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(hdev, index, &mut data).is_err() {
                break;
            }
            index += 1;

            let mut id_buf = [0u16; 512];
            let instance_id =
                match SetupDiGetDeviceInstanceIdW(hdev, &data, Some(&mut id_buf), None) {
                    Ok(()) => from_wide_buf(&id_buf),
                    Err(_) => String::new(),
                };
            let friendly_name = setupapi_string(hdev, &data, SPDRP_FRIENDLYNAME.0)
                .or_else(|| setupapi_string(hdev, &data, SPDRP_DEVICEDESC.0))
                .unwrap_or_default();
            let device_desc = setupapi_string(hdev, &data, SPDRP_DEVICEDESC.0).unwrap_or_default();
            let manufacturer = setupapi_string(hdev, &data, SPDRP_MFG.0).unwrap_or_default();
            let service = setupapi_string(hdev, &data, SPDRP_SERVICE.0).unwrap_or_default();
            if !is_bt_radio_adapter(&instance_id, &service) {
                excluded_other_nodes += 1;
                continue;
            }
            let hardware_ids = setupapi_multi_string(hdev, &data, SPDRP_HARDWAREID.0);
            let driver_ref = setupapi_string(hdev, &data, SPDRP_DRIVER.0).or_else(|| {
                reg_string(
                    &format!(r"SYSTEM\CurrentControlSet\Enum\{instance_id}"),
                    "Driver",
                )
            });

            let (driver_desc, driver_version, driver_date, driver_provider) = match &driver_ref {
                Some(drv) => {
                    let class_key = format!(r"SYSTEM\CurrentControlSet\Control\Class\{drv}");
                    (
                        reg_string(&class_key, "DriverDesc"),
                        reg_string(&class_key, "DriverVersion"),
                        reg_string(&class_key, "DriverDate"),
                        reg_string(&class_key, "ProviderName"),
                    )
                }
                None => (None, None, None, None),
            };

            out.push(BtAdapterInfo {
                friendly_name,
                device_desc,
                instance_id,
                manufacturer,
                service,
                hardware_ids,
                driver: driver_ref,
                driver_desc,
                driver_version,
                driver_date,
                driver_provider,
            });
        }
        let _ = SetupDiDestroyDeviceInfoList(hdev);
    }
    (out, excluded_other_nodes)
}

fn probe_winrt_bluetooth() -> WinRtBluetoothInfo {
    let mut info = WinRtBluetoothInfo::default();
    // WinRT activation from an MTA thread; `.get()` blocks until the adapter
    // is returned (typically milliseconds).
    let result = (|| -> std::result::Result<(), String> {
        let op = BluetoothAdapter::GetDefaultAsync().map_err(|e| format!("{e}"))?;
        // windows-future 0.3 completes async operations through `when`; bridge
        // the completion callback to this thread with a channel.
        let (tx, rx) = std::sync::mpsc::channel();
        op.when(move |res| {
            let _ = tx.send(res);
        })
        .map_err(|e| format!("{e}"))?;
        let adapter = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| "timed out waiting for BluetoothAdapter".to_string())?
            .map_err(|e| format!("{e}"))?;
        info.available = true;
        info.device_id = adapter.DeviceId().ok().map(|h| h.to_string_lossy());
        info.bluetooth_address = adapter.BluetoothAddress().ok().map(|a| format!("{a:012X}"));
        info.classic_supported = adapter.IsClassicSupported().ok();
        info.low_energy_supported = adapter.IsLowEnergySupported().ok();
        info.central_role_supported = adapter.IsCentralRoleSupported().ok();
        info.peripheral_role_supported = adapter.IsPeripheralRoleSupported().ok();
        info.advertisement_offload_supported = adapter.IsAdvertisementOffloadSupported().ok();
        info.classic_secure_connections_supported =
            adapter.AreClassicSecureConnectionsSupported().ok();
        info.low_energy_secure_connections_supported =
            adapter.AreLowEnergySecureConnectionsSupported().ok();
        Ok(())
    })();
    if let Err(e) = result {
        info.error = Some(e);
    }
    info
}

fn probe_le_audio(
    active_btle_render_endpoints: usize,
    active_bt_classic_stereo_endpoints: usize,
    active_bt_hands_free_endpoints: usize,
) -> LeAudioProbe {
    let mut p = LeAudioProbe {
        bthleenum_service_present: reg_key_exists(r"SYSTEM\CurrentControlSet\Services\BthLEEnum"),
        bthleenum_image_path: reg_string(
            r"SYSTEM\CurrentControlSet\Services\BthLEEnum",
            "ImagePath",
        ),
        btha2dp_service_present: reg_key_exists(r"SYSTEM\CurrentControlSet\Services\BthA2dp"),
        bthhfaud_service_present: reg_key_exists(r"SYSTEM\CurrentControlSet\Services\BthHFAud"),
        bthhfenum_service_present: reg_key_exists(r"SYSTEM\CurrentControlSet\Services\BthHFEnum"),
        active_btle_render_endpoints,
        active_bt_classic_stereo_endpoints,
        active_bt_hands_free_endpoints,
        ..Default::default()
    };
    for name in ["A2dp", "AVRCP", "Hfp"] {
        let key = format!(r"SYSTEM\CurrentControlSet\Control\Bluetooth\Audio\{name}");
        if reg_key_exists(&key) {
            p.bluetooth_audio_profile_registry_keys
                .push(name.to_string());
        }
    }
    p.le_audio_registry_key_present =
        reg_key_exists(r"SYSTEM\CurrentControlSet\Control\Bluetooth\LEAudio")
            || reg_key_exists(r"SYSTEM\CurrentControlSet\Control\Bluetooth\Audio\LEAudio");

    p.notes.push(
        "BthLEEnum is the inbox Bluetooth LE GATT enumerator present on Windows 11; its presence does NOT indicate LE Audio / Auracast support."
            .to_string(),
    );
    if p.active_btle_render_endpoints == 0 {
        p.notes.push(
            "No active render endpoint with a BTHLE* enumerator was found, so no LE Audio endpoint is exposed on this machine right now."
                .to_string(),
        );
    }
    p.notes.push(
        "Windows exposes no documented public API for an app to query LE Audio / Auracast capability; status must be confirmed in Settings > Bluetooth & devices and in Microsoft's release notes for this build."
            .to_string(),
    );
    p
}

/// Collect the full environment snapshot. `active_*` counts come from the
/// endpoint enumeration performed just before this call.
pub fn collect_environment(
    active_btle_render_endpoints: usize,
    active_bt_classic_stereo_endpoints: usize,
    active_bt_hands_free_endpoints: usize,
) -> EnvironmentInfo {
    let os = probe_os();
    let sys_root = r"SYSTEM\CurrentControlSet\Control\SystemInformation";
    let machine_manufacturer =
        reg_string(sys_root, "SystemManufacturer").unwrap_or_else(|| "unknown".into());
    let machine_model =
        reg_string(sys_root, "SystemProductName").unwrap_or_else(|| "unknown".into());
    let cpu = reg_string(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
    .unwrap_or_else(|| "unknown".into())
    .trim()
    .to_string();
    let logical_cpus = std::thread::available_parallelism()
        .ok()
        .map(|n| n.get() as u32);
    let total_ram_mb = {
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: dwLength is set as required by GlobalMemoryStatusEx.
        let ok = unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok();
        if ok {
            mem.ullTotalPhys / (1024 * 1024)
        } else {
            0
        }
    };
    let rustc_version = std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

    let (bluetooth_adapters, bt_other_class_nodes) = probe_bluetooth_adapters();
    let bluetooth_winrt = probe_winrt_bluetooth();
    let le_audio = probe_le_audio(
        active_btle_render_endpoints,
        active_bt_classic_stereo_endpoints,
        active_bt_hands_free_endpoints,
    );

    let mut notes = Vec::new();
    if bluetooth_adapters.is_empty() {
        notes.push(
            "No present Bluetooth radio adapter was found via SetupAPI class Bluetooth."
                .to_string(),
        );
    }
    if bt_other_class_nodes > 0 {
        notes.push(format!(
            "SetupAPI class Bluetooth: {bt_other_class_nodes} other device node(s) (paired-device service transports, enumerators, protocol drivers) omitted; only radio adapters are listed."
        ));
    }
    if !bluetooth_winrt.available {
        notes.push(format!(
            "WinRT BluetoothAdapter::GetDefaultAsync did not return an adapter: {}",
            bluetooth_winrt
                .error
                .clone()
                .unwrap_or_else(|| "unknown error".into())
        ));
    }
    notes.push(
        "Driver version/date/provider are read from HKLM\\SYSTEM\\CurrentControlSet\\Control\\Class\\<driver key>."
            .to_string(),
    );

    EnvironmentInfo {
        collected_at: chrono::Local::now().to_rfc3339(),
        evidence_label: "VERIFIED-HW".to_string(),
        os,
        machine_manufacturer,
        machine_model,
        cpu,
        logical_cpus,
        total_ram_mb,
        process_arch: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        spike_version: env!("CARGO_PKG_VERSION").to_string(),
        rustc_version,
        bluetooth_adapters,
        bluetooth_winrt,
        le_audio,
        notes,
    }
}
