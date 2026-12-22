# DuoSound — Decision Log

Newest decisions are appended at the bottom. Every status claim carries an evidence label: `VERIFIED-HW`, `AUTOMATED`, `SIMULATED`, `UNVERIFIED`.

---

## D-001 — 2026-12-20 — Environment inspection before coding

- Target machine is Windows 11 Pro 23H2 build 22631.5624 (registry `ProductName` is the legacy "Windows 10 Pro"), ASUS VivoBook 15 X540UBR, i3-8130U, 8 GB RAM. `VERIFIED-HW`.
- Bluetooth radio is a Realtek Bluetooth Adapter on USB (`USB\VID_13D3&PID_3529\00E04C000001`), driver 1.9.1041.3002 (2021-11-01), service `BTHUSB`. `VERIFIED-HW`.
- No Bluetooth audio endpoint was active at inspection time; 18 Bluetooth render endpoints exist in `NotPresent` state (11 A2DP Stereo, 7 HFP Hands-Free). Only two non-Bluetooth endpoints were active: FxSound Speakers (virtual, ROOT) and Speakers (Realtek(R) Audio) (wired, HDAUDIO, default). `VERIFIED-HW`.
- Tooling: Rust/cargo 1.100.1 (GNU target), rustfmt and clippy installed, Node 20.19.0, npm 10.8.2, git 2.52, WebView2 159.0.4402.72, `winget` present. **MSVC C++ Build Tools are not installed** → Tauri 2 (Milestone 1+) cannot be built until they are installed. `VERIFIED-HW`.

## D-002 — 2026-12-20 — Spike toolchain and dependency versions

- The spike is a standalone Rust 2021 binary (`spike/`), outside Tauri, as required. `AUTOMATED`.
- Chosen crates: `wasapi 0.28.0` (which depends on `windows 0.62.2`), `windows 0.62.2` with matching features, `serde`, `serde_json`, `chrono`, `anyhow`, `ctrlc`. `windows` is pinned to 0.62.2 to avoid duplicate/mismatched Windows bindings with `wasapi`.
- The GNU Rust toolchain links only with a PATH shim (`C:\Users\Noraj\AppData\Local\Temp\opencode\dlltool-only` containing CodeBlocks MinGW `dlltool.exe` + `as.exe`) placed before the rustup self-contained dir and cargo bin. Plain CodeBlocks MinGW PATH breaks build scripts (`STATUS_ENTRYPOINT_NOT_FOUND`); `C:\MinGW\bin` `dlltool` fails with "Invalid bfd target". Documented in `README.md`; release binary is prebuilt so the user does not need the shim to run the gate. `VERIFIED-HW` (build and execution on this machine).
- No `clap` dependency; CLI parsing is hand-written to keep the throwaway spike small.

## D-003 — 2026-12-20 — Endpoint classification by properties only

- Bluetooth endpoints are classified from `PKEY_Device_EnumeratorName` (`BTHENUM` → classic Bluetooth / Stereo A2DP, `BTHHFENUM` → Hands-Free HFP, `BTHLE*` → BluetoothLe) plus the MMDevices container string service GUID (`0000110B` A2DP, `0000111E`/`111E` HFP). Device names are never used for classification. `VERIFIED-HW` (matches all 34 enumerated endpoints on this machine) and `AUTOMATED` (unit tests).
- Every Hands-Free endpoint carries a warning because opening it can force earbuds into low-quality call mode; the spike never opens capture/microphone endpoints.
- The all-`F` container GUID (`00000000-0000-0000-FFFF-FFFFFFFFFFFF`) is treated as a Windows sentinel and excluded from container grouping. On this machine A2DP and HFP endpoints of the same earbuds share a meaningful container ID (6 paired groups observed). `VERIFIED-HW`.
- The Bluetooth address embedded in the MMDevices container string is stored as a diagnostic hint only (to warn when both selected endpoints belong to the same physical device); it is not used for classification.

## D-004 — 2026-12-20 — Stream engine design

