# DuoSound — Architecture

Status date: 2026-12-22 (Milestones 2–7 implemented; Milestone 8 tests/log written; Milestone 9 packaging partially done; 2026-12-22 fix: single-output mode, HFP rejection/remap, lower-latency buffers, leak muting and leakage warnings)
Evidence labels used throughout: `VERIFIED-HW`, `AUTOMATED`, `SIMULATED`, `UNVERIFIED`.
Compilation is never treated as evidence that audio works, and audible playback/sync is
labelled `UNVERIFIED` inside the app until a human confirms it by ear.

---

## 1. Overview

DuoSound is a Windows 11 desktop application built with **Tauri 2**: a Rust backend
(`src-tauri/`) and a React + TypeScript frontend (`src/`) rendered in WebView2. It plays
one audio source (a generated test tone, a captured application tree, or the system
default output) to **one or two independent render endpoints**, with per-listener
volume, mute and delay. A single selected output (for example Bluetooth earbuds only)
plays only to that endpoint; adding a second output gives two listeners.

```text
React frontend (src/)
  pages, components, hooks, typed services
        │  typed Tauri commands (invoke)  23 commands
        │  typed Tauri events (backend-event)  7 event kinds
        ▼
Rust backend (src-tauri/src/)
  commands.rs     typed command handlers (all validation in Rust)
  events.rs       typed BackendEvent enum (Rust → frontend)
  state.rs        AppState: settings, effective output selection, reconcile
  settings.rs     app-settings.json + HKCU Run start-up registration
  tray.rs         system tray icon + menu (Open / Start / Stop / Exit)
  gate.rs         recorded Milestone 0 gate summary (mirrors D-010)
  logging.rs      tracing subscriber: console + non-blocking rolling file writer
  error.rs        structured AppError { code, message }
  audio/
    devices.rs         typed endpoint model + validation (`validate_selection`)
    device_manager.rs  COM thread: MMDeviceEnumerator + IMMNotificationClient
    format.rs          session format (stereo f32; native loopback rate, default 48 kHz)
    ring.rs            lock-free SPSC frame ring buffer
    gain.rs            per-output volume/mute/master + click-free gain ramp
    delay.rs           per-output delay line
    tone.rs            test tone + 1 kHz click-track generator
    synchronizer.rs    bounded clock-drift correction (±500 ppm) + fallback drop
    mmcss.rs           MMCSS "Pro Audio" registration helper
    process_info.rs    ToolHelp process snapshot, tree walking and top-level resolution
    output.rs          one independent shared-mode event-driven WASAPI render thread
    capture.rs         process loopback (primary) / system loopback capture thread
    sources.rs         shareable source discovery + hard feedback guard + leakage warnings
    leak.rs            documented endpoint mute of leaking non-selected outputs + crash-recovery record
    engine.rs          session lifecycle, controls, live stats, coordinator
  bluetooth/devices.rs property-only bus/profile classification
```

The audio work never runs in the frontend. The engine runs on its own Rust threads and
keeps rendering if the UI is slow; the frontend only sends commands and subscribes to
events.

---

## 2. Repository layout

```text
DuoSound/
  index.html, package.json, vite.config.ts, tsconfig.json
  src/
    main.tsx                  React root (ErrorBoundary > ErrorProvider > App)
    App.tsx                   navigation shell, backend status, global event handling
    styles/index.css          Tailwind import + base styles
    types/
      commands.ts             all DTOs + COMMANDS names
      events.ts               BackendEvent union + payload types + channel name
      navigation.ts           PageId union
    services/backend.ts       invoke wrappers, BackendError, event subscription
    hooks/
      useAppStatus.ts         status + gate summary + log info
      useAudioDevices.ts      live device snapshot + selection (devices-changed)
      useAudioStatus.ts       live audio status (audio-stats ~30/s)
      useBackendEvents.ts     typed event subscription with cleanup
    context/ErrorContext.tsx  global error notices + window error listeners
    components/               Badge, Button, Card, Toggle, LevelMeter, EvidenceBadge,
                              ErrorBanner, ErrorBoundary, LoadingState, PageHeader, StatusRow
    data/milestones.ts        roadmap mirror for the Dashboard
    pages/                    Dashboard, AudioDevices, AudioSharing, Settings, About
  src-tauri/
    Cargo.toml                tauri 2 (features = ["tray-icon"]), wasapi 0.28, windows 0.62
    build.rs, tauri.conf.json, capabilities/default.json (core:default only)
    icons/
    src/                      see module map in §1
  spike/                      Milestone 0 feasibility CLI (reports in spike/reports/)
  docs/                       ARCHITECTURE, HARDWARE_COMPATIBILITY, DECISION_LOG,
                              DEVELOPMENT_ROADMAP, TESTING
  README.md
```

