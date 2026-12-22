# DuoSound — Testing

Status date: 2026-12-23.

Evidence labels: `VERIFIED-HW` observed on this physical machine during a recorded run ·
`AUTOMATED` passed by automated tests needing no audio hardware · `SIMULATED` passed only
against fake/loopback test doubles · `UNVERIFIED` not tested yet or only compiled.
Compilation is never evidence that audio works.

---

## 1. Automated checks (no audio hardware)

Run from `E:\projects\DuoSound` (PowerShell, MSVC toolchain, `CARGO_HOME` on `E:`):

```powershell
$env:CARGO_HOME = 'E:\cargo-home'
$env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-msvc'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

cargo fmt     --manifest-path src-tauri\Cargo.toml
cargo clippy  --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
cargo test    --manifest-path src-tauri\Cargo.toml
npm run typecheck
npm run build
```

Last recorded result (2026-12-23, after the D-017 earbud-only fix and the D-018
native-rate/low-latency pass; the 2026-12-21 result was 82 passed):

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo fmt` | applied, no diff outstanding | `AUTOMATED` |
| `cargo clippy --all-targets -- -D warnings` | clean (no warnings) | `AUTOMATED` |
| `cargo test` | **102 passed, 0 failed** (unit tests; binary + doc-test targets 0) | `AUTOMATED` |
| `npm run typecheck` (`tsc --noEmit`) | pass | `AUTOMATED` |
| `npm run build` (`tsc --noEmit && vite build`) | pass (`dist/assets/index-DxiKpnAP.js` 319.85 kB / `index-C_0qajRP.css` 40.57 kB before gzip) | `AUTOMATED` |
| `npm run tauri build` | release `src-tauri\target\release\duosound.exe` + NSIS installer `src-tauri\target\release\bundle\nsis\DuoSound_0.1.0_x64-setup.exe` (2.54 MiB, unsigned) built 2026-12-23 | `AUTOMATED` |

What the automated tests cover (all pure logic with synthetic data — no real endpoints):

- Error serialization (`{code, message}`), log-level parsing/filter, event tag/payload
  shapes, gate summary content, camelCase DTO serialization, HFP error code
  (`hands_free_not_supported`).
- Bluetooth classification from **properties only** (`BTHENUM`, `BTHHFENUM`, HFP/A2DP
  service GUIDs, `BTHLE`, USB, wired, virtual, all-F container sentinel) using synthetic
  property values; form-factor names; profile warnings.
- Output selection validation: missing endpoint, inactive endpoint, same endpoint, same
  container (two profiles of one physical device), valid single output, valid pair,
  HFP endpoint rejected (alone or paired), Bluetooth + non-Bluetooth pair warning.
- Canonical format helpers (frame/byte/ms conversion, peak/dBFS, clamping) and
  `shared_buffer_hns` (device default period, min-period floor, 1–50 ms clamp, 10 ms
  fallback).
- **Session rate (D-018):** `pick_session_rate` keeps a usable native loopback rate and
  falls back to 48 kHz for abnormal/missing rates; parametric
  `ms_to_frames_at` / `frames_to_ms_at` / `format_desc`; capture
  `session_desired_waveformat` chooses the native rate (44.1 kHz in tests) and the
  canonical default; `CaptureStatus.sampleRate` reflects the session rate.
- SPSC ring buffer: wrap, full/overflow accounting, empty/underrun accounting, monotonic
  frame counters.
- Per-output controls: gain ramp smoothing/click-free behaviour, volume clamp, delay line
  and delay frame limits.
- Signal generators: sine tone frequency/amplitude/fade-in, click track burst cadence.
- Synchronizer: drift controller bounds (±500 ppm), hysteresis/dead band, high-water
  drop fallback, linear resampler ratio/placement, thresholds scaling with the session
  rate (18 ms @ 44.1 kHz ≈ 793 frames; @ 96 kHz = 1728).
- Process helpers: tree walking, descendant checks, top-level process resolution for
  browser helper processes.
- Feedback guard rules: selection membership (one or two outputs), system-source refusal
  when the default endpoint is a selected output, process refusal for self/descendants
  and outputs, runtime violation reasons, and the leakage-warning text for system and
  process sources.
- Leak muting helpers (`audio/leak.rs`): recovery record round-trip/clear, corrupt file
  ignored, merge without duplicates, endpoint de-duplication, empty list is a no-op.
- Engine: strict role parsing (`"a"` / `"b"` only), empty selection rejected and single
  output accepted, `selected_roles` ordering, single-output idle status lists only the
  selected slot, ring capacity/drift target sanity.
- Settings/persistence: `app-settings.json` round-trip (including `muteLeakingOutputs`),
  corrupt/unreadable file falls back to defaults, empty IDs sanitized,
  `reconcile_outputs` (valid unchanged, lost endpoint cleared, restore only with
  auto-reconnect, conflict drops the second slot, stored HFP current/preferred remapped
  to the active Stereo twin without opening HFP).

The Milestone 0 spike also retains its own automated checks: `cd spike; cargo test`
(25 tests) and `duosound-spike.exe selftest` (6 checks) — `AUTOMATED`.

---

## 2. Automated UI/command verification (dev and release)

Method: launch the built app (release `duosound.exe` or `npm run tauri dev`) with
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222 --remote-allow-origins=*"`,
attach to the WebView2 DevTools target over CDP, and evaluate the typed backend commands
through the real WebView (`window.__TAURI_INTERNALS__.invoke`). This proves the command /
event bridge and the UI's data path against the real backend. **It does not prove that
anything is audible** — audio remains `UNVERIFIED` until heard.

