use serde::Serialize;

/// Milestone 0 gate outcome, mirrored from `docs/DECISION_LOG.md` D-010 and
/// `docs/HARDWARE_COMPATIBILITY.md` §1. Keep this in sync with those documents when the
/// full 10-minute gate run is completed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GateSummary {
    pub outcome: &'static str,
    pub evidence: &'static str,
    pub recorded_date: &'static str,
    pub recorded_in: &'static [&'static str],
    pub summary: &'static str,
    pub tested_hardware: TestedHardware,
    pub verified_highlights: &'static [&'static str],
    pub conditions: &'static [&'static str],
    pub unverified: &'static [&'static str],
    pub rerun_command: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestedHardware {
    pub machine: &'static str,
    pub os: &'static str,
    pub bluetooth_adapter: &'static str,
    pub driver: &'static str,
    pub endpoints: &'static [&'static str],
    pub proven_duration_seconds: f64,
}

pub fn gate_summary() -> GateSummary {
    GateSummary {
        outcome: "CONDITIONAL GO",
        evidence: "VERIFIED-HW",
        recorded_date: "2026-12-20",
        recorded_in: &[
            "docs/DECISION_LOG.md (D-010)",
            "docs/HARDWARE_COMPATIBILITY.md (§1, §6, §7)",
        ],
        summary: "Two independent Bluetooth earbuds (soundcore R50i + AirPods Pro, classic A2DP Stereo) played their own tones simultaneously for 52.1 s with zero tool-observed underruns, timeouts, write/wait errors, late events or device events. The observer heard both outputs together with occasional stutter on the soundcore R50i. The 10-minute endurance requirement, phase 2 (same tone on both), phase-2 relative sync and a valid control run are not yet verified.",
        tested_hardware: TestedHardware {
            machine: "ASUS VivoBook 15 X540UBR",
            os: "Windows 11 Pro 23H2, build 22631.5624",
            bluetooth_adapter: "Realtek Bluetooth Adapter (USB\\VID_13D3&PID_3529)",
            driver: "1.9.1041.3002 (2021-11-01), service BTHUSB",
            endpoints: &[
                "Headphones (soundcore R50i) — Bluetooth Stereo (A2DP), mix 48 kHz",
                "Headphones (AirPods Pro) — Bluetooth Stereo (A2DP), mix 44.1 kHz",
            ],
            proven_duration_seconds: 52.1,
        },
        verified_highlights: &[
            "Simultaneous audible playback on both earbuds for 52.1 s (two-Bluetooth run 3).",
            "Shared-mode event-driven WASAPI with AUTOCONVERTPCM | SRC_DEFAULT_QUALITY accepted 48 kHz f32 on a 44.1 kHz endpoint.",
            "Device removal is detected: AirPods Pro went Unplugged at +30.9 s in run 1 and the engine reported device_lost while the other stream kept rendering.",
            "Zero BTHLE*/LE Audio endpoints on this adapter/driver; classic A2DP is the v1 target.",
        ],
        conditions: &[
            "Classic Bluetooth Stereo (A2DP, BTHENUM) render endpoints only; never open Hands-Free (BTHHFENUM) or Bluetooth capture/microphone endpoints.",
            "Tested pair only: soundcore R50i + AirPods Pro on the onboard Realtek Bluetooth Adapter, driver 1.9.1041.3002.",
            "Shared-mode event-driven WASAPI, canonical 48 kHz stereo interleaved f32 with AUTOCONVERTPCM | SRC_DEFAULT_QUALITY, 100 ms buffer, MMCSS Pro Audio, one COM MTA thread per output.",
            "Keep both earbuds awake and in range for the whole session.",
        ],
        unverified: &[
            "≥ 10 minutes (600 s) continuous two-Bluetooth playback.",
            "Phase 2 — same tone (440 Hz) on both outputs, and relative sync in phase 2.",
            "A valid control experiment (one Bluetooth + one non-Bluetooth output, both audible).",
            "Which Windows Sound profile each earbud used (observer answered unsure; properties classify both as Stereo A2DP).",
            "AirPods Pro link stability beyond 52.1 s (run 1 disconnected at 30.9 s).",
        ],
        rerun_command: "cd E:\\projects\\DuoSound\\spike; .\\target\\release\\duosound-spike.exe gate",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_summary_records_conditional_go_without_claiming_endurance() {
        let g = gate_summary();
        assert_eq!(g.outcome, "CONDITIONAL GO");
        assert_eq!(g.evidence, "VERIFIED-HW");
        assert!(g.tested_hardware.proven_duration_seconds < 600.0);
        assert!(
            g.unverified.iter().any(|item| item.contains("10 minutes")),
            "endurance must be listed as unverified"
        );
        assert!(
            g.conditions
                .iter()
                .any(|item| item.contains("A2DP") && item.contains("Hands-Free")),
            "conditions must restrict to A2DP and forbid HFP"
        );
        assert!(!g.summary.contains("10-minute stability"));
    }

    #[test]
    fn gate_summary_serializes_as_camel_case() {
        let json = serde_json::to_value(gate_summary()).expect("serializable");
        assert_eq!(json["outcome"], "CONDITIONAL GO");
        assert_eq!(json["testedHardware"]["provenDurationSeconds"], 52.1);
        assert!(json["rerunCommand"].is_string());
    }
}