---

## 3. Typed command contract (Rust → frontend)

All commands are defined in `src-tauri/src/commands.rs` and registered in
`src-tauri/src/lib.rs`; their TypeScript mirrors live in `src/types/commands.ts` and are
invoked only through `src/services/backend.ts`. DTO field names are serialized in
`camelCase`. Blocking audio/device work is dispatched with
`tauri::async_runtime::spawn_blocking` so the UI thread is never blocked.

| Command | Request | Response | Notes |
| --- | --- | --- | --- |
| `get_app_status` | — | `AppStatus` | Versions, OS/arch, milestone label, gate outcome/evidence, audio engine status text, uptime, `eventsEmitted`, `log: LogInfo`. |
| `get_gate_summary` | — | `GateSummary` | Recorded Milestone 0 gate (`CONDITIONAL GO`, `VERIFIED-HW`), hardware, conditions, unverified items. |
| `get_about_info` | — | `AboutInfo` | Description, versions, log location, evidence-label definitions, doc paths. |
| `get_audio_devices` | — | `AudioDevicesView` | Live snapshot + effective selection + selection warnings. |
| `refresh_audio_devices` | — | `AudioDevicesView` | Re-enumerates every render endpoint; emits `devices-changed` (`manual`). |
| `set_output_selection` | `{ outputA, outputB }` | `SelectionResult` | Validated in Rust: one or both may be `Some` (zero clears); each must exist and be active, and two must differ and be on different physical devices (container). Bluetooth Hands-Free (HFP) endpoints are rejected with `hands_free_not_supported`. Persists the preference, sets the effective selection, emits `output-selection-changed`. |
| `get_audio_status` | — | `AudioStatus` | Running/idle session status, outputs, controls, capture, counters. |
| `get_available_audio_sources` | — | `AudioSourcesView` | System loopback + processes owning sessions on render endpoints, each with feedback-guard verdict and leakage warnings. |
| `start_test_tone` | `{ hz?, click?, target? }` | `AudioStatus` | `hz` 20–20000 (default 440), `target` `"both"｜"a"｜"b"`. `"both"` (default) plays on every selected output (one or two); `"a"`/`"b"` require that slot to be selected. `click: true` plays the 1 kHz click track. |
| `stop_test_tone` | — | `AudioStatus` | Stops only a test-tone session; a sharing session is untouched. |
| `start_audio_sharing` | `{ request: { type: "system" } ｜ { type: "process", pid } }` | `AudioStatus` | Runs the hard feedback guard before opening anything; requires at least one selected output; opens only selected outputs; mutes leaking non-selected outputs when enabled; remembers the source for the tray. |
| `stop_audio_sharing` | — | `AudioStatus` | Stops only a sharing session; a test tone is untouched. |
| `set_output_volume` | `{ role: "a"｜"b", volume }` | `AudioStatus` | Linear 0.0–1.0, validated in Rust. |
| `set_output_mute` | `{ role, muted }` | `AudioStatus` | |
| `set_output_delay` | `{ role, delayMs }` | `AudioStatus` | Integer 0–500 ms. |
| `set_master_volume` | `{ volume }` | `AudioStatus` | Linear 0.0–1.0 applied to the selected outputs. |
| `get_audio_diagnostics` | — | `AudioDiagnostics` | Live counters, last session, ring capacity, drift target, notes, evidence label. |
| `get_app_settings` | — | `AppSettingsView` | Start-up registration (read from HKCU Run), start minimized, auto reconnect, mute leaking outputs, theme, preferred selection, last source, settings path. |
| `set_start_with_windows` | `{ enabled }` | `AppSettingsView` | Writes/removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\DuoSound` = `"<exe>" --minimized`. |
| `set_start_minimized` | `{ enabled }` | `AppSettingsView` | Persisted in `app-settings.json`; controls hiding the window when launched with `--minimized`. |
| `set_auto_reconnect` | `{ enabled }` | `AppSettingsView` | Persisted; reconciles the current selection immediately. |
| `set_mute_leaking_outputs` | `{ enabled }` | `AudioStatus` | Persisted in both settings files; controls whether non-selected outputs leaking the shared source are muted during sharing. Applies to the next sharing session. |
| `set_log_level` | `{ level }` | `LogInfo` | Validated in Rust (`invalid_log_level`); applies live `EnvFilter`, emits `log-level-changed`. |

Errors are structured (`AppError` → `{ "code": "...", "message": "..." }`). Codes
(`src-tauri/src/error.rs`): `invalid_log_level`, `log_filter`, `logging_init`,
`event_emit`, `io`, `device_not_found`, `device_not_active`, `same_endpoint_selected`,
`same_device_profiles`, `hands_free_not_supported`, `feedback_guard`,
`audio_unavailable`, `invalid_audio_request`, `audio_engine`, `empty_selection`.

---

## 4. Typed event contract (Rust → frontend)

All backend events use one channel, `backend-event`, as a tagged union
(`src-tauri/src/events.rs` ↔ `src/types/events.ts`):

```json
{ "type": "event-name", "payload": { /* camelCase fields */ } }
```

| Event | When | Frontend reaction |
| --- | --- | --- |
| `backend-ready` | Once after logging init and state setup. | `App` refreshes status + gate. |
| `log-level-changed` | After `set_log_level` succeeds. | Updates displayed log level. |
| `devices-changed` | Initial enumeration, Windows `IMMNotificationClient` notification (debounced 250 ms) or manual refresh, with `reason: "initial"｜"notification"｜"manual"` and the fresh `snapshot`. | `useAudioDevices` replaces snapshot. |
| `output-selection-changed` | After `set_output_selection`, or when reconciliation clears/restores an output after a device change. | `useAudioDevices` updates selection/warnings; Audio Sharing refreshes sources. |
| `audio-stats` | Coordinator ticks about 30 times per second while a session runs (and once when it ends), carrying the full `AudioStatus` with peak meters and counters. | `useAudioStatus` replaces status. |
| `output-failed` | Emitted by the failing output thread itself when its WASAPI stream fails mid-session; the other output keeps rendering. Payload: `output`, `endpointId`, `endpointName`, `reason`, `failedAt`. | `App` shows a dismissible error notice; status cards show Failed. |
| `source-ended` | Emitted by the capture thread / coordinator when the shared source ends (process closed, loopback invalidated) or the runtime feedback guard stops it. Payload: `source`, `reason`, `endedAt`. | `App` shows a notice; Audio Sharing refreshes sources. |

The listener capability comes from `core:default`; the frontend only listens and never
emits privileged events.

---

## 5. Audio device management (Milestone 2)

- `audio/device_manager.rs` runs one dedicated thread that calls
  `CoInitializeEx`-equivalent `wasapi::initialize_mta()`, owns an `IMMDeviceEnumerator`
  and registers an `IMMNotificationClient` (`DeviceEventCallbacks`). Notifications
  trigger a debounced re-enumeration; commands (`snapshot`, `refresh`) talk to it over
  channels with an 8 s refresh timeout.
- Enumeration walks `eRender` in **all** states (`DEVICE_STATEMASK_ALL`) so disabled,
  not-present and unplugged endpoints are visible. For each endpoint it reads
  `PKEY_Device_FriendlyName`, `PKEY_Device_DeviceDesc`, `PKEY_DeviceInterface_FriendlyName`
  (adapter name), `PKEY_Device_EnumeratorName`, `PKEY_Device_ContainerId` /
  `BaseContainerId`, `PKEY_AudioEndpoint_FormFactor` and the default-role flags
  (`eConsole`, `eMultimedia`, `eCommunications`).
- **Bluetooth classification by properties only** (`bluetooth/devices.rs`): enumerator
  `BTHENUM` → `BusType::Bluetooth`; `BTHHFENUM` or HFP service GUID → Hands-Free
  profile; A2DP/AudioSink service GUID or plain `BTHENUM` → Stereo profile; `BTHLE*` →
  `BluetoothLe`. USB, wired and virtual buses follow from the enumerator. Names are
  never inspected. All-F container IDs are ignored (not a real container).
- Container groups list endpoints that are profiles of the same physical device;
  `validate_selection` accepts **one or two** selected endpoints: each must exist and be
  active, a second must be a different endpoint on a different physical device, and any
  Bluetooth Hands-Free (HFP) endpoint is rejected (`SelectionError::HandsFree` →
  `hands_free_not_supported`). Errors use `DeviceNotFound` / `DeviceNotActive` /
  `SameEndpointSelected` / `SameDeviceProfiles` / `HandsFreeNotSupported`. A Bluetooth
  plus non-Bluetooth pair yields a dual-playback warning, and system-loopback leakage
  warnings are produced by `sources.rs` (see §7).
- Snapshots publish `counts` (total, active, active Bluetooth Stereo / Hands-Free / LE,
  active non-Bluetooth) and warnings (e.g. HFP endpoints flagged as low-quality mono,
  may force earbuds into call mode).
- A change hook (`set_change_hook`) runs `AppState::reconcile_selection` on every
  published snapshot: a stored Hands-Free endpoint is first remapped to its active
  Stereo (A2DP) profile in the same container (`stereo_equivalent`) so an old HFP
  selection never opens HFP; a disappeared selected endpoint is cleared and announced
  with `output-selection-changed`; with automatic reconnection on, the persisted
  preferred endpoint is restored as soon as it is active again; with it off, the cleared
  state is persisted as the new preference.

## 6. Audio engine (Milestones 3, 4, 6)

**Session format** (`audio/format.rs`): a session is **stereo, interleaved `f32`** at a
*session sample rate*. The default is 48 kHz (`SAMPLE_RATE`); when a sharing session
starts, the capture thread reads the loopback source's mix rate and, if it is usable
(8–192 kHz), runs the session at that **native rate** (`pick_session_rate`), so the
capture is not resampled by Windows. Every stream requests its format in shared mode
with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM |
AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`. Outputs open at the session rate: an endpoint
whose own mix rate matches the session (typically 44.1 or 48 kHz Bluetooth Stereo)
receives audio with **no rate conversion at all**; an endpoint with a different mix
rate is converted by the Windows engine once, at the last hop. The old path converted
twice (capture to 48 kHz, then render back to 44.1 kHz), which degraded quality
compared with a direct Bluetooth connection — that double conversion is gone (D-018).

