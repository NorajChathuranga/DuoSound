# DuoSound Feasibility Spike (Milestone 0A)

Throwaway standalone Rust CLI (no Tauri, no UI) that answers one question on the target PC:

> Can Windows run two independent shared-mode, event-driven WASAPI render streams on two chosen output endpoints simultaneously and stably for at least 10 minutes — in particular, on two Bluetooth earbuds at once?

## Quick start (prebuilt binary)

```powershell
cd E:\projects\DuoSound\spike
.\target\release\duosound-spike.exe list
.\target\release\duosound-spike.exe gate
```

`gate` auto-picks two active Bluetooth Stereo (A2DP) endpoints and a non-Bluetooth endpoint for the control run. If it picks the wrong devices, use `--a`, `--b`, `--control-b` with an index from `list`, a full endpoint ID, or a unique name substring.

The gate is **interactive**: after each run the tool asks what you actually heard (audible on each output, audible together, stutter, dropouts, relative sync, observed profile). Answer honestly; `--auto` skips the prompts and marks audibility `UNVERIFIED`.

Reports are written to `reports/`:

- `endpoints-<timestamp>.txt` / `.json` — `list` snapshot (environment, adapter/driver, LE probe, all render endpoints)
- `gate-summary-<timestamp>.txt` — **paste this back**
- `spike-two_bluetooth-<timestamp>.txt` / `.json` — two-Bluetooth experiment
- `spike-control_bluetooth_plus_non_bluetooth-<timestamp>.txt` / `.json` — control experiment
- `gate-blocked-<timestamp>.txt` — written instead if fewer than two active Bluetooth Stereo endpoints exist (exit code 2)

## Commands

```text
duosound-spike list [--report-dir <dir>]
duosound-spike run --a <sel> --b <sel> [--minutes M | --seconds S]
                   [--tone-a Hz] [--tone-b Hz] [--same-tone-after S]
                   [--buffer-ms MS] [--auto] [--report-dir <dir>] [--label text]
duosound-spike gate [--a <sel> --b <sel>] [--control-b <sel>]
                    [--minutes M | --seconds S] [--control-minutes M | --control-seconds S]
                    [--tone-a Hz] [--tone-b Hz] [--buffer-ms MS] [--auto]
                    [--report-dir <dir>] [--label text]
duosound-spike selftest
```

Defaults: 10 minutes, 440 Hz on A, 660 Hz on B for the first half, then 440 Hz on both; 100 ms shared-mode buffer; reports in `spike/reports`.

## What the tool does

