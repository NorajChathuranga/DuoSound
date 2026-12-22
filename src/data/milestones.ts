import type { EvidenceLabel } from "../types/commands";

export interface MilestoneInfo {
  id: string;
  title: string;
  status: "completed" | "in-progress" | "not-started";
  evidence?: EvidenceLabel;
  note: string;
}

/** Mirrors `docs/DEVELOPMENT_ROADMAP.md`; update both together. */
export const MILESTONES: MilestoneInfo[] = [
  {
    id: "0A",
    title: "Feasibility spike (hard gate)",
    status: "completed",
    evidence: "VERIFIED-HW",
    note: "Two earbuds played simultaneously for 52.1 s (0 tool-observed failures, occasional stutter on one earbud). ≥ 10 min, phase 2 and a valid control run remain UNVERIFIED.",
  },
  {
    id: "0B",
    title: "Hardware compatibility report",
    status: "completed",
    evidence: "VERIFIED-HW",
    note: "docs/HARDWARE_COMPATIBILITY.md and DECISION_LOG D-010 record the CONDITIONAL GO outcome and its conditions.",
  },
  {
    id: "1",
    title: "Project foundation",
    status: "completed",
    evidence: "VERIFIED-HW",
    note: "Tauri 2 + React + TypeScript + Vite + Tailwind shell with typed commands/events, non-blocking tracing file logging, structured errors and five screens. Launched and verified in dev and release modes. See D-013.",
  },
  {
    id: "2",
    title: "Audio device management",
    status: "completed",
    evidence: "VERIFIED-HW",
    note: "MMDevice enumeration (33 endpoints, 4 active), defaults, property-based Bluetooth classification, container grouping and IMMNotificationClient change events. Validated in the release app via CDP: invalid selections rejected, valid pair persisted and restored. Hands-Free (HFP) endpoints are now rejected and remapped to Stereo (A2DP) (D-017, AUTOMATED). Live connect/disconnect event still to record (H-01).",
  },
  {
    id: "3",
    title: "Single output engine",
    status: "completed",
    evidence: "UNVERIFIED",
    note: "Shared-mode event-driven WASAPI render worker with MMCSS Pro Audio, device-period shared buffers (1-50 ms), ring buffer, counters and failure isolation. A single selected output (for example Bluetooth earbuds only) is a complete selection. Streams opened on both earbuds and rendered frames with 0 underruns; audible output is UNVERIFIED until confirmed by ear.",
  },
  {
    id: "4",
    title: "Dual output engine",
    status: "completed",
    evidence: "UNVERIFIED",
    note: "Two independent outputs rendered concurrently on the two earbuds (48 kHz stereo f32 canonical), with per-output gain/mute/delay and failure isolation. Audio is UNVERIFIED by ear.",
  },
  {
    id: "5",
    title: "Audio capture and routing",
    status: "completed",
    evidence: "UNVERIFIED",
    note: "Process loopback (primary) / system loopback, process-tree resolution, feedback guard (self-capture refused), leakage warnings naming non-selected outputs still playing the source, and avoidance of Bluetooth capture endpoints. Leak muting (default on) silences leaking non-selected outputs via the documented Windows endpoint mute and restores them on stop/crash recovery; system-loopback capture under endpoint mute was probed on the default Realtek output (VERIFIED-HW, D-017), process-loopback under mute and shared audio by ear are UNVERIFIED. A chrome.exe loopback session captured packets in the 2026-12-21 release CDP run.",
  },
  {
    id: "6",
    title: "Synchronization and audio controls",
    status: "completed",
    evidence: "UNVERIFIED",
    note: "Occupancy monitoring, bounded adaptive resampling for drift compensation (18 ms target, 36 ms high-water drop, thresholds scaled by the session rate), manual delay, click-track calibration aid and honest latency labels. Controls validated and persisted; audible sync, latency improvement and drift control with real clocks are UNVERIFIED.",
  },
  {
    id: "7",
    title: "Complete user interface",
    status: "completed",
    evidence: "VERIFIED-HW",
    note: "Dashboard, Audio Devices, Audio Sharing, Settings, About, system tray, live stats events and persisted settings. Every control calls a real backend command; pages, toggles, start-minimized and registry start-up entry were exercised against Rust through CDP in the release app. Tray menu clicks remain UNVERIFIED (H-16).",
  },
  {
    id: "8",
    title: "Reliability and testing",
    status: "completed",
    evidence: "AUTOMATED",
    note: "102 unit tests for hardware-independent logic and the manual hardware scenario log in docs/TESTING.md (H-01…H-21). Hardware scenarios not yet performed by the user are left UNVERIFIED; the ≥ 2 h soak test has not been run.",
  },
  {
    id: "9",
    title: "Packaging and release",
    status: "in-progress",
    evidence: "UNVERIFIED",
    note: "Release executable and NSIS installer are produced (unsigned); clean-machine installer run and release checklist remain.",
  },
];