**One session at a time.** `AudioEngine` owns either a test-tone session or a sharing
session. `start_test_tone` and `start_sharing` validate the selection in Rust (at least
one selected output), then spawn one output thread per **selected** output (one or two)
and (for sharing) one capture thread. Unselected slots are not listed in
`AudioStatus.outputs`. `stop_kind` stops only
the matching kind; the coordinator stops the session when all outputs finish, when the
capture source ends, or when the runtime feedback guard detects a violation. Session
IDs are monotonic; a finished session is retained as `lastSession` for diagnostics.

**Per-output worker** (`audio/output.rs`) — one OS thread per listener output:
- Calls `wasapi::initialize_mta()` itself and `deinitialize()` on exit.
- Registers MMCSS "Pro Audio" via `AvSetMmThreadCharacteristicsW` (+ best-effort
  `AvSetMmThreadPriority(HIGH)`); failure is recorded (`mmcssRegistered = false`) and
  playback continues.
- Opens the endpoint by MMDevice ID in shared, event-driven mode, event handle set via
  `SetEventHandle`. The shared buffer duration is requested from the endpoint's own
  `IAudioClient::GetDevicePeriod` (default period, clamped by `shared_buffer_hns` to
  1–50 ms; fallback 10 ms when the period is unavailable), so 10 ms-class devices get
  ~10 ms buffers instead of a fixed 100 ms.