- **Environment probe:** OS version/build, CPU/RAM, Bluetooth radio adapters via SetupAPI with driver version/date/provider from the registry (other Bluetooth-class nodes such as per-device service transports and enumerators are counted and omitted), WinRT `BluetoothAdapter` capabilities, LE Audio indicators (`BthLEEnum` image path, Bluetooth audio profile registry keys, active `BTHLE*` endpoints).
- **Endpoint enumeration:** raw `IMMDeviceEnumerator` over all states; friendly name, device description, adapter name, ID, state, enumerator (`PKEY_Device_EnumeratorName`), form factor, container ID, base container ID, default flags for console/multimedia/communications, MMDevices container string (diagnostic Bluetooth address hint). Classification uses properties only, never names: `BTHENUM` → Bluetooth Stereo (A2DP), `BTHHFENUM` → Bluetooth Hands-Free (HFP, with warning), `BTHLE*` → BluetoothLe, `USB` → Usb, `HDAUDIO`/`INTELAUDIO`/`PCI` → Wired, `ROOT`/`SWD` → Virtual. The all-`F` container GUID is ignored for grouping.
- **Two-stream engine:** one thread per output, each with its own COM MTA apartment; opens the endpoint by ID; shared mode, event-driven (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`), canonical 48 kHz stereo interleaved f32 with `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`; prefill then start; MMCSS "Pro Audio" (failure recorded, not fatal); preallocated buffer; no allocation/locks/blocking in the render loop; phase-continuous tone with fade-in and click-free frequency change.
- **Counters per stream:** underruns (padding == 0 at wake), event timeouts (100 ms wait timeout), write/wait errors, late events (>25 ms gap, warning), coalesced wakeups, empty events, padding min/avg/max, max gap, WASAPI stream latency, frames written, mix format, MMCSS status, device lost, last HRESULT.
- **Device events:** `IMMNotificationClient` callbacks plus 100 ms state polling of the two target endpoints, with timeline.
- **Human prompts:** asked interactively after the run; phase-2 (same tone) and relative-sync questions are asked only when phase 2 actually played (it starts at half of the planned duration). If the run ended early, those questions are skipped and recorded as not asked.
- **Assessment:** separates `Result` (simultaneous playback), `Stability (tool-observed)` and `Audibility (human observer)`; `VERIFIED-HW` only when the observer confirmed audibility (otherwise `UNVERIFIED`); reports `planned_duration_met`, `endurance_10min_met` (≥ 600 s) and `phase_2_played`. A short run never suggests plain GO: clean-but-short → `INCOMPLETE RUN - rerun for the full 10-minute gate`; short with occasional stutter → `CONDITIONAL GO (suggested)` with the 600 s caveat; hard failures/device loss → `NOT STABLE` and never a `YES` headline; frequent/constant stutter or an inaudible output → `PIVOT (suggested)`. Never treats compilation or stream start as proof of audible output.

## Reuse as a diagnostic module

The modules are independent of the CLI (`main.rs` only parses arguments and calls them):

| Module | Responsibility |
| --- | --- |
| `src/endpoints.rs` | MMDevice render enumeration in all states, property reads, bus/profile classification, container grouping, selector resolution |
| `src/env.rs` | OS, SetupAPI Bluetooth adapter + registry driver info, WinRT adapter probe, LE Audio probe |
| `src/engine.rs` | Per-output WASAPI shared event-driven render worker, `StreamShared` atomics, stats, device monitor, `run_two_streams` orchestration |
| `src/tone.rs` | Canonical format constants, phase-continuous stereo f32 tone generator |
| `src/report.rs` | Report structs, human-observation prompts, assessment rules, JSON + text rendering |

For the app these can become a `duosound-diag`/`duosound-core::diag` module; the CLI stays as a standalone diagnostic binary.

## Tests

## Tests

- `cargo test` — 25 unit tests: tone generation, phase continuity, frequency validation, bus/profile classification, state masking, container sentinel, report assessment rules (including short-run/endurance, device-loss and phase-2 cases), engine HRESULT formatting and padding atomics (`AUTOMATED`).
- `duosound-spike.exe selftest` — 6 checks with no audio hardware (`AUTOMATED`).
- Non-Bluetooth smoke run (`--a "FxSound Speakers" --b "Realtek(R) Audio" --seconds 20 --auto`): two streams for 20.1 s, 0 underruns/timeouts/errors, 0 device events (`VERIFIED-HW` tool-observed; audibility `UNVERIFIED`). This is not the Bluetooth gate.
- Two-earbud hardware runs (2026-12-20, soundcore R50i + AirPods Pro, pre-fix binary): 31.0 s (AirPods Pro `Unplugged` at 30.9 s → `device_lost`) and 52.1 s (0 underruns/timeouts/errors/late events/device events, both tones audible together, occasional stutter on soundcore R50i) — `VERIFIED-HW`; see `reports/` and `docs/HARDWARE_COMPATIBILITY.md` §6. Phase 2 and ≥ 10 minutes remain `UNVERIFIED` until a full `gate` run completes.

## Hardware gate status

Gate outcome recorded in `docs/DECISION_LOG.md` D-010: **CONDITIONAL GO**. To close the remaining items (≥ 10 min, phase 2 same-tone, phase-2 sync, valid control with speakers audible), run `.\target\release\duosound-spike.exe gate` interactively with both earbuds awake as Stereo outputs and the laptop speakers unmuted for the control run.

## Building

See the root `README.md` for the GNU toolchain PATH shim needed to build. The release binary at `target\release\duosound-spike.exe` is prebuilt. Since 2026-12-20 the MSVC toolchain (`cargo +stable-x86_64-pc-windows-msvc` in `spike/`, no shim) also builds the spike, now that Visual Studio Build Tools are installed.
