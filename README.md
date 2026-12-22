# DuoSound

DuoSound is a Windows 11 desktop app that plays one audio source to **one or two listeners at the same time** (for example, Bluetooth earbuds only on a single output, or two sets of Bluetooth earbuds on two outputs), with per-listener volume, mute, delay/sync control and independent device-drop handling. The stack is Rust + Tauri 2 + React/TypeScript with WASAPI (documented public APIs only).

> **Current state (2026-12-23): Milestone 0 — gate outcome CONDITIONAL GO (`VERIFIED-HW`, limited); Milestones 1–7 implemented; Milestone 8 automated tests + manual test matrix written; Milestone 9 in progress.**
> - The feasibility spike (`spike/`) proved two simultaneous shared-mode WASAPI streams on two earbuds (soundcore R50i + AirPods Pro) for 52.1 s with 0 tool-observed failures and both tones audible together (`VERIFIED-HW`), with occasional stutter on one earbud. A full 10-minute run (phase 2 same-tone + valid control) is still `UNVERIFIED`.
> - The Tauri 2 app contains the real audio engine: live render-endpoint management, a shared-mode WASAPI engine (one or two independent outputs, test tone and click track), process/system loopback sharing with a hard feedback guard, per-output volume/mute/delay, bounded drift correction, live ~30/s statistics, system tray, persisted settings and the full UI. **2026-12-22 fix (D-017):** one selected output is a complete selection (earbuds only → only earbuds play), Bluetooth Hands-Free (HFP) endpoints are rejected and remapped to Stereo (A2DP), buffers use the device period (≤ 50 ms), leakage warnings name any non-selected output still playing the source, and "Mute other outputs while sharing" (default on) mutes leaking non-selected endpoints for the session and restores them on stop/crash recovery.
> - **2026-12-23 quality/latency pass (D-018):** sharing sessions run at the loopback source's **native sample rate** (default 44.1 kHz sources reach 44.1 kHz earbuds with no rate conversion at all — the old double resample is gone), the software latency target dropped from 30 ms to **18 ms** (high-water 36 ms, low-water 6 ms), and matched output rates are reported honestly. The remaining delay on Bluetooth comes from the A2DP transport itself (~100–250 ms) and the earbuds' internal buffer, which no Windows application can remove; codec quality is set by Windows, identical to a normal Bluetooth connection.
> - **Audio playback and capture through the Tauri app have not yet been confirmed by ear — they are labelled `UNVERIFIED` in the app and docs until a human listens.** Compilation and automated tests are never treated as evidence that audio works.

## Read these first

- [`docs/TESTING.md`](docs/TESTING.md) — automated test results, the manual hardware scenario matrix (H-01…H-21, honestly marked) and how to reproduce.
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — full implemented architecture: commands, events, device manager, audio engine, capture, feedback guard, leak muting, UI, tray, persistence, logging and security.
- [`docs/DEVELOPMENT_ROADMAP.md`](docs/DEVELOPMENT_ROADMAP.md) — milestone-by-milestone status and next steps.
- [`docs/HARDWARE_COMPATIBILITY.md`](docs/HARDWARE_COMPATIBILITY.md) — test machine, Bluetooth adapter/driver, endpoint inventory, LE Audio status, two-output and control results, limitations, tool survey, recommended approach.
- [`docs/DECISION_LOG.md`](docs/DECISION_LOG.md) — decisions, gate outcome, implementation decisions (D-010…D-017).
- [`spike/README.md`](spike/README.md) — the feasibility CLI and its reusable diagnostic modules.

## Evidence labels

Every status claim is labelled: `VERIFIED-HW` (observed on this physical machine), `AUTOMATED` (tests without hardware), `SIMULATED` (fake/loopback devices), `UNVERIFIED` (not tested or only compiled). Compilation is never evidence that audio works.

## What the app does

| Screen | Function |
| --- | --- |
| **Dashboard** | Live audio session (start/stop test tone on all selected outputs or A/B, frequency 20–20000 Hz, click track, start sharing last source, stop sharing), listener output cards for the selected outputs with live peak meters and status, muted-while-sharing list, Milestone 0 gate card, backend/logging info, milestone roadmap. |
| **Audio Devices** | Live Windows render endpoint list (all states), defaults (Console/Multimedia/Communications), counts, bus/profile classification from device properties, container grouping, HFP/low-quality warnings; choose one or two outputs (A required, B optional; validated in Rust: active, HFP rejected, B distinct on a different physical device). |
| **Audio Sharing** | Pick a shareable source (system default output or an application with an active audio session) with feedback-guard verdicts and leakage warnings; Start/Stop sharing; per-listener volume, mute, delay (0–500 ms) and master volume for the selected outputs; live peak activity meters (~30/s); muted-for-session endpoints; software diagnostics counters. |
| **Settings** | Launch with Windows (per-user HKCU Run entry), start minimized to tray, automatic device reconnection, mute other outputs while sharing (`muteLeakingOutputs`), preferred outputs/last source, audio-control summary, fixed dark theme, log level (applied live). |
| **About** | Versions, platform, log location, evidence-label legend, documentation paths. |
| **System tray** | Open DuoSound, Start sharing (last source), Stop sharing, Exit; left-click reopens the window. |