- **Sources:** for a test tone, it synthesises frames into its own scratch buffer (sine
  20 ms fade-in, amplitude 0.2, or the click track: 1 kHz 20 ms burst once per second);
  for sharing, it pops canonical frames from its own SPSC ring (`RING_CAPACITY_FRAMES =
  96 000` = 2 s). Underruns are filled with silence and counted; missing data is never
  invented.
- **Per-frame DSP, preallocated, no locks/allocations/logging in the real-time loop:**
  delay line (`DelayLine`, 0–500 ms) → bounded drift resampler (`DriftController`,
  target 18 ms ring occupancy, dead band ±3 ms, max ±500 ppm, high-water 36 ms drop,
  low-water 6 ms) → gain ramp (`GainRamp`, per-frame smoothing toward
  `volume × master`, or 0 while muted) → peak tracking. Occupancy thresholds are
  computed at the session rate; the 18 ms target keeps the software latency buffer to
  ~two capture periods.
- **Counters (atomics):** frames written, seconds rendered, underrun events, zero-filled
  frames, event timeouts, late events, empty events, write/wait errors, max event gap,
  buffer/stream latency reported by WASAPI, ring occupancy/pushed/popped/overflow,
  correction ppm, resampler ratio, emergency dropped frames, device-lost flag, peak
  (linear and dBFS).
