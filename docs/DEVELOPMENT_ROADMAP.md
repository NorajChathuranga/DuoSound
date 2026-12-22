# DuoSound — Development Roadmap

Status date: 2026-12-23
Current position: **Milestone 0A/0B gate outcome CONDITIONAL GO (`VERIFIED-HW`, limited: 52.1 s two-earbud run, occasional stutter on one earbud; ≥ 10 min / phase 2 / valid control still `UNVERIFIED`). Milestones 1-8 implemented; Milestone 9 (packaging/release) in progress. 2026-12-22 earbud-only fix (D-017): single-output selection is valid, HFP rejected/remapped, device-period buffers, leakage warnings, leak muting on non-selected outputs. 2026-12-23 quality/latency pass (D-018): sessions run at the loopback source's native rate (matched earbuds get zero rate conversion), software latency target 18 ms.** Audio playback and capture through the Tauri app have **not yet been confirmed by ear** (`UNVERIFIED`); all audio status in the app is labelled accordingly.

Legend: `VERIFIED-HW` observed on physical hardware · `AUTOMATED` automated tests without hardware · `SIMULATED` fake/loopback devices · `UNVERIFIED` not tested or only compiled.

| Milestone | Objective | Status | Evidence / notes |
| --- | --- | --- | --- |
| **0A — Feasibility spike (hard gate)** | Standalone Rust CLI in `spike/`: environment/LE probe, MMDevice endpoint list, two independent shared-mode event-driven WASAPI streams, ≥ 10 min run, control experiment, human prompts, JSON + text reports. | **Completed as a spike; gate = CONDITIONAL GO; full-length rerun still needed** | Run 3: 52.1 s, 0 underruns/errors, both tones audible together, occasional stutter on soundcore R50i, no dropouts, `in_sync` — `VERIFIED-HW`. Run 1: AirPods Pro went `Unplugged` at 30.9 s (`device_lost`), other stream kept playing. Control runs invalid (run 2 speakers not audible; run 4 0.6 s). Phase 2 and ≥ 10 min **not yet exercised** → `UNVERIFIED`. D-011; 25 unit tests + 6 selftests — `AUTOMATED`. |
| **0B — Hardware compatibility report** | `docs/HARDWARE_COMPATIBILITY.md`: adapter/driver, endpoint list, LE Audio status, two-output and control results, limitations, tool survey, recommended approach. | **Completed (remaining unverified items listed)** | `docs/HARDWARE_COMPATIBILITY.md`; outcome in `docs/DECISION_LOG.md` D-010. |
| **1 — Project foundation** | Tauri 2 + React + TS + Vite + Tailwind; typed commands/events; tracing to file; error handling; five screens; dev + release builds. | **Completed** | MSVC toolchain set up; typed commands/events, non-blocking daily rolling file logging, structured errors, five screens; launched and verified in dev and release modes via CDP (`VERIFIED-HW`); see D-013. |
| **2 — Audio device management** | Enumerate playback endpoints (name, ID, state, default), classify bus/profile by properties, group by container ID, `IMMNotificationClient` connect/disconnect events, typed commands, device selection UI with HFP warnings. | **Completed** | `audio/{devices,device_manager}.rs`, `bluetooth/devices.rs`; `get_audio_devices`, `refresh_audio_devices`, `set_output_selection`; `devices-changed` / `output-selection-changed` events; live Audio Devices screen with A/B pickers, defaults, counts, container groups, warnings; `reconcile_outputs` + auto-reconnect (`AUTOMATED`). Property-only classification tests (`AUTOMATED`). Live attach/detach in the Tauri UI: `UNVERIFIED` (see `docs/TESTING.md` H-01). |
| **3 — Single output engine** | One shared-mode event-driven WASAPI render worker with MMCSS, ring buffer, counters and failure isolation; test button per selected device. | **Completed (code + automated tests); audible output `UNVERIFIED`** | `audio/{output,ring,gain,delay,tone,mmcss,format}.rs`: per-output thread, own MTA init, MMCSS "Pro Audio", event-driven shared mode with `AUTOCONVERTPCM \| SRC_DEFAULT_QUALITY`, shared buffer from the endpoint's device period (1–50 ms clamp, 10 ms fallback; D-017), preallocated buffers, counters, failure domain. `start_test_tone` targets all selected outputs (`"both"`) / A / B for one or two selected outputs; `stop_test_tone`; Dashboard test-tone controls, click track (1 kHz, 20 ms burst/s). Audible playback must be confirmed by ear (`UNVERIFIED`). |
| **4 — Dual output engine** | Two independent render clients; per-output SPSC ring + worker; duplicate canonical PCM; underrun/overrun recovery; independent failure domains; diagnostics counters. | **Completed (code + automated tests); audible output `UNVERIFIED`** | Two `spawn_output` threads per session, canonical 48 kHz stereo f32, rings of 96 000 frames (2 s), per-output gain/mute/delay, counters exposed via `get_audio_status` / `get_audio_diagnostics` / `audio-stats`, `output-failed` emitted by the failing thread; the other output keeps rendering. |
| **5 — Audio capture and routing** | Mode A process loopback (`ActivateAudioInterfaceAsync`, build ≥ 20348), source list from sessions, browser helper-process handling, Mode B system loopback, hard feedback guard, leakage warnings, DRM limitations, never open Bluetooth capture endpoints. | **Completed (code + automated tests); live capture `UNVERIFIED`** | `audio/{capture,sources,process_info,engine,leak}.rs`: process loopback (`new_application_loopback_client(pid, true)`) and system loopback, native-rate stereo f32 capture (D-018) and device-period shared buffers, session/process source list with top-level process resolution, feedback guard enforced before start and re-checked while running, leakage warnings naming non-selected outputs still playing the source (system default or process sessions), opt-out leak muting of those endpoints via documented `IAudioEndpointVolume` with restore on stop and crash-recovery file (D-017), DRM silence note; no Bluetooth capture/microphone endpoint is ever opened. |
| **6 — Synchronization and audio controls** | Per-listener gain/mute/master, persisted settings, per-output delay, occupancy/drift monitoring, bounded adaptive resampling, click-track calibration; honest latency labels. | **Completed (code + automated tests); drift control on real clocks `UNVERIFIED`** | `audio/{gain,delay,tone,synchronizer}.rs` + engine controls: master/listener volume, mute, 0–500 ms delay persisted in `audio-settings.json`; ring-occupancy drift controller (±500 ppm, 3 ms dead band, 18 ms target, 36 ms high-water drop fallback, 6 ms low-water; D-018, thresholds scaled by the session rate); click-track aid; WASAPI buffer/stream latency reported as software figures only, never as in-ear delay. |
| **7 — Complete user interface** | Dark theme, accessible; Dashboard, Devices, Audio Sharing, Settings, system tray; every control wired to real backend. | **Completed UI** | Live Dashboard, Audio Devices (one or two outputs; HFP options disabled), Audio Sharing (source picker, per-selected-output controls, ~30/s activity meters, warnings, muted-for-session list, diagnostics), Settings (start with Windows via HKCU Run, start minimized, auto-reconnect, mute leaking outputs, preferred outputs, fixed dark theme note, log level), About; system tray icon + menu (Open DuoSound, Start sharing, Stop sharing, Exit); persisted `app-settings.json`. Every control calls a real Rust command; event handling for `audio-stats`, `output-failed`, `source-ended`, `devices-changed`, `output-selection-changed`. Verified by release CDP run and screenshot 2026-12-21 (`AUTOMATED`/`VERIFIED-HW` for UI wiring, not for audio; the 2026-12-22 UI/command changes are typechecked/built `AUTOMATED`, not yet re-run over CDP; see D-016, D-017 and `docs/TESTING.md`). |
| **8 — Reliability and testing** | Manual hardware scenario matrix in `docs/TESTING.md`; automated tests for hardware-independent parts; ≥ 2 h soak test. | **Automated tests done; manual matrix pending; soak not run** | `cargo test` 102 passed (`AUTOMATED`); `docs/TESTING.md` created with the full manual hardware scenario table (H-01…H-21), all honestly left `UNVERIFIED` where a human has not yet performed them. ≥ 2 h soak test not run. |
| **9 — Packaging and release** | Release build, installer, docs, permission review, clean-machine install test, code-signing note. | **In progress (artifacts built; clean-machine test pending)** | Final tray-enabled release `duosound.exe` + NSIS installer `DuoSound_0.1.0_x64-setup.exe` (2.52 MiB, unsigned) built by `npm run tauri build`; permissions reviewed (`core:default` only); docs updated (ARCHITECTURE, TESTING, ROADMAP, DECISION_LOG D-016, HARDWARE_COMPATIBILITY, README). Remaining: install/run the installer on a clean or standard user account and record the code-signing/SmartScreen note. |