Audio rules followed: event-driven shared-mode WASAPI (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`) with `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`; canonical 48 kHz stereo interleaved `f32`; `CoInitializeEx`/uninitialize per audio thread; MMCSS "Pro Audio"; no allocation/locks/blocking on real-time threads; per-output isolation (own thread, ring, gain, delay and failure domain); never open Bluetooth capture/microphone endpoints; classify Bluetooth by properties, never names; hard feedback guard (loopback source must not be an output); documented public APIs only.

## Build and run

Use the **MSVC** Rust toolchain:

```powershell
cd E:\projects\DuoSound
$env:CARGO_HOME = 'E:\cargo-home'                 # only needed on this machine (C: is nearly full)
$env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-msvc'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
npm install

npm run typecheck        # tsc --noEmit
npm run build            # tsc --noEmit && vite build
npm run tauri dev        # development: Vite on :1420 + debug backend
npm run tauri build      # production: release exe + NSIS installer in src-tauri\target\release\bundle\
```

Backend checks:

```powershell
cargo fmt     --manifest-path src-tauri\Cargo.toml
cargo clippy  --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
cargo test    --manifest-path src-tauri\Cargo.toml
```

Last recorded (2026-12-23): clippy clean; **102 unit tests pass** (`AUTOMATED`); `tsc --noEmit` + `vite build` pass; release `duosound.exe` + NSIS installer `src-tauri\target\release\bundle\nsis\DuoSound_0.1.0_x64-setup.exe` (unsigned) rebuilt with the D-018 native-rate/latency changes. See `docs/TESTING.md` for what the tests cover, the release CDP verification log and what is still only manually verifiable.

Logs are written non-blocking to `%LOCALAPPDATA%\com.duosound.app\logs\duosound.YYYY-MM-DD.log`. Settings are stored in `%APPDATA%\com.duosound.app\app-settings.json` (app preferences) and `audio-settings.json` (audio controls). `leak-mutes.json` in the same directory lists outputs muted for the current sharing session and is removed once they are restored (replayed on next start after a crash).

To verify the running WebView over CDP during development (optional):

```powershell
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9222 --remote-allow-origins=*"
.\src-tauri\target\release\duosound.exe
# then query http://127.0.0.1:9222/json and attach your DevTools/CDP client
```

## The Milestone 0 gate (still open items)

The spike needs **two active Bluetooth Stereo (A2DP) render endpoints**. First hardware gate runs on 2026-12-20 (soundcore R50i + AirPods Pro) are recorded in `docs/HARDWARE_COMPATIBILITY.md` §1 and §6–7 and `docs/DECISION_LOG.md` D-010; the outcome is **CONDITIONAL GO**. The remaining `UNVERIFIED` items — ≥ 10 minutes continuous playback, phase 2 (same tone on both), phase-2 relative sync and a valid control run with the laptop speakers audible — are closed by one full interactive run with the rebuilt binary:

```powershell
cd E:\projects\DuoSound\spike

# 1. Check endpoints, adapter, driver, LE Audio probes (writes reports\endpoints-*.txt/.json)
.\target\release\duosound-spike.exe list

# 2. Full gate: 10-min two-Bluetooth run + human prompts + control run (one BT + one non-BT)
.\target\release\duosound-spike.exe gate
```

Before running `gate`:

1. Connect/pair **both** sets of earbuds.
2. Open **Settings → System → Sound → All sound devices** and make sure both earbuds show an active **Stereo / Headphones** output (not only "Hands-Free").
3. Run `list` and confirm two active endpoints with bus `Bluetooth` and profile `Stereo`.
4. Keep both earbuds awake and in range for the whole run (in an earlier run the AirPods Pro went `Unplugged` after 31 s), and make sure the laptop speakers are unmuted/audible for the control run.
5. Run `gate` interactively (do **not** pass `--auto`) and answer the human-observation prompts honestly. Allow ~20–25 minutes.

If auto-selection picks the wrong devices, override them: `.\target\release\duosound-spike.exe gate --a <sel> --b <sel> --control-b <sel>`. Reports land in `spike\reports\`. Full options: `duosound-spike.exe --help`.

## Spike commands

| Command | Purpose |
| --- | --- |
| `duosound-spike.exe list` | Enumerate render endpoints in all states and probe OS, Bluetooth adapter/driver and LE Audio indicators. |
| `duosound-spike.exe run --a <sel> --b <sel>` | Run one experiment on two chosen endpoints (distinct tones then same tone; default 10 min; interactive human prompts). |
| `duosound-spike.exe gate` | Full Milestone 0A protocol: two-Bluetooth run, prompts, control run (BT + non-BT), prompts, summary report. |
| `duosound-spike.exe selftest` | Automated checks needing no audio hardware. |

## Development environment

Present on this machine: Windows 11 Pro 23H2 (build 22631.5624), Rust/cargo 1.100.1 (`stable-x86_64-pc-windows-msvc`), Node 20.19.0, npm 10.8.2, WebView2 159.0.4402.72, Visual Studio 2022 Build Tools 17.14 (MSVC 14.44.35207 + Windows SDK 10.0.26100), Tauri 2.13.1, `wasapi` 0.28, `windows` 0.62, React 19, TypeScript 5.9, Vite 8, Tailwind 4, Lucide icons.

Disk note: the Visual Studio Build Tools install, Windows SDK and VS package cache live on `E:` behind directory junctions at their original `C:` paths (see `docs/DECISION_LOG.md` D-015); `CARGO_HOME` and build targets are also on `E:`. Set `$env:CARGO_HOME = 'E:\cargo-home'` before cargo commands on this machine.

The project is not a git repository.

### Building the spike (legacy GNU toolchain note)

A prebuilt release binary exists at `spike\target\release\duosound-spike.exe`. The spike also builds with the MSVC toolchain: `cd spike; cargo +stable-x86_64-pc-windows-msvc build --release`. Older notes about the GNU `dlltool` shim are superseded and retained only in `spike/README.md`.