- **Failure isolation:** any error in the render loop ends only that thread, stores the
  error in a `OnceLock`, marks `failed`/`deviceLost`, and the thread wrapper emits
  `output-failed` itself. The other output continues; the coordinator publishes stats.
- **Latency honesty:** buffer and stream latency are WASAPI software figures. The app
  never presents them as the true in-ear delay of any earbud.

**Gain, mute and delay controls** (`audio/gain.rs`, `audio/delay.rs`:
`set_output_volume` / `set_output_mute` / `set_output_delay` / `set_master_volume`
validate in Rust (`role` must be `"a"` or `"b"`, volume finite in 0.0–1.0, delay
0–500 ms), update atomics read by the running output thread (so changes apply live),
and persist to `<app config>/audio-settings.json` (`outputA`, `outputB`,
`masterVolume`, `muteLeakingOutputs`), which is loaded and sanitised on engine
construction. `mute_leaking_outputs` defaults to `true`.

**Coordinator** (`engine.rs`): a thread wakes ~every 33 ms while a session runs,
snapshots output/capture state, emits `audio-stats` (~30/s), checks for capture-source
exit and all-outputs-finished, and re-runs the runtime feedback guard for process
sharing. Commands return an `AudioStatus` immediately after start/stop/control changes;
the event stream keeps the UI current.

## 7. Capture, source discovery and feedback guard (Milestone 5)

- `audio/capture.rs` supports two documented WASAPI loopback modes, both requested in
  stereo f32 **at the source's native mix rate** (fallback 48 kHz:
  `session_desired_waveformat` + `pick_session_rate`):
  - **Process loopback** (`CaptureRequest::Process { pid }`): `ActivateAudioInterfaceAsync`
    against the process loopback virtual device with `AudioClient::
    new_application_loopback_client(pid, true)` (Windows build ≥ 20348; this machine is
    22631), capturing the target process tree.
  - **System loopback** (`CaptureRequest::System`): loopback capture on the current
    default render endpoint, capturing everything the Windows audio engine mixes there.