- Each output runs on its own thread with its own `CoInitializeEx`/`CoUninitialize`; main thread initializes COM once for enumeration/polling. `AUTOMATED` + `VERIFIED-HW` (smoke run).
- Shared-mode, event-driven (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`) streams, canonical 48 kHz stereo interleaved f32, `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`, default buffer request 100 ms (4800 frames at 48 kHz), prefill before start, MMCSS "Pro Audio" with graceful fallback.
- Counters: underruns (wake with padding == 0), event timeouts (100 ms wait timeout while running), write/wait errors, late events (>25 ms gap; warning only), coalesced wakeups (space ≥ half buffer), padding min/avg/max, max gap, WASAPI stream latency, device events from `IMMNotificationClient` plus 100 ms state polling.
- Stable is defined as: both streams started, 0 underruns, 0 event timeouts, 0 write/wait errors, no device loss. Late events are warnings to correlate with human observations, not automatic failure.
- Human-only questions are prompted interactively and recorded; `--auto` runs record audibility as `UNVERIFIED`.

## D-005 — 2026-12-20 — Milestone 0A automated validation (non-gate)

- Unit tests: 20 passed (`AUTOMATED`), covering tone generation/frequency/phase continuity, endpoint classification/state parsing/container sentinel, engine HRESULT formatting and padding atomics, report assessment rules (GO/CONDITIONAL/PIVOT/PENDING logic).
- `selftest` subcommand passed all 6 checks (`AUTOMATED`).
- Non-Bluetooth smoke run (`--a "FxSound Speakers" --b "Realtek(R) Audio" --seconds 20 --auto`): both streams ran simultaneously for 20.1 s; 0 underruns, 0 timeouts, 0 write/wait errors, 0 device events; MMCSS registered on both. `VERIFIED-HW` for tool-observed stream behavior; audibility `UNVERIFIED` (`--auto`). This does **not** satisfy the Milestone 0 gate (not Bluetooth) and is recorded only as engine validation.

## D-006 — 2026-12-20 — LE Audio assessment

- Microsoft documents (reviewed 2026-12-20) state LE Audio was introduced in Windows 11 22H2 (KB5026446) and requires an adapter-vendor ACX/VSAP streaming driver; Windows exposes no public API for apps to query LE Audio/Auracast capability. 24H2 adds LE Audio for assistive hearing devices; 2026 Insider builds add further LE Audio features.
- Local probes (`VERIFIED-HW`): only the legacy LE enumerator (`Microsoft.Bluetooth.Legacy.LEEnumerator.sys`) is present, no `LEAudio` registry key under `Bluetooth\Audio`, 0 active `BTHLE*` endpoints, adapter driver from 2021.
- **Decision:** LE Audio/Auracast is treated as unavailable on this hardware (`UNVERIFIED` conclusion, strong evidence); DuoSound v1 targets classic Bluetooth Stereo (A2DP) shared-mode endpoints. The engine remains endpoint-agnostic so LE Audio endpoints would work automatically if Windows exposed them. Revisit only with a newer adapter/driver/OS.

## D-007 — 2026-12-20 — Milestone 0 gate outcome: **PENDING — UNVERIFIED** (superseded by D-010)

- The two-Bluetooth experiment and the control experiment have **not run**: 0 active Bluetooth Stereo endpoints were available. `duosound-spike gate --auto` exited with code 2 and wrote `spike/reports/gate-blocked-20261220-181517.txt`.
- **Recorded outcome: PENDING — `UNVERIFIED`.** None of GO / CONDITIONAL GO / PIVOT is truthfully assignable without the hardware run. This is a deliberate refusal to infer a hardware result from compilation or from the non-Bluetooth smoke test.
- Gate criteria (to be applied when the user pastes back the interactive `gate` reports):
  - **GO** — two-Bluetooth run lasts ≥ 10 minutes, both streams start, 0 hard failures (underruns/timeouts/write/wait errors/device loss), human confirms both outputs audible simultaneously, no stutter or dropouts, and the control run is stable. Evidence: `VERIFIED-HW`.
  - **CONDITIONAL GO** — both outputs audible together with only occasional stutter/dropouts, uncertainty, or sync concerns, or stability holds only under specific settings/endpoints (buffer size, profiles, earbud models). Document exactly which conditions; evidence: `VERIFIED-HW` with limitations.
  - **PIVOT** — a stream is refused or ends early, hard failure counters are non-zero, or the human reports an output not audible or frequent/constant stutter or dropouts. Stop, document evidence, and propose alternatives (single Bluetooth + wired/USB, dedicated dual-headphone transmitter, LE Audio/Auracast on capable hardware, or a Voicemeeter-style virtual mixer).
- **Milestone 1 is not started.** Per the prompt, Milestones 1–9 proceed only after GO or CONDITIONAL GO.

## D-008 — 2026-12-20 — Milestone 0B deliverables and tool survey

- `docs/HARDWARE_COMPATIBILITY.md` written with adapter/driver, endpoint inventory, LE Audio status, blocked two-output/control results, limitations, existing-tool survey (Voicemeeter, Audio Router, Windows "Listen to this device", native Windows sharing) and recommended implementation approach.
- Existing tools reviewed from vendor/Microsoft/GitHub pages only (no hands-on test → their behavior on this laptop is `UNVERIFIED`). Differentiation: no virtual audio driver, no admin, no undocumented routing APIs, in-app per-app capture, per-listener gain/delay/drift control, Bluetooth-aware classification and HFP warnings, feedback/leakage protection, independent failure domains, honest evidence-labeled diagnostics.
- Spike modules (`endpoints.rs`, `env.rs`, `engine.rs`, `tone.rs`, `report.rs`) are kept free of CLI dependencies so they can be lifted into a reusable diagnostic module for the app.

## D-009 — 2026-12-20 — Open items / next actions

- **User:** connect two earbuds, confirm two active Bluetooth Stereo outputs, run `spike\target\release\duosound-spike.exe gate` interactively, paste back the summary and experiment reports. Then the gate outcome will be updated from PENDING to GO / CONDITIONAL GO / PIVOT.
- **Dev environment before Milestone 1:** install Visual Studio 2022 Build Tools (C++ workload) via `winget`; then verify current `tauri`, `windows`, `wasapi`, `rubato`, `ringbuf` versions and APIs.
- **Do not** open Bluetooth capture/microphone endpoints, use undocumented APIs, or claim audio works from compilation.

## D-010 — 2026-12-20 — Milestone 0 gate outcome: **CONDITIONAL GO** (supersedes D-007)

**Hardware run.** With two earbud sets connected and active as classic Bluetooth Stereo (A2DP, `BTHENUM`) outputs — `Headphones (soundcore R50i)` `[3]` (mix 48 kHz) and `Headphones (AirPods Pro)` `[22]` (mix 44.1 kHz) — the user ran the interactive gate twice on the same machine (Realtek Bluetooth Adapter, driver 1.9.1041.3002, Windows 11 23H2 build 22631.5624). All four runs are in `spike/reports/` (`VERIFIED-HW`):

- **Run 1 — two Bluetooth** (`spike-two_bluetooth-20261220-184615`): both streams started; 0 underruns / 0 event timeouts / 0 write or wait errors on both; at +30.91 s the AirPods Pro endpoint changed to `Unplugged` (`IMMNotificationClient` event +30.95 s, `device_lost`, stop `stream_ended_early`, 31.0 s of 600 s planned). Soundcore R50i kept rendering cleanly (30.76 s rendered, max gap 15 ms). Observer: both tones audible, simultaneous yes, no stutter, no dropouts, `in_sync`, profile unsure/unsure.
- **Run 2 — control** (`spike-control_bluetooth_plus_non_bluetooth-20261220-184817`): soundcore R50i + Realtek speakers, 47.5 s, `interrupted_by_user`; tool side clean (0 hard failures; 1 late event on A, 29 ms gap; A padding min 3840 frames); observer heard A yes but **B (speakers) no** → invalid control (likely speakers muted/volume), not a stream failure.
- **Run 3 — two Bluetooth** (`spike-two_bluetooth-20261220-185213`): both streams started; 52.1 s of 600 s planned, `interrupted_by_user`; **0 underruns, 0 event timeouts, 0 write/wait errors, 0 late events, 0 device events**; A rendered 52.13 s (max gap 20 ms, padding 4320 frames = 90 ms), B rendered 52.18 s (max gap 10 ms, padding 4286–4320 frames); MMCSS registered on both. Observer: both tones audible, simultaneous yes, **stutter A occasional, B none**, dropouts none/none, `in_sync`, profile unsure/unsure. Pre-fix tool suggested `CONDITIONAL GO`.
- **Run 4 — control** (`spike-control_bluetooth_plus_non_bluetooth-20261220-185309`): 0.6 s, `interrupted_by_user`; too short, invalid.
- **Phase 2 (same tone on both) never played in any run** (it starts at 300 s of a 600 s run). The pre-fix prompt nevertheless asked the phase-2 and sync questions and the observer answered them; those answers are not evidence for same-tone playback or in-phase sync.
- Post-run snapshot `endpoints-20261220-190218`: 33 render endpoints, 4 active (FxSound virtual, soundcore R50i BT Stereo, Realtek speakers wired default console/multimedia, AirPods Pro BT Stereo); 2 active BT Stereo, 0 active HFP, 0 active LE. During runs 1–2 the AirPods Pro Hands-Free endpoint was also active and was never opened.

**Recorded outcome: CONDITIONAL GO** (`VERIFIED-HW` for the observed runs, with explicit limits). Applied against the D-007 criteria:

- Not **GO**: no run reached the 600 s endurance requirement; phase 2 never ran; the observer reported occasional stutter on output A; the control run was not valid.
- Not **PIVOT**: no stream was refused; the only hard failure was a device-side `Unplugged` event on the AirPods Pro (run 1), not an underrun/timeout/refusal; run 3 ran 52.1 s with zero tool-observed failures and both outputs audible together; stutter was occasional, not frequent/constant; no output was reported inaudible in the two-Bluetooth runs.
- **CONDITIONAL GO conditions (exact):** Windows 11 23H2 build 22631.5624; onboard Realtek Bluetooth Adapter USB `VID_13D3&PID_3529`, driver 1.9.1041.3002; **classic Bluetooth Stereo (A2DP, `BTHENUM`) endpoints only**; tested pair soundcore R50i + AirPods Pro; shared-mode event-driven WASAPI, canonical 48 kHz stereo interleaved f32 with `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`, 100 ms buffer, MMCSS "Pro Audio", one COM MTA thread per output; earbuds kept awake/in range; HFP endpoints never opened. Proven continuous duration: 52.1 s.

**Remaining `UNVERIFIED` (to be closed with a full interactive `gate` run, ~20–25 min):** ≥ 10 min continuous two-Bluetooth playback; phase 2 same tone on both; relative sync in phase 2; valid control run with laptop speakers audible; AirPods Pro stability beyond 31–52 s (run 1 disconnected at 31 s; run 3 stayed connected for 52 s); profile shown in Windows Sound settings (observer unsure; property classification is Stereo A2DP). Exact command: `cd E:\projects\DuoSound\spike; .\target\release\duosound-spike.exe gate` (keep both earbuds awake; make sure speakers are audible for the control run). If the full run completes cleanly, upgrade to GO; if it shows frequent/constant stutter, dropouts or repeated disconnects, revise the outcome.

**Milestone 1 status:** allowed to start by the gate outcome (CONDITIONAL GO), but still blocked on this machine by missing **MSVC C++ Build Tools** (D-001, D-012).

## D-011 — 2026-12-20 — Spike reporting defects found by the real hardware run and fixed

The hardware run exposed defects in the pre-fix spike's reporting/assessment; all were fixed in `spike/src/{report,env,main}.rs` and the release binary was rebuilt (`VERIFIED-HW` via re-run of `list` and an interactive 4 s `run` check; `AUTOMATED` via tests):

1. **Contradictory headline.** The text report printed `Two independent playback streams ran simultaneously and stably: YES ...` even when hard failures/`device_lost` were recorded (run 1). Now `Result` is assembled separately from `Stability (tool-observed)` and `Audibility (human observer)`; with any hard failure the headline says `SIMULTANEOUS YES, NOT STABLE - ...` and never starts with `YES`; `device lost` is named in the failure breakdown.
2. **Duration/endurance ignored.** Assessment now records `planned_duration_met`, `endurance_10min_met` and `phase_2_played`, states in the claim/notes when the 600 s criterion is not met, and no longer suggests plain GO/CONDITIONAL GO/GO-style outcomes for a short run: a clean short run suggests `INCOMPLETE RUN - rerun for the full 10-minute gate`, and a short run with occasional stutter carries the endurance caveat in its CONDITIONAL GO reason.
3. **Phase-2 questions asked when phase 2 never played.** `collect_human_observations` now takes the run outcome; if phase 2 did not play it says so, skips the phase-2 same-tone and relative-sync questions (fields stay `None`), and the report marks them `(not asked: phase 2 did not play)`. `collected` requires the key audibility answers for the phases that actually played.
4. **Gate summary dumped all Bluetooth class nodes.** SetupAPI's Bluetooth class includes one node per paired-device service transport/enumerator (118 on this machine). `env.rs` now lists only radio adapters (`is_bt_radio_adapter`) and notes how many other class nodes were omitted. `list` re-run confirms one adapter (`Realtek Bluetooth Adapter`, service `BTHUSB`).
5. **Control-run audibility hint.** Before a control run the tool reminds the operator that output B is the non-Bluetooth endpoint and must be unmuted/audible.
6. Gate summary now shows the same three-part verdict (Result / Stability / Audibility), run duration, planned-duration and endurance flags, and phase-2 status for both experiments; two `useless format!` clippy warnings in `main.rs` were removed.
7. **Tests:** 5 new assessment tests added (short clean interrupted run → `INCOMPLETE RUN`; device lost → not stable and never `YES`; short run with occasional stutter → CONDITIONAL GO with 600 s caveat; short planned run → not a 10-minute GO; GO requires full 10 min and phase 2) → `cargo test`: **25 passed** (`AUTOMATED`); `selftest` 6/6 passed (`AUTOMATED`); `cargo fmt` applied; `cargo build --release` rebuilt `spike\target\release\duosound-spike.exe`.

## D-012 — 2026-12-20 — Open items / next actions (after CONDITIONAL GO)

- **User (closes remaining gate items):** run the full interactive `gate` (~20–25 min) with both earbuds active/awake as Stereo outputs and laptop speakers audible for the control; paste back `gate-summary-*.txt` and the two `spike-*.txt` reports. Outcome upgrades to GO only if the full 10-min run completes with phase 2, no stutter/dropouts, and a valid control.
- **Dev environment before Milestone 1:** install Visual Studio 2022 Build Tools with the C++ workload (`winget install Microsoft.VisualStudio.2022.BuildTools` or the VS Installer; needs elevation). Then verify current `tauri`, `windows`, `wasapi`, `rubato`, `ringbuf` versions/APIs and scaffold Tauri 2 + React + TS + Vite + Tailwind.
  - crates.io check 2026-12-20 (`cargo search`): `tauri` newest is `3.0.0-alpha.7` (pre-release — Milestone 1 requires Tauri 2, so pin `tauri = "2"` / `tauri-build = "2"` and let cargo resolve the latest 2.x stable); `windows` newest is `0.101.0`, but `wasapi 0.28.0` depends on `windows 0.62.2` (keep a single matching `windows` version, or check whether a newer `wasapi` exists at implementation time); `wasapi 0.28.0`; `rubato 5.1.1`; `ringbuf 0.6.0`; `tracing 0.1.45`; `tokio 1.54.2`. Local tooling unchanged: Node v20.19.0, npm 10.8.2, winget present, `cl`/`vswhere` absent, process not elevated (`admin = False`).
- **Still forbidden:** opening Bluetooth capture/microphone or HFP endpoints, undocumented APIs, mocked audio in production, or claiming audio works from compilation.

## D-013 — 2026-12-20 — Milestone 1 (Project Foundation) COMPLETED

**Toolchain unblocked (`VERIFIED-HW`).** Visual Studio 2022 Build Tools 17.14.47 installed via `winget` with the `Microsoft.VisualStudio.Workload.VCTools` workload. The VS/SDK installer exited mid-way after C: ran out of free space, but the core compiler/linker/Windows SDK landed: **MSVC 14.44.35207** (`cl.exe`/`link.exe`) and **Windows SDK 10.0.26100** (Lib + Include). Verified by building and running a `rustc` `hello` binary with the **MSVC** toolchain (`stable-x86_64-pc-windows-msvc`, rustc/cargo 1.100.1, already installed) and by the full Tauri release build. Side effects and workarounds: `rustfmt`/`clippy` were added to the MSVC toolchain; Cargo's registry cache was moved to `E:\cargo-home` (`CARGO_HOME`, registry 378 MB) because `C:` had ~0 GB free, and the VS package cache remains on C: (1.2 GB) — C: now has ~0.5 GB free. On a normal machine simply `winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"` suffices.

**Scaffold (`AUTOMATED` checks + `VERIFIED-HW` launch).** Created per the master prompt §7/§8:
- `src-tauri/` (Tauri 2.13.1, `tauri-build 2.8.1`): `main.rs`, `lib.rs` (builder, setup: logging init + `backend-ready` emit), `commands.rs` (`get_app_status`, `get_gate_summary`, `get_about_info`, `set_log_level`), `events.rs` (`BackendEvent` tagged union on channel `backend-event`), `state.rs` (`AppState`), `logging.rs` (`LogLevel` + `LogControl` via `EnvFilter` reload layer; non-blocking daily rolling file writer in `%LOCALAPPDATA%\com.duosound.app\logs`), `error.rs` (`AppError` → `{code,message}`), `gate.rs` (recorded Milestone 0 summary mirroring D-010), `tauri.conf.json` (CSP set, NSIS bundle), `capabilities/default.json` (`core:default` only), generated icons.
- `src/` (React 19.3.1, TS 5.9.3, Vite 8.4.4, Tailwind 4.3.5, Lucide): `types/{commands,events,navigation}`, `services/backend.ts` (typed `invoke` wrappers, `BackendError`, Tauri-runtime guard), hooks `useAppStatus`/`useBackendEvents`, `context/ErrorContext` (global notices + `unhandledrejection`/`error` listeners), components (Badge, Button, Card, EvidenceBadge, ErrorBanner, ErrorBoundary, LoadingState, PageHeader, StatusRow), and five screens (Dashboard, Audio Devices, Audio Sharing, Settings, About). Audio-engine-related UI is explicitly informational and labelled `UNVERIFIED`/“Not implemented yet”; no placeholder controls.

**Checks:**
- `cargo test` — 10/10 passed (`AUTOMATED`): error serialization, log-level parse/filter, event tag+payload shapes, gate summary content and camelCase serialization.
- `cargo clippy --all-targets -- -D warnings` — clean; `cargo fmt` applied; `tsc --noEmit` + `vite build` pass.
- `npm run tauri build` — release `duosound.exe` (9.9 MB) + `DuoSound_0.1.0_x64-setup.exe` NSIS installer (2.2 MB).
- **Launch verified in release and dev modes (`VERIFIED-HW`)** using WebView2 remote debugging (`--remote-debugging-port=9222`): window opens titled “DuoSound”; the Dashboard DOM renders the sidebar, gate badge (`CONDITIONAL GO` + `VERIFIED-HW`), “Backend connected” and the full gate summary card — proof that `get_app_status`/`get_gate_summary` round-tripped from the WebView to Rust and back. `set_log_level` end-to-end: `info → debug → info` applied live (log file shows “log level changed previous=info current=debug”), and an invalid level was rejected with `{ code: "invalid_log_level", message: "invalid log level 'verbose' …" }`.
- **Defect found and fixed during dev verification:** in dev mode Tauri injects `__TAURI_INTERNALS__` slightly after the first page scripts run, so the very first command could fail with a transient `not_in_tauri` race and leave the UI stuck on “Backend unavailable” (the `backend-ready` event had already fired). Fix: `useAppStatus` now auto-retries the first load up to 8 times at 300 ms; re-verified — dev mode boots straight to “Backend connected”.

**Gate outcome unchanged: CONDITIONAL GO** (`VERIFIED-HW`, limited). Nothing in Milestone 1 added audio capability; the ≥ 10 min / phase 2 / valid control gate items remain `UNVERIFIED` and are still closed by the full interactive `duosound-spike gate` run.

## D-014 — 2026-12-20 — Next actions (after Milestone 1)

- **Full interactive gate rerun (user):** `cd E:\projects\DuoSound\spike; .\target\release\duosound-spike.exe gate` (~20–25 min, both earbuds active/awake as Stereo A2DP outputs, laptop speakers audible for the control). If clean, upgrade CONDITIONAL GO → GO in `docs/DECISION_LOG.md`, `docs/HARDWARE_COMPATIBILITY.md`, `src-tauri/src/gate.rs` and `src/data/milestones.ts`.
- **Milestone 2 (next):** audio device management — reuse `spike/src/{endpoints,env}.rs`; `IMMNotificationClient` + typed `devices-changed` events; live device list on the Audio Devices screen with HFP warnings. Build with the MSVC toolchain; keep `set_log_level`-style validation-in-Rust for every new command.
- **Housekeeping:** consider reclaiming ~2 GB on C: (the 1.2 GB VS package cache and two 1 GB hidden `C:\rtr*.tmp` files exist; deleting them was deferred as they are not DuoSound artifacts). C: had ~0.5 GB free, which was below comfort; future builds keep `CARGO_HOME` and `src-tauri/target` on E:.

## D-015 — 2026-12-21 — Visual Studio + Windows SDK relocated to E: via junctions (no uninstall)

**Why.** After Milestone 1, `C:` had ~0.2 GB free — Visual Studio Build Tools (3.1 GB), the Windows SDK (1.7 GB) and the VS package cache (1.2 GB) sat on the nearly-full system drive. Moving the install instead of re-installing to `E:` was requested and preserves the installer's own registry state (no re-download/re-configuration, no new UAC license flow, `vswhere` install path unchanged).

**What was done (`VERIFIED-HW`).**
1. Verified the trees are quiescent (`vctip` stopped, no `setup`/`winsdk`/`devenv` processes).
2. Copied to `E:` and byte-verified (files and total bytes identical, robocopy 0 failures):
   - `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools` → `E:\VS\2022\BuildTools` (12,236 files, 3.08 GB)
   - `C:\Program Files (x86)\Windows Kits\10` → `E:\WinKits\10` (9,372 files, 1.68 GB)
   - `C:\ProgramData\Microsoft\VisualStudio\Packages` → `E:\VS\Packages` (1.23 GB; one harmless dest-only stale bootstrapper JSON that Windows had already removed from source)
3. One elevated PowerShell step (UAC accepted) deleted the originals and created **directory junctions** (not symlinks) at the original paths:
   - `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools` → `E:\VS\2022\BuildTools`
   - `C:\Program Files (x86)\Windows Kits\10` → `E:\WinKits\10`
   - `C:\ProgramData\Microsoft\VisualStudio\Packages` → `E:\VS\Packages`

**Result.** Everything that referenced the original paths — `vswhere`, MSVC detection, Windows SDK resolution — keeps working because the paths still exist. Verified after the move:
- `rustc +stable-x86_64-pc-windows-msvc` compiled and linked a test program (exercises `link.exe` + SDK libs through the junctions).
- `cl.exe` compiled/ran a native C++ test through `vcvars64.bat`.
- `cargo check` on `src-tauri` (full Tauri dependency tree) passed.
- `npm run tauri build` produced the release `duosound.exe` and the NSIS installer after the move.
- `C:` free space went from ~0.2 GB to **~6.9 GB**.

**To undo.** Delete the three junctions (`Remove-Item` on a junction removes only the link), then `Move-Item` the `E:\VS\...`/`E:\WinKits\10` trees back to the original paths (or re-run the VS Installer "Repair" pointing at the locations of its choice). Because the bytes live on `E:`, VS updates/repairs still operate; the known trade-off is that the VS Installer's "modify/repair" flows run through the reparse points, which is the standard community approach for relocating VS on a full system drive.

## D-016 - 2026-12-21 - Milestones 2–8 implemented; Milestone 9 packaging in progress

**Scope delivered (code + automated tests `AUTOMATED`; live app verified over CDP `VERIFIED-HW` for plumbing only).**

- **Milestone 2 — Audio device management.** `audio/device_manager.rs` (dedicated MTA thread, `IMMDeviceEnumerator`, `IMMNotificationClient`, debounced 250 ms re-enumeration, 8 s refresh timeout), `audio/devices.rs` (typed endpoint model, defaults, container grouping, `validate_selection`), `bluetooth/devices.rs` (bus/profile classification from enumerator/service GUID properties only, never names). Commands `get_audio_devices`, `refresh_audio_devices`, `set_output_selection`; events `devices-changed`, `output-selection-changed`; live Audio Devices screen. Verified on this machine: 33 endpoints (all states), 4 active (2 Bluetooth Stereo, 2 non-Bluetooth), same-endpoint / missing / unplugged selections rejected with structured errors, valid pair persisted and restored after restart.
- **Milestones 3, 4, 6 — Single and dual output engine, controls, sync.** One independent shared-mode event-driven WASAPI render thread per output (`audio/output.rs`) with per-thread MTA init, MMCSS "Pro Audio", canonical 48 kHz stereo f32 requested with `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`, 100 ms buffer, lock-free SPSC ring (`audio/ring.rs`, 96 000 frames), delay line (`audio/delay.rs`, 0–500 ms), bounded drift resampler (`audio/synchronizer.rs`, ±500 ppm, 3 ms dead band, 50 ms target, 80 ms high-water drop), click-free gain ramp (`audio/gain.rs`), sine/click generators (`audio/tone.rs`), atomics-only counters, per-thread failure domain emitting `output-failed`. Commands `start_test_tone`, `stop_test_tone`, `set_output_volume`, `set_output_mute`, `set_output_delay`, `set_master_volume`, `get_audio_status`, `get_audio_diagnostics`; coordinator emits `audio-stats` ~30/s. Settings persisted in `audio-settings.json`. Verified via CDP: both real earbuds opened as streams, 0 underruns, frames rendered, peaks moved, controls validated and persisted. **Nobody listened: audible output and sync remain `UNVERIFIED`.**
- **Milestone 5 — Capture and routing.** `audio/capture.rs`: process loopback via `ActivateAudioInterfaceAsync` / `new_application_loopback_client(pid, true)` (primary) and system loopback on the default render endpoint; `audio/sources.rs` lists the system source and processes owning render sessions with top-level process resolution (`audio/process_info.rs`), feedback guard enforced before start and re-checked while running (self tree, processes rendering to A/B, default-endpoint-is-output for system loopback), leakage warnings, DRM-silence note. No Bluetooth capture/microphone endpoint is ever opened. Verified via CDP: self-capture refused with `feedback_guard`; chrome.exe process-loopback session started, captured packets and rendered; stopped cleanly. **Shared audio content `UNVERIFIED` by ear.**
- **Milestone 7 — UI, tray, persistence.** Live Dashboard, Audio Devices, Audio Sharing and Settings pages; About updated; typed events; system tray (`tray.rs`: Open DuoSound, Start sharing using last source, Stop sharing, Exit; left click reopens); start with Windows via HKCU Run `"<exe>" --minimized`; start minimized; automatic reconnection via `reconcile_outputs` (pure, tested) and a device-change hook; fixed dark theme stated honestly (no fake switch); log level applied live. Screenshots of all four live screens captured during CDP verification. All settings commands and registry write/remove verified; start-minimized defect found and fixed (`visible: false` in window config + show from `setup`).
- **Milestone 8 — Tests and docs.** `cargo test`: **82 passed, 0 failed** (`AUTOMATED`), covering errors, logging, events, gate summary, Bluetooth property classification, selection validation, format, ring, gain, delay, tone/click, drift controller/resampler, process tree, feedback guard, engine role parsing/idle status, settings persistence and reconcile logic. `docs/TESTING.md` created with automated inventory and the 19-scenario manual hardware matrix (H-01…H-19), all honestly left `UNVERIFIED` where no human has performed them; the ≥ 2 h soak test has not been run.

**Defects found during live verification and fixed:** (1) start-minimized still showed the window (fixed as above, re-verified with `EnumWindows`: hidden `Tauri Window` when `--minimized` and preference on; visible otherwise); (2) process-loopback `bufferFrames` could report an implausible driver value (now only `1..=96000` frames published); (3) `About` doc links now include `docs/TESTING.md`; (4) `AppStatus` milestone text updated.

**Milestone 9 — Packaging.** Release `duosound.exe` rebuilt with tray feature; full `npx tauri build` re-run to regenerate the NSIS installer from the final binary. Not yet done: clean-machine installer run, code-signing/SmartScreen note. Installer is unsigned (no certificate available).

**Gate unchanged: CONDITIONAL GO (`VERIFIED-HW`, limited).** The full ≥ 10-minute interactive `duosound-spike gate` run with phase 2 and a valid control remains `UNVERIFIED` and is still the only way to upgrade the gate to GO.

## D-017 - 2026-12-22 - Earbud-only playback fix: single output, HFP rejection, lower latency, leak muting

**Trigger (user report, `UNVERIFIED` reproduction).** With Bluetooth earbuds the user heard a large delay, poor sound quality, and the device speakers still sounding. No Bluetooth earbuds were connected to the development machine during this session, so the report could not be reproduced live and the audible outcome of this change remains `UNVERIFIED` until the user listens with real earbuds.

**Root causes identified in code (inspection).**

1. The output selection required **two** outputs (`OutputSelection::is_complete`, UI gating, engine `prepare_selection`). Using earbuds therefore meant pairing them with the laptop speakers, so DuoSound rendered to both by design.
2. Bluetooth **Hands-Free (HFP)** endpoints were allowed in a selection with only a warning. Opening HFP switches earbuds into call mode (mono, low quality, extra transport delay).
3. The software path added unnecessary delay: fixed 100 ms shared buffers (`DEFAULT_BUFFER_MS` / `CAPTURE_BUFFER_MS`), 50 ms drift ring target, 80 ms high-water mark.
4. `audio/sources.rs` did not emit the spec §6.3 leakage warnings when the source also played on non-selected outputs (e.g. PC speakers while the default output was not selected).

**Decisions.**

- **One output is a complete selection.** `OutputSelection::has_any()` replaces `is_complete()`; `start_test_tone` / `start_sharing` open only the selected slots; `AudioStatus.outputs` lists only selected slots; frontend Dashboard / Audio Devices / Audio Sharing gates and copy accept one output (`"both"` now means all selected outputs). Existing two-output behaviour is unchanged.
- **HFP is never opened.** `validate_selection` returns `SelectionError::HandsFree` mapped to `AppError::HandsFreeNotSupported` (`hands_free_not_supported`) for any selected HFP endpoint; UI disables HFP options/buttons and explains why. `reconcile_outputs` remaps stored/preferred HFP IDs to the active Stereo (A2DP) endpoint in the same meaningful container via `devices::stereo_equivalent` (tested `AUTOMATED`), dropping the selection if no Stereo twin is active rather than opening HFP.
- **Device-period shared buffers and a tighter ring.** `format::shared_buffer_hns` asks `IAudioClient::GetDevicePeriod` and uses the default period clamped to 1–50 ms (fallback 10 ms) for render and capture streams, instead of a fixed 100 ms. `DRIFT_TARGET_MS = 30`, `HIGH_WATER_MS = 50`, `LOW_WATER_MS = 12` (was 50 / 80 / 12). `CAPTURE_WAIT` timeout and ring capacity are unchanged; render threads still declare failure after 30 x 100 ms event timeouts, capture after 50 x 100 ms.
- **Real leakage warnings (spec §6.3).** The system source carries `system_leakage_warning(default_name)` when its default output is not selected; process sources carry `process_leakage_warning(names)` listing active sessions on non-selected endpoints. Both name the leaking device and the documented fixes (mute it, per-app output in Windows Settings > System > Sound > Volume mixer, or the new setting below). A Bluetooth + non-Bluetooth pair also warns about dual playback.
- **Leak muting (new `audio/leak.rs`, default on, opt-out).** When sharing starts, non-selected endpoints that would keep playing the shared source (system loopback: the default output; process loopback: active non-selected endpoints with sessions from the captured process tree) are muted with the documented `IAudioEndpointVolume::GetMute` / `SetMute(true)` and unmuted (`SetMute(false)`) when the session stops, ends or is torn down by a failure path (`LeakGuard`, idempotent, also on `Drop`). Endpoints already muted by the user are not recorded or changed. Muted IDs are written to `<app config>/leak-mutes.json`; the next start unmutes leftovers (`recover_from_record`) and keeps failed entries for retry. Setting `muteLeakingOutputs` (default `true`) lives in `app-settings.json` and `audio-settings.json`, toggled on Settings via new command `set_mute_leaking_outputs` (registered in `lib.rs`). No undocumented API is used; the endpoint mute is the documented Windows endpoint mute, not per-app rerouting. Status exposes `muteLeakingOutputs` and `leakMutedEndpoints`.
- **Evidence for the mute mechanism (`VERIFIED-HW`, system loopback only).** A temporary probe example (compiled/run and then deleted before delivery) on the default endpoint `Speakers (Realtek(R) Audio)` rendered a 440 Hz tone and captured system loopback in shared mode. Results: original endpoint mute `false`; unmuted captured 38 400 frames peak 0.39634; after `SetMute(true)` captured 38 400 frames peak 0.46313 (loopback continues non-silent); after restoring the original `false`, captured 24 000 frames peak 0.44748; final state confirmed by a second run with the same restore. Process loopback under endpoint mute and other drivers/endpoints remain `UNVERIFIED`.

**Verification performed (`AUTOMATED`).** `cargo fmt`; `cargo clippy --all-targets -- -D warnings`; `cargo check --all-targets`; `cargo test` -> **97 passed, 0 failed** (includes HFP rejection, single-output selection, HFP-to-Stereo remap, buffer-period helper, leakage-warning text, leak record helpers, single-output idle status); `npx tsc --noEmit`; `npm run build`; release `npx tauri build`. Compilation and automated tests are not audio evidence.

**Not verified / limits.** No Bluetooth earbuds were connected: audible playback, ear-to-ear sync, real latency improvement and speaker silence with real earbuds are `UNVERIFIED` and must be checked by the user. Process-loopback capture while its endpoint is muted is `UNVERIFIED` on hardware. Endpoint mute silences *all* audio on that non-selected endpoint for the session (including unrelated apps there) and is restored afterwards; it applies only to endpoints that the current source actually leaks into. The Milestone 0 gate stays `CONDITIONAL GO` until the full interactive `spike` `gate` run completes (>= 10 min, phase 2, valid control), which is still `UNVERIFIED`. The temporary `src-tauri/examples/loopback_mute_probe.rs` was deleted.

## D-018 - 2026-12-23 - Native-rate quality path and lower software latency

**Trigger (user report, `UNVERIFIED` reproduction).** The user still perceives some delay and says sound through DuoSound is worse than a normal Bluetooth connection. Goal stated: best quality with as close to zero delay as possible to both earbuds. No Bluetooth earbuds were connected to the development machine during this session, so the audible result remains `UNVERIFIED`.

**Root cause found in code (inspection).** The whole pipeline was locked to canonical 48 kHz: loopback capture requested 48 kHz (`autoconvert: true`) and every output also requested 48 kHz. For a 44.1 kHz earbud (AirPods Pro) on a 44.1 kHz source, Windows resampled **twice** (source → 48 kHz on capture, then 48 kHz → 44.1 kHz on render) plus the A2DP encode. A direct Bluetooth connection resamples zero times, which explains the audible quality gap. The standing software delay was also 30 ms of ring buffer plus a 12 ms low-water mark.

**Decisions.**

- **The session runs at the loopback source's native mix rate.** `audio/capture.rs` reads `IAudioClient::GetMixFormat` and builds the capture request at that rate when it is usable (`format::pick_session_rate`, 8–192 kHz, fallback 48 kHz). The chosen rate is published on `CaptureShared` before the stream starts.
- **Outputs open at the session rate.** The engine passes the session rate to each output (`OutputMeta.session_rate`); the render streams request stereo `f32` at that rate with `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`. An endpoint whose own mix rate matches the session (typical A2DP: 44.1 or 48 kHz) needs **no rate conversion at all**; an endpoint with a different mix rate is converted by Windows once at the last hop. The old double resample is gone. Tone/click sources stay at 48 kHz.
- **Rate-aware timing everywhere.** `ms_to_frames_at` / `frames_to_ms_at` convert at the session rate; `DriftController::new(target_ms, rate)` sizes its occupancy thresholds (target/high-water/low-water/dead band) in session-rate frames; diagnostics counters (seconds rendered/captured, ring occupancy ms, buffer ms, `requestedFormat`) report session-rate values. `CaptureStatus` and `OutputStatus` now expose `sampleRate` / a rate-specific `requestedFormat`.
- **Tighter software latency.** `DRIFT_TARGET_MS` 30 → **18 ms** (about two capture periods), synchronizer high-water 50 → **36 ms**, low-water 12 → **6 ms**, dead band and ±500 ppm bound unchanged. `shared_buffer_hns` (device-period buffer, 1–50 ms, 10 ms fallback) is unchanged. Render threads still declare failure after 30 x 100 ms of timeouts, capture after 50 x 100 ms.
- **Honest limits (unchanged by code):** Bluetooth A2DP itself adds roughly 100-250 ms (codec framing + link buffering + earbud buffer) that no Windows application by documented APIs can remove, and Windows controls the A2DP codec (SBC/AAC) quality - DuoSound cannot raise it above what a normal Bluetooth connection gets. What DuoSound can and now does control is (a) not adding its own sample-rate conversions and (b) adding only ~18 ms of its own buffer.

**Verification performed (`AUTOMATED`).** `cargo fmt`; `cargo clippy --all-targets -- -D warnings` clean; `cargo check --all-targets` clean; `cargo test` -> **102 passed, 0 failed** (new: `pick_session_rate` native-keep and fallback cases, parametric ms/frames conversions + `format_desc`, capture `session_desired_waveformat` at 44.1 kHz and canonical default, `CaptureStatus.sampleRate` reflection, drift thresholds scaling with the session rate); `npx tsc --noEmit`; `npm run build`. Compilation and automated tests are not audio evidence.

**Not verified / limits.** No Bluetooth earbuds were connected: audible quality, real latency, underrun behaviour at the tighter 18 ms target and matched/zero-conversion rendering on real A2DP hardware are `UNVERIFIED` and must be checked by ear on the user's machine. Tighter buffers increase underrun risk on slow links; if stutter appears, the constants are the first thing to relax (see `DRIFT_TARGET_MS`, `HIGH_WATER_MS`, `LOW_WATER_MS`). The Milestone 0 gate remains `CONDITIONAL GO` until the full interactive `spike` `gate` run completes (>= 10 min, phase 2, valid control) - still `UNVERIFIED`.