---

## Immediate next steps

1. **Earbud-only listening check (user).** Select only the Bluetooth earbuds as Output A (leave B "Not selected"), Save, then play the test tone and share music. Confirm tone/music only in the earbuds (PC speakers silent, or muted for the session when "Mute other outputs while sharing" is on and listed in Audio Sharing), no large delay and good quality; then repeat the full matrix `docs/TESTING.md` §3 (H-01…H-21), including single-output sharing, HFP rejection, leak muting and the tray menu. Mark only scenarios actually performed as `VERIFIED-HW`, and record logs from `%LOCALAPPDATA%\com.duosound.app\logs\`.
2. **Close the Milestone 0 gate items.** Run the full interactive `gate` from `spike\` (~20–25 min, both earbuds, laptop speakers audible) to upgrade CONDITIONAL GO → GO if clean.
3. **Soak test.** ≥ 2 h continuous dual-output playback to meet the Milestone 8 soak objective (not yet run).
4. **Milestone 9 finish.** Install `src-tauri\target\release\bundle\nsis\DuoSound_0.1.0_x64-setup.exe` on a clean/standard user account and run the release checklist; note that the installer is unsigned (SmartScreen warning expected until a code-signing certificate is used).

## Gate rerun (Milestone 0)

```powershell
cd E:\projects\DuoSound\spike
.\target\release\duosound-spike.exe list
.\target\release\duosound-spike.exe gate
```

Paste back `spike\reports\gate-summary-*.txt` and the two new `spike-*.txt` reports. If the full 10-minute run, phase 2 (same tone) and a valid control are clean, upgrade the outcome from CONDITIONAL GO to GO in `docs/DECISION_LOG.md`, `docs/HARDWARE_COMPATIBILITY.md`, `src-tauri/src/gate.rs` and `src/data/milestones.ts`.

## Planned repository layout (from the master prompt) vs actual

```text
DuoSound/
  spike/                    standalone feasibility CLI (Milestone 0A)
  src/                      React app (Milestones 1, 7)
  src-tauri/src/            commands.rs, lib.rs, main.rs, state.rs, settings.rs, tray.rs,
                            events.rs, logging.rs, error.rs, gate.rs
    audio/                  devices, device_manager, format, ring, gain, delay, tone,
                            synchronizer, mmcss, process_info, output, capture, sources, leak, engine
    bluetooth/              devices (classification only, no protocol stack)
  docs/                     ARCHITECTURE, HARDWARE_COMPATIBILITY, DEVELOPMENT_ROADMAP,
                            DECISION_LOG, TESTING
  README.md  package.json  .gitignore
```

There is no `windows/`, `utils/`, `audio/mixer.rs`, `audio/volume.rs` or `tests/` directory: those responsibilities live in the focused modules above (`audio/gain.rs`, `audio/format.rs`, `audio/engine.rs`, unit tests co-located in each module).