- Captured packets are reinterpreted as `f32` frames, pushed into every selected output's
  ring, and counted (packets, frames, seconds, silent packets, discontinuity packets,
  read/wait errors, buffer size, MMCSS registration). The chosen session rate is
  published on `CaptureShared` before the stream starts so the engine opens matched
  outputs at that rate. Capture requests its shared buffer
  from `get_device_period()` the same way as outputs (1–50 ms clamp, 10 ms fallback).
  Consecutive wait timeouts (50 × 100 ms = 5 s) end the capture stream as failed; render
  threads declare a failure after 30 × 100 ms = 3 s.
- **Never opens Bluetooth capture or microphone endpoints.** The only capture device
  opened is the documented loopback virtual device or an endpoint opened with
  `AUDCLNT_STREAMFLAGS_LOOPBACK`. Capture never opens HFP/microphone endpoints.
- `audio/sources.rs` discovers shareable sources: the system source plus every process
  that owns an audio session (`IAudioSessionManager2` / `IAudioSessionEnumerator`) on a
  render endpoint. Browser and other helper processes are attributed to their top-level
  process via ToolHelp parent chains (`process_info::resolve_top_level_pid`); the
  process tree is captured as a whole.
- **Hard feedback guard (enforced in Rust before any endpoint opens and re-checked
  while sharing):**
  - System loopback is refused if the current default render endpoint is one of the
    selected outputs (it would capture its own playback).
  - Process sharing is refused for DuoSound's own process tree and for any process
    currently rendering audio to any selected output; the runtime check stops the
    session with `source-ended` if the target moves onto a selected output while
    sharing.
- **Leakage warnings (spec §6.3):**
  - The system source is allowed only when the default render endpoint is *not* a
    selected output, and carries a warning naming that default endpoint and explaining
    that it keeps sounding while shared, with documented fixes (mute it in Windows, or
    leave "Mute other outputs while sharing" enabled).
  - Each process source lists active sessions on endpoints that are not selected
    outputs and warns with the leaking endpoint names, the documented per-app routing
    path (Settings > System > Sound > Volume mixer) and muting the device.
  - A Bluetooth + non-Bluetooth selection pair also warns that both devices will play.
  - DRM-protected audio may be captured as silence by Windows loopback — documented,
    not papered over.
- **Leak muting (`audio/leak.rs`, spec §6.3):** when a sharing session starts and
  `muteLeakingOutputs` is enabled (default), the non-selected endpoints that would keep
  playing the shared source are muted with the documented
  `IAudioEndpointVolume::GetMute` / `SetMute(true)` (for system loopback the default
  endpoint; for process loopback, active non-selected endpoints carrying sessions from
  the captured process tree). Endpoints the user already muted are left alone. Only the
  endpoints this run actually muted are unmuted (`SetMute(false)`) when the session
  stops or ends, in a `Drop` safety net, and from a crash-recovery file
  `<app config>/leak-mutes.json` on the next start (`recover_from_record`). Unmute
  failures stay in the record for a later retry. The feature can be turned off with
  "Mute other outputs while sharing" in Settings.
  - Hardware probe on the development machine (temporary example, removed):
    system loopback on the muted default Realtek endpoint still delivered non-silent
    frames (unmuted peak 0.396, muted peak 0.463, restored peak 0.447; original mute
    state `false`, restored `false`). That is `VERIFIED-HW` for system loopback on
    this endpoint only; process loopback under endpoint mute is `UNVERIFIED`.
- Process icons are deliberately not extracted; the source list shows a monogram.

## 8. Frontend