Results of the 2026-12-21 release verification: see §5 (updated after the run).

---

## 3. Manual hardware scenarios (Milestone 8 matrix)

These scenarios require a human at the machine with two real output devices (the tested
gate hardware is soundcore R50i + AirPods Pro as active Bluetooth Stereo endpoints; the
laptop speakers or any wired/USB endpoint can stand in for output B in non-Bluetooth
scenarios). **Only scenarios actually performed by a human may be marked
`VERIFIED-HW`.** The table below records the honest current state; a scenario that has
not been performed is `UNVERIFIED` even if the code path compiled or automated tests
pass.

Hardware context (from Milestone 0, D-010): Windows 11 Pro 23H2 build 22631, Realtek
Bluetooth adapter, driver 1.9.1041.3002. The Milestone 0 spike played both earbuds
simultaneously for 52.1 s (`VERIFIED-HW`), with the AirPods Pro disconnecting at 30.9 s
in an earlier run and occasional stutter noted on one earbud.

| # | Scenario | Steps | Expected | Result | Evidence | Date / notes |
| --- | --- | --- | --- | --- | --- | --- |
| H-01 | Device list on this machine | Open Audio Devices; refresh; connect/disconnect one earbud and watch list/event update | All render endpoints listed in all states; Bluetooth profile/bus from properties; live update on change | Not yet performed with the Tauri app | `UNVERIFIED` | Device enumeration itself was observed in Milestone 0/1 diagnostics; live connect/disconnect in the app UI not yet recorded. |
| H-02 | Select one or two outputs and reject invalid choices | Select one active device (earbuds only), save, then optionally add a second distinct active device; try same endpoint, inactive endpoint, two profiles of one device, and a Hands-Free (HFP) endpoint | Single selection accepted; invalid pairs rejected with structured error and inline hint; HFP rejected with `hands_free_not_supported` and not selectable in the UI | Not yet performed by user | `UNVERIFIED` | Validation covered by automated tests. |
| H-03 | Test tone on both outputs (both earbuds) | Select earbuds as A and second device as B; Dashboard → Play test tone (440 Hz, All selected outputs) | Tone audible in both selected outputs; status shows Rendering on both; no errors | Not yet performed with the Tauri app | `UNVERIFIED` | Do not mark `VERIFIED-HW` without hearing it. |
| H-04 | Earbud-only test tone (single output) | Select only the Bluetooth earbuds as A (leave B "Not selected"), Save; Dashboard → All selected outputs → Play test tone | Tone heard only in the earbuds; laptop speakers stay silent; status lists only Output A | Not yet performed | `UNVERIFIED` | Root fix for the speaker-leak/latency report (D-017). |
| H-05 | Click track / relative delay check by ear | Play click track on both; optionally add 0–100 ms delay to one output | Clicks correspond to the delay setting; relative delay judged by ear | Not yet performed | `UNVERIFIED` | Click-track is a calibration aid, not an exact latency measurement. |
| H-06 | Per-output volume, mute, master volume | Drag listener volume A/B, mute one side, change master while audio plays | Gain changes smoothly without clicks; mute silences only that output; master scales both | Not yet performed | `UNVERIFIED` | Ramp/clamp logic covered by automated tests. |
| H-07 | Process sharing (e.g. browser playing music) | Play audio in an app on an endpoint; Audio Sharing → choose that process → Start sharing | Both outputs carry that app's audio; unrelated system sounds are not shared | Not yet performed | `UNVERIFIED` | Loopback capture not yet confirmed by ear. |
| H-08 | System loopback sharing | Choose "System output" as source and start | Both outputs carry the system default output mix | Not yet performed | `UNVERIFIED` | |
| H-09 | Feedback guard refusal | Try to share DuoSound itself or an app currently rendering to output A/B (process); try system loopback when default endpoint is a selected output | Start refused with `feedback_guard` or source marked blocked; nothing opened | Not yet performed live | `UNVERIFIED` | Guard rules covered by automated tests. |
| H-10 | Source ends / process exits while sharing | Start sharing an app, then close it | Session stops or reports `source-ended`; outputs do not play stale audio; UI returns to idle with notice | Not yet performed | `UNVERIFIED` | |
| H-11 | Output device removed while playing | Start a test tone or sharing; remove/unplug one output | Failed output reports `output-failed`; the other keeps playing; app clears/keeps selection per auto-reconnect | Not yet performed with the Tauri app | `UNVERIFIED` | Milestone 0 spike observed AirPods Pro `Unplugged` at 30.9 s with the other stream continuing. |
| H-12 | Automatic reconnection | With auto-reconnect on, reconnect a previously selected device | Device re-selected automatically and announced via `output-selection-changed` | Not yet performed | `UNVERIFIED` | Pure logic covered by automated tests. |
| H-13 | Delay vs sync across outputs | While both earbuds play the same source, adjust one output's delay and note whether sync improves | Delay audible in chosen direction; no claim of exact in-ear latency | Not yet performed | `UNVERIFIED` | |
| H-14 | Short endurance run (5 min, both earbuds) | Play test tone or sharing on both Bluetooth outputs for 5 min | No dropouts/timeouts beyond reported counters; both outputs stay active | Not yet performed | `UNVERIFIED` | |
| H-15 | Full endurance / Milestone 0 gate (≥ 10 min, phase 2, control) | Run `spike\target\release\duosound-spike.exe gate` per README | Clean 10-minute two-BT run, phase-2 same tone in sync, valid control run | Still open from Milestone 0 | `UNVERIFIED` | Gate stays CONDITIONAL GO until run. |
| H-16 | System tray menu | Minimize/close window; use tray Open / Start sharing / Stop sharing / Exit | Window reopens; tray start shares last source or opens window when none; stop stops sharing only; exit quits | Not yet performed by user (mouse interaction on the notification-area icon) | `UNVERIFIED` | Tray icon creation is checked in logs during automated launch; interactively using the tray menu is still pending. |
| H-17 | Start with Windows + start minimized | Settings → enable both, sign out/in (or run `duosound.exe --minimized`) | App starts hidden in tray; tray icon opens window; disabling removes Run entry | Registration/setting verified via commands (§5); actual sign-in launch not performed | `UNVERIFIED` | |
| H-18 | Bluetooth Hands-Free (HFP) safety | If a headset exposes an HFP endpoint, try to select it as output in the UI and attempt to open/share its microphone | HFP endpoint disabled in the UI and rejected by Rust (`hands_free_not_supported`); stored HFP preferences remap to the Stereo (A2DP) twin; DuoSound never opens a Bluetooth capture/microphone endpoint | Not yet performed live | `UNVERIFIED` | Property classification and rejection/remap covered by automated tests. |
| H-19 | DRM-protected playback (limitation check) | Share a DRM-protected stream via process/system loopback | Captured audio may be silence; documented limitation | Not yet performed | `UNVERIFIED` | Windows loopback limitation. |
| H-20 | Earbud-only sharing silences leaking PC speakers | Select only the Bluetooth earbuds as A; play music on the Windows default output (PC speakers); Settings → "Mute other outputs while sharing" on; Audio Sharing → System output → Start sharing | Earbuds receive the music; PC speakers go silent for the session and unmute when sharing stops; UI lists the muted endpoint; `leak-mutes.json` removed after stop | Not yet performed | `UNVERIFIED` | Probe showed system loopback on the muted default Realtek endpoint still yields non-silent frames (§5.2). |
| H-21 | Process sharing leakage warning and mute | Play music in an app routed to PC speakers (non-selected); select only earbuds as A; open Audio Sharing and pick that app | Source shows a warning naming the speaker endpoint with documented fixes; with leak muting on, speakers are muted for the session and restored on stop | Not yet performed | `UNVERIFIED` | Process-loopback capture while its endpoint is muted is `UNVERIFIED` on hardware. |