- **App shell** (`App.tsx`): fixed sidebar with five screens (Dashboard, Audio Devices,
  Audio Sharing, Settings, About), gate badge, backend connection indicator, global
  error banner. Handles `backend-ready`, `log-level-changed`, `output-failed` and
  `source-ended` notices app-wide; page hooks handle device/status events.
- **Hooks:** `useAppStatus` (status + gate, retry during Tauri dev bootstrap),
  `useAudioDevices` (loads `get_audio_devices`, listens to `devices-changed` and
  `output-selection-changed`), `useAudioStatus` (loads `get_audio_status`, replaces the
  snapshot on every `audio-stats` event).
- **Dashboard** — live audio session card: start/stop a test tone (frequency + target
  all selected outputs / A / B), start the click track, stop sharing, re-start the last
  sharing source, errors, evidence note and muted-while-sharing list; listener output
  cards for the selected outputs with Rendering/Failed/Muted badges, live peak meters
  and per-output figures; Milestone 0 gate card; backend and logging cards; milestone
  roadmap mirrored from `docs/DEVELOPMENT_ROADMAP.md`.
- **Audio Devices** — live endpoint list from `get_audio_devices` with state, bus,
  profile, default roles, enumerator, container ID, same-container siblings and
  warnings; pickers for output A and output B (optional; single output is valid);
  Hands-Free (HFP) endpoints are marked not usable and cannot be chosen; immediate
  client-side hints plus authoritative Rust validation; "clear selection"; default
  devices and counts; refresh button (`refresh_audio_devices`).
- **Audio Sharing** — step 1 source picker from `get_available_audio_sources` (system
  loopback + processes, blocked reasons, leakage warnings, active-session badges),
  refresh, and start/stop sharing; step 2 mixer for the selected outputs with master
  volume, per-listener volume, mute and delay sliders (live over the running session),
  live peak activity meters and drift / ring / buffer / recovery counters; leakage and
  feedback warnings card including endpoints muted for the session; session diagnostics
  from `get_audio_diagnostics`.
- **Settings** — start with Windows (real HKCU Run registration), start minimized
  (`app-settings.json`), automatic reconnection, "Mute other outputs while sharing"
  (`muteLeakingOutputs`), persisted preferred outputs / last source, live audio control
  summary, fixed dark theme (stated, no fake switch), log level selector with live log
  info.
- **About** — versions, platform, log location, evidence-label legend, doc paths.
- **State/loading and errors:** Rust `AppError` → `{code, message}` → `BackendError` in
  `services/backend.ts`; `ErrorContext` displays notices and listens for unhandled
  rejections/errors; `ErrorBoundary` catches render errors. Backend commands fail with
  `not_in_tauri` outside Tauri and the UI shows an honest error state.
- **Styling:** Tailwind CSS 4 via `@tailwindcss/vite`; Lucide icons; dark slate theme.
- **CSP** in `tauri.conf.json`: `default-src 'self'`; IPC and Vite HMR websocket allowed
  in `connect-src`; inline styles allowed for React.

## 9. System tray, start-up and persistence (Milestone 7 extras)

- `tray.rs` builds one tray icon with tooltip and menu: **Open DuoSound**,
  **Start sharing**, **Stop sharing**, **Exit**. Left click on the icon reopens the main
  window (`show` + `unminimize` + `set_focus`). "Start sharing" re-uses the last source
  stored in `app-settings.json`; if no source has been chosen or the device snapshot is
  not ready, the window is shown instead. Starting/stopping from the tray runs on a
  spawned worker thread so the event loop is never blocked; stop uses
  `stop_kind("sharing")` and leaves a test tone alone.
- **Start-up:** `settings.rs` reads/writes the per-user registry string value
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\DuoSound` = `"<exe>" --minimized`.
  On launch, if `--minimized` is present and the `startMinimized` preference is enabled,
  the main window is hidden so the app lives in the tray.
- **Persistence files:**
  - `<app config>/app-settings.json` — `startMinimized`, `autoReconnect`,
    `muteLeakingOutputs`, `outputA`, `outputB`, `lastSource`. Missing/corrupt files fall
    back to defaults with a logged warning; saves write a temp file and rename.
  - `<app config>/audio-settings.json` — `outputA`, `outputB` controls (volume, muted,
    delay), `masterVolume`, `muteLeakingOutputs`, managed by the audio engine.
  - `<app config>/leak-mutes.json` — endpoints the engine muted for the current sharing
    session; removed when restored, replayed on the next start after a crash.
- **Auto-reconnect:** `AppState` keeps the effective selection plus the persisted
  preference. `reconcile_outputs` (pure, unit-tested) remaps HFP IDs to their Stereo
  twin when available, keeps still-active selections, clears lost endpoints, and
  restores preferred endpoints when automatic reconnection is on (dropping a conflicting
  slot instead of failing). The Settings command reconciles immediately when toggled.

## 10. Logging and security

- `tracing` + `tracing-subscriber` `EnvFilter` behind a `reload::Layer`; default filter
  `warn` for dependencies, `duosound_lib=info`. Selectable levels: `error`, `warn`,
  `info`, `debug`, `trace`.
- Console (stderr) + **non-blocking** rolling daily file writer (`tracing-appender`)
  writing `duosound.YYYY-MM-DD.log` in `%LOCALAPPDATA%\com.duosound.app\logs`. The
  `WorkerGuard` lives in `AppState` until shutdown.
- Real-time threads never log synchronously; the render loop does no logging at all and
  the non-real-time exits/coordinator emit records.
- `capabilities/default.json` grants only `core:default` to the `main` window.
- All frontend input is validated in Rust (selection, source requests, tone frequency,
  target, volume, delay, log level).
- Only documented Windows APIs: WASAPI shared/event-driven and loopback via the
  `wasapi` crate, MMDevice properties, `IMMNotificationClient`, MMCSS, ToolHelp,
  `IAudioEndpointVolume` (`GetMute`/`SetMute` on non-selected leak outputs only), HKCU
  registry (for the user's own startup entry), Tauri tray/menu APIs. No drivers, no
  custom Bluetooth stack, no cloud, no undocumented exports, no mocking of audio.

---

## 11. Testing and build

Checks:

```powershell
npm run typecheck                                  # tsc --noEmit
npm run build                                      # tsc --noEmit && vite build
cargo fmt      --manifest-path src-tauri/Cargo.toml
cargo clippy   --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test     --manifest-path src-tauri/Cargo.toml
npm run tauri dev                                  # dev
npm run tauri build                                # release exe + NSIS installer
```

Automated tests (`AUTOMATED`) cover: structured errors, log level parsing/filter, event
shape, gate summary, Bluetooth bus/profile classification by properties (synthetic
property strings, never names), container/selection validation (including HFP rejection,
single-output selection and BT + non-BT warning), session rate helpers (`pick_session_rate`
native-keep/fallback, parametric `ms_to_frames_at`/`frames_to_ms_at`/`format_desc`, capture
`session_desired_waveformat`), canonical format helpers and device-period shared buffer
selection, SPSC ring buffer (wrap, overflow, underrun, extents), gain ramp/control + delay
line + tone/click generator, drift controller bounds/rate-scaled thresholds and resampler,
process tree helpers/top-level resolution, feedback-guard selection rules and
leakage-warning text, leak record round-trip/merge and empty-list handling, engine
idle/single-output status and role parsing, settings persistence (round-trip, corrupt
file fallback) and `reconcile_outputs` (keep, clear, restore, conflict, HFP→Stereo
remap), plus HFP error mapping. Run count is recorded in `docs/TESTING.md`.

Manual hardware scenarios and their honest status are tracked in `docs/TESTING.md`.

Toolchain note (this machine): MSVC toolchain `stable-x86_64-pc-windows-msvc`,
`CARGO_HOME=E:\cargo-home`; Visual Studio Build Tools, Windows SDK and VS package cache
were relocated to `E:` behind directory junctions (D-015).