---

## 4. Reproducing the manual tests

1. Build and launch:
   ```powershell
   npm run tauri build        # or: npm run tauri dev
   ```
2. Connect/verify the output device(s) in Windows Sound settings (active Stereo outputs;
   for earbuds-only listening select just the earbuds as Output A and leave Output B "Not
   selected"; a second device is optional).
3. Open Audio Devices → Refresh → select Output A (and optionally Output B) → Save selection.
4. Open Audio Sharing → Refresh sources → choose a source → Start sharing. Watch the
   activity meters, per-output counters, leakage warnings, "Muted for this sharing
   session" list and diagnostics; confirm the non-selected speakers are silent if leak
   muting is on (Settings).
5. Record the result honestly in the table in §3 (replace "Not yet performed" with the
   date, observation, and evidence label only when it genuinely ran).
6. Attach the relevant log lines from `%LOCALAPPDATA%\com.duosound.app\logs\duosound.YYYY-MM-DD.log`.

---

## 5. Session verification log

### 5.1 Release build verification over CDP (2026-12-21)

Environment: Windows 11 Pro 23H2 (22631), release `src-tauri\target\release\duosound.exe`
launched with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222 --remote-allow-origins=*"`,
driven with a minimal Node CDP client calling `window.__TAURI_INTERNALS__.invoke(...)`
(real Tauri commands through the real WebView) and taking screenshots of all four live
screens. Selected outputs: `Headphones (soundcore R50i)` (A) and `Headphones (AirPods Pro)` (B).

**What was observed (UI/command/engine plumbing — NOT evidence of audible sound):**

| Area | Observation | Evidence |
| --- | --- | --- |
| Device enumeration (`get_audio_devices`) | 33 render endpoints (all states), 4 active: 2 Bluetooth Stereo (A2DP), 0 Hands-Free, 0 LE, 2 non-Bluetooth; names/state/bus/profile/default roles populated; Audio Devices screen rendered the live list and counts. | `VERIFIED-HW` (enumeration on this machine) |
| Selection validation (`set_output_selection`) | Same endpoint → `same_endpoint_selected`; unknown ID → `device_not_found`; unplugged endpoint → `device_not_active`; R50i + AirPods Pro → accepted, returned by `get_audio_devices` and persisted in `app-settings.json` (`outputA`/`outputB`). Selection survived an app restart. | `VERIFIED-HW` (validation/persistence) |
| Output controls | `set_master_volume(0.2)` accepted; `1.5` → `invalid_audio_request`. `set_output_volume(a, 0.5)` accepted; role `c` and volume `-0.1` rejected. `set_output_delay(a, 40)` accepted; `700` rejected. `set_output_mute(b, true)` accepted. Changes reflected in `AudioStatus` and written to `audio-settings.json`. | `VERIFIED-HW` (control path), audible effect `UNVERIFIED` |
| Test tone (`start_test_tone` / `stop_test_tone`) | Invalid target `c` and frequency `5` → `invalid_audio_request`. Tone on both outputs: both threads `started`/`active`, `mmcssRegistered = true`, requested format `48000 Hz, 2 ch, 32-bit float, interleaved`, mix formats 48 kHz (R50i) and 44.1 kHz (AirPods Pro), buffer 100 ms. Single-target A at 660 Hz for 1.5 s: 72,480 frames written, 0 underruns, peak −28 dBFS. Click track on both: both active with peaks −23.1 dBFS. Stop returned `running: false`. Dashboard DOM showed the running state and returned to idle. | `VERIFIED-HW` (WASAPI streams opened, frames rendered), **audible playback `UNVERIFIED`** |
| Feedback guard | `start_audio_sharing({type:"process", pid: <duosound.exe>})` → `feedback_guard` ("part of DuoSound's own process tree"). `get_available_audio_sources` listed the system source, `chrome.exe` (process tree, 1 active session) and `duosound.exe` marked blocked/self. | `VERIFIED-HW` (refusal on this machine) |
| Process loopback sharing | `start_audio_sharing({type:"process", pid: <chrome.exe>})` started a `sharing` session; capture thread opened the process-loopback client and accumulated packets/frames; outputs rendered; `stop_audio_sharing` returned idle. | `VERIFIED-HW` (capture/stream plumbing), **shared audio content `UNVERIFIED` by ear** |
| Settings | `set_start_with_windows(true)` wrote `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\DuoSound = "<release exe>" --minimized` and reported it; `false` removed it (confirmed in registry). `set_start_minimized`, `set_auto_reconnect` round-tripped and persisted. `set_log_level` `info → debug → info` applied; `verbose` → `invalid_log_level`. Preferred outputs shown by name on Settings. | `VERIFIED-HW` (settings path) |
| Start minimized | Defect found: the window was still visible on `--minimized` launch because the window config was visible and the hide in `setup` was overridden. Fixed by creating the window with `"visible": false` and showing it from `setup` unless `--minimized` + `startMinimized` is set. Re-verified with Win32 `EnumWindows`: normal launch → `Tauri Window vis=True`; `--minimized` with preference on → `Tauri Window vis=False`, log "started minimized to the system tray". | `VERIFIED-HW` |
| Tray | Log records "system tray icon created" on every launch; tray helper window exists (`tray_icon_app`). Menu clicks and left-click reopen were not driven programmatically. | icon creation `VERIFIED-HW`; menu interaction `UNVERIFIED` (H-16) |
| Defect found and fixed | `CaptureStatus.bufferFrames` reported an implausible value from the process-loopback client; now only values in `1..=96000` frames are published (`bufferFrames: 0` when the driver value is implausible). | `VERIFIED-HW` after rebuild |
| Builds | `cargo fmt`, `cargo clippy --all-targets -- -D warnings` clean, `cargo test` **82 passed / 0 failed**, `npm run typecheck` clean, `npm run build` pass, `npx tauri build` release exe + NSIS installer. | `AUTOMATED` |

**What was NOT verified:** nobody listened to the output. Audible test tone, audible
shared audio, sync/delay by ear, drift correction on real clocks, device removal
mid-playback, auto-reconnect on a real reconnect, and tray menu interaction all remain
`UNVERIFIED` (see the scenario table in §3). The temporary registry entry and the test
settings were reverted after the run (`startWithWindows` removed, `startMinimized` false,
master volume back to 1.0, last source cleared; preferred outputs left selected).

### 5.2 Earbud-only fix checks (2026-12-22, D-017)

| Area | Observation | Evidence |
| --- | --- | --- |
| Automated checks | `cargo fmt` clean, `cargo clippy --all-targets -- -D warnings` clean, `cargo check --all-targets` clean, `cargo test` **102 passed / 0 failed**, `npx tsc --noEmit` pass, `npm run build` pass. Covers single-output selection/engine status, HFP rejection (`hands_free_not_supported`) and HFP→Stereo remap in `reconcile_outputs`, `shared_buffer_hns` device-period clamp, session-rate helpers (`pick_session_rate`, `session_desired_waveformat`, rate-scaled drift thresholds), leakage-warning helpers, leak-mute recovery-record round-trip/merge/dedupe/empty list. | `AUTOMATED` |
| System-loopback capture while the default render endpoint is muted (temporary probe example, compiled/run then deleted) | Default endpoint `Speakers (Realtek(R) Audio)`, original mute state `false`. A 440 Hz tone was rendered and system loopback captured in shared mode: unmuted 38 400 frames peak 0.39634; after documented `IAudioEndpointVolume::SetMute(true)` 38 400 frames peak 0.46313 (capture continues non-silent); after restoring `SetMute(false)` 24 000 frames peak 0.44748. A repeat run ended with the same restore and peak values 0.50660 / 0.64343 / 0.50660 (approx.) and the endpoint confirmed unmuted. | `VERIFIED-HW` for this Realtek default endpoint only; process-loopback capture under endpoint mute `UNVERIFIED`; other drivers/endpoints `UNVERIFIED` |
| Bluetooth earbud playback (earbuds-only selection, latency, sound quality, speaker silence, HFP behaviour in UI) | No Bluetooth earbuds were connected to the development machine during this session, so none of this was reproduced or heard. The 2026-12-22 UI/command changes were not re-run over CDP either. | `UNVERIFIED` — requires the user to test with real earbuds (H-02, H-03, H-04, H-18, H-20, H-21) |

Live device state during the probe: default render endpoint `Speakers (Realtek(R) Audio)`
(Realtek(R) Audio, HDAUDIO); no Bluetooth endpoint was active. No DuoSound process was
running and the app data directories did not yet exist at inspection time.

### 5.3 Native-rate quality / latency pass (2026-12-23, D-018)

| Area | Observation | Evidence |
| --- | --- | --- |
| Automated checks | `cargo fmt` clean, `cargo clippy --all-targets -- -D warnings` clean, `cargo check --all-targets` clean, `cargo test` **102 passed / 0 failed** (new: `pick_session_rate` keep/fallback cases, `ms_to_frames_at` / `frames_to_ms_at` / `format_desc`, capture `session_desired_waveformat` at 44.1 kHz plus canonical default, `CaptureStatus.sampleRate`, drift thresholds scaling with the session rate), `npx tsc --noEmit` pass, `npm run build` pass, `npm run tauri build` release rebuilt. | `AUTOMATED` |
| Sessions run at the loopback source's native rate | Code + unit tests only. Capture now reads the loopback `GetMixFormat` rate; outputs open at that rate, so a 44.1 kHz source to a 44.1 kHz earbud (AirPods Pro mix 44.1 kHz) is delivered with **no Windows rate conversion** (previously 44.1 → 48 → 44.1, a double resample DuoSound added on top of the A2DP encode). | Code `AUTOMATED`; audible result `UNVERIFIED` on hardware |
| Software latency target tightened 30→18 ms (high-water 50→36 ms, low-water 12→6 ms) | Constant changes + unit tests; underrun behaviour at the tighter target on real A2DP links is not measured. If stutter appears, relax `DRIFT_TARGET_MS` / `HIGH_WATER_MS` / `LOW_WATER_MS`. | `UNVERIFIED` by ear |
| Audible quality / delay vs a normal Bluetooth connection | Not tested — no BT earbuds were connected during this session. DuoSound cannot remove A2DP transport delay (~100–250 ms) or raise the codec quality above what Windows provides for any Bluetooth playback; it now only removes its own double resample and keeps its own buffer to ~18 ms. | `UNVERIFIED` — test with real earbuds (H-03, H-04, H-13, H-14, H-20) |
