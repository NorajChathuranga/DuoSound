# DuoSound — Hardware Compatibility Report (Milestone 0B)

Status date: 2026-12-20 (updated after the two-earbud hardware gate runs)
Test machine: ASUS VivoBook 15 X540UBR (target PC for Milestone 0)

> **Application note (2026-12-22, D-017).** This report records the Milestone 0 spike
> (standalone CLI, 100 ms shared buffers) and is unchanged. The DuoSound Tauri app since
> then uses shared buffers derived from each endpoint's device period (1–50 ms clamp,
> 10 ms fallback), a 30 ms drift-ring target (50 ms high-water drop), a single-output
> selection mode (earbuds only → only that endpoint plays), rejection of Hands-Free (HFP)
> endpoints with remap of stored HFP selections to the active Stereo (A2DP) twin, and
> leakage warnings plus opt-out muting of non-selected outputs still playing the shared
> source. The app itself has still **not** been confirmed audible by ear (`UNVERIFIED`);
> the only new hardware evidence is that system loopback on the muted default Realtek
> endpoint still captured non-silent frames (`docs/TESTING.md` §5.2, `VERIFIED-HW`).
> Gate outcome remains **CONDITIONAL GO** (`VERIFIED-HW` for 52.1 s; ≥ 10 min, phase 2
> and a valid control remain `UNVERIFIED`).

## Evidence labels

| Label | Meaning |
| --- | --- |
| `VERIFIED-HW` | Observed on this physical machine during this session |
| `AUTOMATED` | Passed by automated tests that need no audio hardware |
| `SIMULATED` | Passed against fake/loopback devices (not used yet) |
| `UNVERIFIED` | Not tested, blocked, or only compiled |

Compilation is never treated as evidence that audio works.

---

## 1. Gate outcome (Milestone 0)

| Field | Value |
| --- | --- |
| **Milestone 0 gate outcome** | **CONDITIONAL GO** — `VERIFIED-HW` (limited evidence; conditions below) |
| Did two independent Bluetooth streams run simultaneously and audibly on both earbuds? | **YES, for 52.1 s** in the longest clean run (`VERIFIED-HW`): soundcore R50i + AirPods Pro, both classic Bluetooth Stereo (A2DP), 0 underruns / 0 event timeouts / 0 write or wait errors / 0 late events / 0 device events; the human observer confirmed both tones were audible at the same time. |
| Did they run **stably for the required ≥ 10 minutes**? | **`UNVERIFIED` — not yet.** Longest run was 52.1 s of the 600 s planned (operator stopped it); phase 2 (same tone on both) never played. See "Conditions" and "Remaining unverified". |
| Control experiment (one Bluetooth + one non-Bluetooth)? | **`UNVERIFIED` — not validly completed.** Run 2 lasted 47.5 s with 0 hard failures on the tool side but the observer could not hear the laptop speakers (output B), so it is not a valid control; run 4 was stopped after 0.6 s. |
| What makes it CONDITIONAL and not GO | (1) No run reached the 600 s endurance requirement. (2) Phase 2 (same tone on both) never played, so same-tone audibility and in-phase relative sync were never tested. (3) The observer reported **occasional stutter on the soundcore R50i** (output A) in run 3. (4) In run 1 the **AirPods Pro endpoint dropped to `Unplugged` at +30.9 s** (device-side disconnect, `device_lost`). (5) Control experiment invalid. (6) Observer was `unsure` about which Windows Sound profile each earbud used. |
| Gate decision rule | Decided only by the interactive `duosound-spike gate` run on two active Bluetooth Stereo (A2DP) endpoints for ≥ 10 minutes, with human observations recorded. See `docs/DECISION_LOG.md` D-007 (criteria) and D-010 (outcome). |

### 1.1 Exact conditions under which two Bluetooth outputs work on this machine (`VERIFIED-HW` unless noted)

| Condition | Value observed to work |
| --- | --- |
| Machine / OS | ASUS VivoBook 15 X540UBR, Windows 11 Pro 23H2, build 22631.5624 |
| Bluetooth radio | Onboard Realtek Bluetooth Adapter, USB `USB\VID_13D3&PID_3529\00E04C000001`, driver **1.9.1041.3002** (2021-11-01), service `BTHUSB` |
| Endpoints | **Classic Bluetooth Stereo (A2DP) only** — enumerator `BTHENUM`: `Headphones (soundcore R50i)` (`{0.0.0.00000000}.{2e7fb5a5-c81d-4055-b7ec-2e7087976663}`, mix 48 kHz) and `Headphones (AirPods Pro)` (`{0.0.0.00000000}.{c63dee4a-4713-480d-bc4f-4ec3ccef4d21}`, mix 44.1 kHz). Hands-Free (`BTHHFENUM`) endpoints were **never opened**. |
| Stream settings | Shared mode, event-driven (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`), canonical 48 kHz stereo interleaved f32 with `AUTOCONVERTPCM \| SRC_DEFAULT_QUALITY`, 100 ms buffer (4800 frames), MMCSS "Pro Audio" registered on both threads, one COM MTA thread per output |
| Earbud pair tested | soundcore R50i + AirPods Pro only. Other combinations are `UNVERIFIED`. |
| Duration proven | 52.1 s continuous (two-BT runs of 31.0 s and 52.1 s). ≥ 10 min is `UNVERIFIED`. |
| User actions that matter | Keep both earbuds awake and in range (AirPods Pro went `Unplugged` after 31 s in run 1); do not let either earbud switch to a phone or go to sleep; do not select a Hands-Free endpoint. |

### 1.2 Remaining unverified items and the exact command that closes them

| Item | Status | How to close |
| --- | --- | --- |
| ≥ 10 min (600 s) continuous two-Bluetooth playback | `UNVERIFIED` | Interactive `gate` run left to complete (~20–25 min total) |
| Phase 2 — same tone (440 Hz) on both outputs | `UNVERIFIED` | Plays automatically at the halfway point (300 s) of a full 10-min run |
| Relative sync in phase 2 | `UNVERIFIED` | Human prompt 9 in a full run (earlier `in_sync` answers came from phase 1 distinct tones only) |
| Valid control experiment (BT + wired, both audible) | `UNVERIFIED` | Make sure laptop speakers are unmuted/audible before the control run; `gate` runs it right after the two-Bluetooth run |
| AirPods Pro link stability beyond 31 s | `VERIFIED-HW` only for 52.1 s (run 3: no disconnect); run 1 lost the endpoint at 30.9 s | Keep AirPods Pro awake; observe whether a disconnect recurs in the full run |
| Profile shown in Windows Sound settings | Observer `unsure`; property classification is `Stereo (A2DP)` by `BTHENUM` enumerator (`VERIFIED-HW`) | Optional: glance at Settings → System → Sound while the full run plays |

```powershell
cd E:\projects\DuoSound\spike
.\target\release\duosound-spike.exe gate
```

Before running: connect **both** earbuds, confirm both appear as active **Stereo / Headphones** outputs, keep them awake and in range, and make sure the laptop speakers are unmuted/audible for the control run. Paste back `spike\reports\gate-summary-*.txt` and the two new `spike-*.txt` reports.

### 1.3 Gate run evidence (4 runs, 2026-12-20 evening)

Reports are in `spike/reports/`. These runs were made with the pre-fix spike binary (the fixes are listed in D-011); the numbers below are from the run JSON files.

| Run | Type | Endpoints | Actual / planned | Stop reason | Tool-observed | Human observations | Report files |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Two Bluetooth | [3] soundcore R50i + [22] AirPods Pro | 31.0 s / 600 s | `stream_ended_early` | Both streams started; A 0/0/0/0, B 0/0/0/0; **B device lost** (`Unplugged` at +30.91 s) | A yes, B yes, both yes, simultaneous yes; stutter none/none; dropouts none/none; sync `in_sync`; profile unsure/unsure | `spike-two_bluetooth-20261220-184615.{txt,json}` |
| 2 | Control | [3] soundcore R50i + [5] Realtek speakers | 47.5 s / 600 s | `interrupted_by_user` | Both streams started; 0 hard failures; A 1 late event (29 ms gap), padding min 3840 frames (80 ms); B padding constant 4320 frames | A yes, **B (speakers) no**, both no, simultaneous yes; stutter unsure/unsure; dropouts none/none; sync unsure → **invalid control** | `spike-control_bluetooth_plus_non_bluetooth-20261220-184817.{txt,json}` |
| 3 | Two Bluetooth | [3] soundcore R50i + [22] AirPods Pro | 52.1 s / 600 s | `interrupted_by_user` | Both streams started; 0 underruns, 0 timeouts, 0 write/wait errors, 0 late events, 0 device events; A max gap 20 ms, B max gap 10 ms; padding 4320 frames (90 ms) | A yes, B yes, both yes, simultaneous yes; **stutter A occasional**, B none; dropouts none/none; sync `in_sync`; profile unsure/unsure | `spike-two_bluetooth-20261220-185213.{txt,json}` |
| 4 | Control | [3] soundcore R50i + [5] Realtek speakers | 0.6 s / 600 s | `interrupted_by_user` | Both streams started; 0 failures; too short to mean anything | all yes/none/`in_sync` (meaningless at 0.6 s) | `spike-control_bluetooth_plus_non_bluetooth-20261220-185309.{txt,json}` |

Gate summaries: `gate-summary-20261220-184347.txt` (runs 1–2), `gate-summary-20261220-184945.txt` (runs 3–4).

---

## 2. Operating system and machine (`VERIFIED-HW`, read-only probes)

| Item | Value |
| --- | --- |
| OS | Windows 11 Pro, version 23H2, build **22631.5624** |
| Registry note | `ProductName` reports "Windows 10 Pro" — a legacy value Windows 11 keeps; build 22631 is Windows 11 23H2 |
| Edition ID | Professional |
| Machine | ASUSTeK COMPUTER INC. VivoBook 15_ASUS Laptop X540UBR |
| CPU | Intel Core i3-8130U @ 2.20 GHz, 4 logical CPUs (2 cores / 4 threads) |
| RAM | 8074 MB |
| Spike build | `duosound-spike 0.1.0`, `x86_64-pc-windows-gnu`, rustc 1.100.1 |
| Dev tooling present | Rust/cargo 1.100.1 (GNU + MSVC targets), rustfmt, clippy, Node 20.19.0, npm 10.8.2, WebView2 159.0.4402.72, git 2.52, **Visual Studio 2022 Build Tools 17.14 (MSVC 14.44.35207, Windows SDK 10.0.26100)** |
| Dev tooling missing | none blocking (C: is nearly full — `CARGO_HOME=E:\cargo-home`, `src-tauri/target` on E:) |

Raw snapshots: `spike/reports/endpoints-20261220-181145.txt` / `.json` (pre-connect), `endpoints-20261220-184209.*` (during runs 1–2), `endpoints-20261220-190218.*` (after runs).

---

## 3. Bluetooth adapter and driver (`VERIFIED-HW`)

| Item | Value |
| --- | --- |
| Friendly name | Realtek Bluetooth Adapter |
| Device description | Realtek Bluetooth Adapter |
| Instance ID | `USB\VID_13D3&PID_3529\00E04C000001` |
| Bus | USB (parent `USB\ROOT_HUB30\4&152da58&0&0`, reported description "Bluetooth Radio") |
| Driver | Realtek Bluetooth Adapter |
| Driver version | **1.9.1041.3002** |
| Driver date | 2021-11-01 |
| Driver provider | Realtek Semiconductor Corp. |
| Service | `BTHUSB` |

WinRT `BluetoothAdapter` capabilities (`VERIFIED-HW`, via `Windows.Devices.Bluetooth`):

| Capability | Value |
| --- | --- |
| Classic (BR/EDR) supported | yes |
| Low Energy supported | yes |
| Central role supported | yes |
| Peripheral role supported | no |
| LE advertisement offload supported | yes |
| Classic secure connections supported | no |
| LE secure connections supported | yes |

Note: "LE supported" here is generic Bluetooth LE (GATT), **not** LE Audio.

---

## 4. LE Audio status

### 4.1 What Microsoft documents (docs reviewed 2026-12-20)

- **Bluetooth LE Audio on Windows** — <https://learn.microsoft.com/en-us/windows-hardware/drivers/bluetooth/bluetooth-low-energy-audio>
  - Introduced in Windows 11 version 22H2 (KB5026446).
  - Windows implements the LE Audio profile (BAP, Volume/Microphone Control) but streaming requires the adapter vendor's **Vendor Specific Audio Path (VSAP)** implemented as **ACX streaming drivers**, including vendor support for LC3 / ISO data paths. In other words, LE Audio availability is gated by the Bluetooth adapter, its vendor driver, the Windows build and the earbuds — not by an application API.
  - Both unicast (CIS) and broadcast/Auracast (BIS) topologies are described for audio drivers; applications still see ordinary render endpoints.
  - Microsoft publishes no documented public API for an application to query "is this adapter LE Audio / Auracast capable"; capability must be inferred from exposed endpoints, driver/service indicators and Windows Settings.
- **What's new in Windows 11, version 24H2** — <https://learn.microsoft.com/en-us/windows/whats-new/whats-new-windows-11-version-24h2>: adds LE Audio support for assistive hearing devices (not available on 23H2).
- **Windows Insider Experimental Preview Build 26340.10032 (2026-11-20)** — <https://learn.microsoft.com/en-us/windows-insider/release-notes/experimental/preview-build-26340-10032>: LE Audio devices can play full-range stereo while using the microphone; Super Wideband Stereo option. These are Insider/future-build improvements, not present on build 22631.
- **WASAPI / loopback** — <https://learn.microsoft.com/en-us/windows/win32/coreaudio/wasapi>, <https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording>, application loopback sample <https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/>: WASAPI shared mode is the supported public API for playback to multiple render endpoints; process/application loopback requires Windows 10 build 20348+ (this machine at 22631 qualifies). No public Windows API was found for native "play one stream to two endpoints simultaneously" or for creating virtual audio devices.

### 4.2 What was observed on this machine (`VERIFIED-HW` observations, conclusion `UNVERIFIED`/inferred)

| Probe | Result |
| --- | --- |
| Services present | `BthEnum`, `BthA2dp`, `BthAvctpSvc`, `BthHFAud`, `BthHFEnum`, `BthLEEnum`, `BTHUSB`, `bthserv`, … |
| `BthLEEnum` image path | `\SystemRoot\System32\drivers\Microsoft.Bluetooth.Legacy.LEEnumerator.sys` — the inbox **legacy** LE GATT enumerator, **not** an LE Audio driver |
| Bluetooth audio profile registry keys | `A2dp`, `AVRCP`, `Hfp` (no `LEAudio` key under `HKLM\SYSTEM\CurrentControlSet\Control\Bluetooth\Audio`) |
| Active render endpoints with a `BTHLE*` enumerator | **0** (also 0 during the hardware runs with both earbuds active) |
| Active classic Bluetooth audio endpoints | 0 before connecting; **2 Stereo (A2DP)** during the runs (`BTHENUM`); 0–1 Hands-Free (`BTHHFENUM`) present but never opened |
| Adapter driver age | 2021-11-01, version 1.9.1041.3002, `BTHUSB` service (no ACX LE Audio streaming driver observed) |

**Assessment (`UNVERIFIED` inference from the above):** LE Audio / Auracast is **almost certainly not available on this laptop as configured**. The adapter driver predates Windows LE Audio, only the legacy LE enumerator is present, no LE Audio registry/profile key exists, and no LE Audio endpoint is exposed even when two modern earbud sets are connected. A definitive test would require an LE Audio-capable earbud on a machine with a vendor LE Audio driver and checking for a `BTHLE*` / LE Audio endpoint in `duosound-spike list`.

**Design consequence:** DuoSound v1 targets **classic Bluetooth Stereo (A2DP) shared-mode endpoints** (`BTHENUM`) and treats LE Audio endpoints as an optional future endpoint class that Windows may expose through MMDevice like any other render endpoint. LE Audio is not a dependency of the gate or the MVP.

---

## 5. Render endpoint inventory (`VERIFIED-HW`, MMDevice `IMMDeviceEnumerator`, all states)

### 5.1 Before connecting earbuds (snapshot `endpoints-20261220-181145`)

| Category | Count |
| --- | --- |
| Total render endpoints | 34 |
| Active | 2 (both non-Bluetooth) |
| Active Bluetooth Stereo (A2DP) | 0 |
| Active Bluetooth Hands-Free (HFP) | 0 |
| Active Bluetooth LE | 0 |
| Bluetooth Stereo, not active | 11 |
| Bluetooth Hands-Free, not active | 7 |

### 5.2 With both earbud sets connected — after the runs (snapshot `endpoints-20261220-190218`)

| Category | Count |
| --- | --- |
| Total render endpoints | 33 |
| Active | **4** |
| Active Bluetooth Stereo (A2DP) | **2** |
| Active Bluetooth Hands-Free (HFP) | 0 |
| Active Bluetooth LE | **0** |
| Active non-Bluetooth | 2 |

Active endpoints:

| Index | Name | State | Bus / enumerator | Profile | Form factor | Container ID | Default | Endpoint ID |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | FxSound Speakers (FxSound Audio Enhancer) | Active | Virtual / `ROOT` | — | 1 Speakers | `00000000-0000-0000-FFFF-FFFFFFFFFFFF` (sentinel) | no | `{0.0.0.00000000}.{0a1b1002-fe49-4672-9bf2-bda29c7dcf1e}` |
| 3 | Headphones (soundcore R50i) | Active | Bluetooth / `BTHENUM` | **Stereo (A2DP)** | 3 Headphones | `11BA1FAD-F3B6-5143-86E8-1A54DC8F82D6` | no | `{0.0.0.00000000}.{2e7fb5a5-c81d-4055-b7ec-2e7087976663}` |
| 5 | Speakers (Realtek(R) Audio) | Active | Wired / `HDAUDIO` | — | 1 Speakers | `00000000-0000-0000-FFFF-FFFFFFFFFFFF` (sentinel) | **yes** (console, multimedia) | `{0.0.0.00000000}.{48ccfb3f-9fdb-4a06-8912-47946d9ad54c}` |
| 22 | Headphones (AirPods Pro) | Active | Bluetooth / `BTHENUM` | **Stereo (A2DP)** | 3 Headphones | `94995632-F041-5945-A8B4-D5ECB42C9614` | no | `{0.0.0.00000000}.{c63dee4a-4713-480d-bc4f-4ec3ccef4d21}` |

Default flags in this snapshot: console = multimedia = Realtek speakers `[5]`; communications = soundcore R50i `[3]`.

Notes:

- During runs 1–2 (snapshot `endpoints-20261220-184209`) there were 5 active endpoints: the same four plus `[6] Headset (AirPods Pro Hands-Free)` (`BTHHFENUM`, container `94995632-…`), and the AirPods Pro Stereo endpoint was at index `[23]`. That HFP endpoint was never opened; it was no longer active in the later snapshot. This confirms HFP and A2DP endpoints of the same earbuds share a container ID and that index numbers can shift when endpoints appear/disappear.
- The other 15 Bluetooth render endpoints in this snapshot are not active: 8 Stereo `BTHENUM` and 6 Hands-Free `BTHHFENUM` in state `Unplugged`, plus 1 remembered AirPods Pro Stereo endpoint in state `NotPresent` (see `endpoints-20261220-190218.txt` for the full table). Windows only allows opening endpoints in state `Active`.
- The JSON snapshots `184209` and `190218` were produced by the pre-fix binary, so their `environment.bluetooth_adapters` array lists 119 SetupAPI class-Bluetooth nodes (radio adapter + per-device service transports + enumerators). After the fix (D-011) `list` shows only the radio adapter (`Realtek Bluetooth Adapter`, service `BTHUSB`) and notes that 118 other class nodes were omitted. `VERIFIED-HW`.

Classification rules used (properties only, never device names):

- `PKEY_Device_EnumeratorName` = `BTHENUM` (and MMDevices container string containing A2DP service GUID `0000110B`) → **Bluetooth / Stereo (A2DP)**.
- `BTHHFENUM` (or HFP service GUID `0000111E`/`111E`) → **Bluetooth / HandsFree (HFP)**; the tool prints a warning because opening an HFP endpoint forces low-quality call mode and may seize the earbuds' microphone path.
- `BTHLE*` → **BluetoothLe** (would be LE Audio); none present.
- `USB` → USB; `HDAUDIO` / `INTELAUDIO` / `PCI` → Wired; `ROOT` / `SWD` / virtual → Virtual; otherwise Unknown.

Container IDs: the A2DP and HFP endpoints of the same earbuds **do share a container ID** (e.g. Redmi AirDots S, Charge 3, AirPods Pro, R2, LAPTOP-KKLN5P31, DESKTOP-VIBDJ5I). The all-`F` container GUID (`00000000-0000-0000-FFFF-FFFFFFFFFFFF`) is a Windows sentinel assigned to unrelated onboard/virtual endpoints (FxSound, Realtek, internal AUX) and is excluded from grouping. Container grouping is therefore useful for warning about selecting two profiles of the same earbuds, but it is not used for bus classification.

---

## 6. Two-output experiment results

### 6.1 Two Bluetooth endpoints (gate experiment 1)

**Result: CONDITIONAL GO — `VERIFIED-HW` for simultaneous audible playback over 31–52 s, limited as listed in §1.**

| Run | Report | Duration | Stream A — soundcore R50i (BT Stereo, mix 48 kHz) | Stream B — AirPods Pro (BT Stereo, mix 44.1 kHz) | Device events | Human observations |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `spike-two_bluetooth-20261220-184615` | 31.0 s of 600 s planned; `stream_ended_early` | Rendered 30.76 s; 0 underruns, 0 timeouts, 0 write/wait errors, 0 late events; max event gap 15 ms; padding 4320 frames (90 ms) constant; 1 empty event; MMCSS OK; device not lost | Rendered 30.66 s; 0 underruns, 0 timeouts, 0 write/wait errors, 0 late events; max event gap 21 ms; padding 4286–4320 frames (~90 ms avg); 2 empty events; MMCSS OK; **device lost** | Poll at +30.91 s: B state → `Unplugged`; `IMMNotificationClient` event at +30.95 s (`related_to_target`) | Phase 1 A yes, B yes; both yes; simultaneous yes; stutter none/none; dropouts none/none; sync `in_sync`; profile unsure/unsure |
| 3 | `spike-two_bluetooth-20261220-185213` | 52.1 s of 600 s planned; `interrupted_by_user` | Rendered 52.13 s; 2,502,240 frames; 0 underruns, 0 timeouts, 0 write/wait errors, 0 late events, 0 empty events; max event gap 20 ms; padding 4320 frames (90 ms) constant; MMCSS OK | Rendered 52.18 s; 2,504,674 frames; 0 underruns, 0 timeouts, 0 write/wait errors, 0 late events, 0 empty events; max event gap 10 ms; padding 4286–4320 frames (~90 ms avg); MMCSS OK | None | Phase 1 A yes, B yes; both yes; simultaneous yes; **stutter A occasional**, B none; dropouts none/none; sync `in_sync`; profile unsure/unsure |

Both runs used: shared-mode event-driven WASAPI, canonical 48 kHz stereo interleaved f32 requested with `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY` (soundcore mix 48 kHz, AirPods Pro mix 44.1 kHz — both accepted and auto-converted), 100 ms buffer (4800 frames), device default period 10 ms / minimum 3 ms, MMCSS "Pro Audio" registered on both threads. The WASAPI-reported stream latency was 0.00 ms on both, which is **not** real A2DP/earbud latency (see §8).

What these runs establish (`VERIFIED-HW`):

- Windows and this Realtek radio/driver **allow two simultaneous A2DP Stereo render streams** and both earbud sets played their own tone at the same time (440 Hz on soundcore R50i, 660 Hz on AirPods Pro).
- In run 3 the tool observed **no underruns, timeouts, errors, late events or device events** over 52.1 s while the observer heard both outputs, with only **occasional stutter on the soundcore R50i** and no dropouts.
- In run 1 the AirPods Pro endpoint left the Active state after 30.9 s (device-side disconnect), which the engine correctly detected and reported; the soundcore stream itself remained clean (0 failures).

What these runs do **not** establish (`UNVERIFIED`):

- **10-minute stability** — no run exceeded 52.1 s; phase 2 never played.
- **Same-tone (phase 2) playback and relative sync** — phase 2 starts at half of the planned duration (300 s for a 600 s run). None of the runs reached it. The pre-fix prompt still asked the phase-2 and sync questions and the observer answered them (run 1/3: `both=yes`, `in_sync`); those answers refer to phase 1 distinct tones and are **not** evidence for same-tone playback or in-phase sync. The fixed binary skips those questions when phase 2 did not play.
- **Profile actually shown in Windows Sound settings** — observer answered `unsure`; the tool's property-based classification is `Stereo (A2DP)` for both (`BTHENUM`).
- **Other earbud combinations or adapters.**

### 6.2 Supporting technical validation — non-Bluetooth smoke run (not a gate result)

- Command: `duosound-spike.exe run --a "FxSound Speakers" --b "Realtek(R) Audio" --seconds 20 --auto --label smoke-nonbt`
- Report: `spike/reports/smoke-nonbt-two_non_bluetooth-20261220-181112.txt` / `.json`
- Result (`VERIFIED-HW` tool-observed): both streams opened and rendered simultaneously for 20.07 s / 19.97 s (run 20.1 s); stop reason `duration_elapsed`; 0 underruns, 0 timeouts, 0 write/wait errors, 0 device events; MMCSS registered on both. Human listening: not collected (`--auto`) → audibility `UNVERIFIED`.
- A 4.0 s interactive check with the fixed binary (`run --a 0 --b 5 --seconds 4 --same-tone-after 2`) exercised both phases and the full prompt/report path (`VERIFIED-HW` tool-observed; audibility of that check was answered by an automated stdin feed, not a human, so it is not counted as evidence).

---

## 7. Control experiment results

**Status: `UNVERIFIED` — not validly completed.**

| Run | Report | Pair | Duration | Tool-observed | Human observations | Validity |
| --- | --- | --- | --- | --- | --- | --- |
| 2 | `spike-control_bluetooth_plus_non_bluetooth-20261220-184817` | A: soundcore R50i (BT Stereo); B: Speakers (Realtek(R) Audio) (wired HDAUDIO, default) | 47.5 s of 600 s planned; `interrupted_by_user` | Both streams started; A 0 underruns/timeouts/errors, **1 late event** (29 ms gap), padding 3840–4320 frames (80–90 ms), 5 empty events; B 0 underruns/timeouts/errors, 0 late events, max gap 11 ms, padding 4320 frames constant; 0 device events | A yes, **B (speakers) no**, both no, simultaneous yes; stutter unsure/unsure; dropouts none/none; sync unsure; profile unsure/unsure | **Invalid as a control**: output B was not heard, so the pair cannot confirm that the wired path was audible alongside Bluetooth |
| 4 | `spike-control_bluetooth_plus_non_bluetooth-20261220-185309` | same pair | 0.6 s of 600 s planned; `interrupted_by_user` | Both streams started; 0 failures; A rendered 0.11 s, B 0.18 s | all yes / none / `in_sync` (meaningless at 0.6 s) | **Invalid**: too short |

Interpretation: the tool side of the control (one Bluetooth + one wired stream simultaneously) ran cleanly for 47.5 s in run 2 with no hard failures; the negative audible report is for the laptop speakers (`B no`), most likely muted or at zero volume, not a stream failure. The control must be repeated with the speakers audible to confirm the wired half. The fixed binary prints a reminder before a control run that output B is the non-Bluetooth endpoint and must be unmuted.

Interpretation guide once the control is valid (also printed by `gate`):

- Two-Bluetooth stable + control stable → code path works; any two-Bluetooth failure points to the Bluetooth stack/radio.
- Two-Bluetooth stable + control unstable → investigate the non-Bluetooth endpoint or code.
- Two-Bluetooth unstable/failed + control stable → limitation in Bluetooth adapter/driver/radio; gate should follow the two-Bluetooth result.
- Both unstable → suspect the spike or the machine's audio stack.

---

## 8. Identified limitations and risks

1. **Gate is CONDITIONAL GO, not GO.** Simultaneous two-earbud playback works on this machine for up to 52.1 s with occasional stutter on the soundcore R50i; 10-minute endurance, phase 2 same-tone playback and a valid control run remain `UNVERIFIED` and must be completed with the full interactive `gate` run. Classic Bluetooth shares one 2.4 GHz radio; the two A2DP links are time-multiplexed, which is the likely source of the occasional stutter and of the AirPods Pro disconnect at 31 s.
2. **Device drop is real, not hypothetical.** In run 1 the AirPods Pro endpoint went `Unplugged` at +30.9 s (device-side). Earbuds sleep, disconnect, switch to a phone, or go out of range; `NotPresent` endpoints cannot be opened. The engine detected the event and ended only that stream; the other output kept rendering. Per-output isolation and reconnect handling are required in the app.
3. **HFP trap.** Selecting a `HandsFree` endpoint (or opening any Bluetooth capture/microphone endpoint) forces earbuds into call mode (mono, low quality, often 8/16 kHz) and can disrupt the other earbud. The spike labels HFP endpoints and warns; the app must never open Bluetooth capture endpoints. The AirPods Pro HFP endpoint was present during runs 1–2 and was not opened.
4. **LE Audio not available here (inferred).** Old Realtek driver (2021), legacy LE enumerator only, no LE Audio registry key, no `BTHLE*` endpoints even with two earbud sets connected. Do not promise LE Audio/Auracast on this hardware.
5. **WASAPI latency is not ear-to-ear latency.** The spike reported 0.00 ms stream latency for both endpoints; real A2DP delay is typically ~100–250 ms and differs per earbud. The observer reported `in_sync` for distinct tones, but relative sync in phase 2 was never measured. The app must expose manual per-output delay and a click-track calibration aid and never present WASAPI numbers as true audible latency.
6. **No per-stream clock drift control yet.** Two earbuds have independent clocks (one endpoint runs 48 kHz, the other 44.1 kHz natively); over 10+ minutes buffers will diverge. Milestone 6 must add occupancy monitoring and bounded adaptive resampling (`rubato`) plus manual delay.
7. **OS support horizon.** Windows 11 23H2 Home/Pro reached the end of updates; newer builds (24H2+) add LE Audio improvements, but upgrading Windows alone will not add a vendor LE Audio driver for this 2021 Realtek adapter.
8. **Container ID sentinel.** Several unrelated endpoints share the all-`F` container GUID; grouping must ignore it. Some devices may not share a container ID between A2DP and HFP, so the app should pair profiles by a combination of container ID and Bluetooth address (diagnostic container string) and warn when unsure.
9. **Protected content.** DRM-protected audio may capture as silence; this was not tested (`UNVERIFIED`) and must be disclosed in the UI when capture is added.
10. **Tooling (resolved 2026-12-20).** MSVC C++ Build Tools 17.14 (MSVC 14.44.35207 + Windows SDK 10.0.26100) are installed, so the Tauri 2 app builds and runs with the MSVC Rust toolchain (verified end-to-end, D-013). The GNU build of the spike still uses the `dlltool` PATH shim documented in `README.md`, but the spike also builds with MSVC now. **2026-12-21: the whole Visual Studio install was moved off `C:`** — `2022\BuildTools`, `Windows Kits\10` and the VS package cache now live on `E:` (D-015) behind directory junctions; `C:` went from ~0.2 GB to ~7 GB free. `CARGO_HOME=E:\cargo-home` and `src-tauri/target` on `E:` keep builds off the system drive.
11. **Only one earbud pair and one adapter tested.** soundcore R50i + AirPods Pro on the Realtek Bluetooth Adapter; other hardware is `UNVERIFIED`.

---

## 9. Existing-tool survey and DuoSound differentiators

Reviewed 2026-12-20 from vendor/Microsoft pages; hands-on testing of these tools was not performed (`UNVERIFIED` for their behavior on this exact laptop).

| Option | What it does | Gaps for DuoSound's use case |
| --- | --- | --- |
| **Voicemeeter** (VB-Audio, donationware; <https://vb-audio.com/Voicemeeter/index.htm>) | Virtual audio mixer with an installed virtual audio device; mixes hardware/application inputs onto buses and physical/virtual outputs (A1/A2/A3 on larger editions); supports MME/DX/KS/WASAPI/ASIO; includes a "2 USB headsets" use case. | Requires installing a kernel virtual audio driver and reboot; system-wide rerouting, not per-app capture inside one app; mixes sources into buses rather than giving one source independent per-output streams with per-listener controls; adds a virtual device in the signal path and latency; free version limited (Banana/Potato needed for more I/O). |
| **Audio Router** (open source, GPL-3.0; <https://github.com/audiorouterdev/audio-router>) | Routes or duplicates a program's audio to other playback devices; requires administrator rights; last release 0.10.2 with old commits. | Relies on undocumented routing/duplication; known bugs (duplication fails when devices have different audio configurations, elevated apps can't be auto-routed, orphan sessions in volume mixer); admin required; unmaintained; not per-listener volume/sync/recovery; conflicts with the project rule against undocumented APIs. |
| **Windows "Listen to this device"** (Sound Control Panel → Recording tab → device → Properties → Listen) | Routes audio arriving on a recording device to a chosen playback device through the Windows audio engine. | It is a capture-to-playback monitor, not an app-output splitter: needs a capture source (Stereo Mix or a microphone), duplicates only that source to one playback target per listening device, adds latency, and using a Bluetooth microphone forces HFP/call mode (forbidden by DuoSound rules). No per-listener gain, delay, drift control, or device-drop recovery. |
| **Native Windows sharing** (Windows 11 Settings → System → Sound → Volume mixer per-app output selection; single default output; Stereo Mix) | Windows mixes all apps to the default output; Windows 11 lets a user choose one output device per app; Stereo Mix (if enabled by the driver) can be recorded. | No built-in way to send one app to two outputs simultaneously with independent per-output control; per-app routing is manual and one device per app; Stereo Mix is device-dependent, often disabled, and still needs a second tool to play it elsewhere. No shared-audio/Auracast source API was found for classic endpoints. |

**What DuoSound does differently:**

- **One-click, in-app per-app capture** (process loopback, Milestone 5) or system loopback, fanned out inside one Rust audio engine — no virtual audio driver, no admin, no undocumented routing APIs.
- **Per-listener control:** independent gain, mute, manual delay, sync/drift correction and live diagnostics per output.
- **Bluetooth-aware device management:** classification by properties, A2DP vs HFP labeling, same-device grouping, HFP warnings, and a hard rule never to open Bluetooth capture endpoints.
- **Feedback and leakage protection:** source-endpoint vs output-endpoint checks, leakage warnings, hard feedback guard.
- **Resilience:** one output failing or a device being removed does not stop the other; automatic state tracking via `IMMNotificationClient` (exercised by the AirPods Pro disconnect in run 1).
- **Honest measurement:** per-stream underrun/padding/error counters and clearly labeled evidence, without claiming WASAPI latency equals real earbud delay.

---

## 10. Recommended implementation approach

1. **Gate status: CONDITIONAL GO.** Proceed to Milestone 1 on the documented conditions (classic A2DP Stereo endpoints, shared-mode event-driven WASAPI, 48 kHz stereo f32 with autoconvert, 100 ms buffer at spike time, MMCSS "Pro Audio", soundcore R50i + AirPods Pro on the Realtek adapter/driver). For the app, D-017 replaces the fixed 100 ms buffer with the endpoint's device period (≤ 50 ms) and rejects HFP endpoints; confirm by ear with real earbuds. Re-run the full interactive `gate` to close the remaining `UNVERIFIED` items (≥ 10 min, phase 2, valid control) and upgrade the outcome to GO if it completes cleanly; if the full run shows frequent stutter or repeated disconnects, revisit the outcome.
2. **Target classic A2DP shared-mode endpoints** (`BTHENUM`, Stereo) for v1. Keep the `BusType::BluetoothLe` classification and a generic "any render endpoint" stream engine so LE Audio endpoints work automatically if Windows ever exposes them; do not depend on LE Audio or Auracast for the MVP.
3. **Reuse the spike as a diagnostic module.** Keep `spike/src/{endpoints,env,engine,tone,report}.rs` as the basis for a workspace crate (e.g. `duosound-core::diag` / `duosound-diag`): endpoint enumeration and classification, environment/LE probes, per-stream WASAPI render worker with MMCSS + event-driven shared mode + autoconvert, device monitor, counters and JSON/text reporting. The CLI (`main.rs`) stays as a standalone diagnostic binary; the Tauri backend calls the same modules through typed commands.
4. **Engine architecture for Milestones 3–4:** one OS thread per output, each doing its own `CoInitializeEx(MTA)`, opening the endpoint by MMDevice ID, shared-mode event-driven stream with `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`, canonical 48 kHz stereo interleaved f32, preallocated buffers, lock-free SPSC ring buffer per output, MMCSS "Pro Audio", no allocation/locks/blocking in the render loop, per-output gain/delay/failure domain, `IMMNotificationClient` + state polling for device changes. The spike's 100 ms shared buffer and event loop are now proven on two real Bluetooth endpoints (52.1 s); tune buffer size during Milestone 4/6 with real earbuds, and treat `device_lost` as an expected event to recover from.
5. **Capture (Milestone 5):** use the `wasapi` crate's application loopback (`ActivateAudioInterfaceAsync` + process loopback, Windows build ≥ 20348 — satisfied here at 22631) as primary; WASAPI endpoint loopback as secondary; enforce the feedback guard (loopback source endpoint ≠ output A/B) and leakage warnings; never open Bluetooth capture endpoints.
6. **Sync (Milestone 6):** monitor occupancy per output, bounded adaptive resampling with hysteresis (hundreds of ppm), manual delay line and click-track calibration; label all WASAPI latency figures as estimates, not in-ear delay. Note the tested pair has mixed native rates (48 kHz and 44.1 kHz), which makes the shared-mode autoconvert path and drift handling mandatory.
7. **Build environment (Milestone 1):** install Visual Studio 2022 Build Tools (C++ workload) via `winget` (present) so Tauri 2 can link with MSVC; GNU toolchain + the `dlltool` PATH shim only covers the spike. Verify Tauri/windows/wasapi/rubato/ringbuf current versions before coding.
8. **Alternative paths if the full run turns PIVOT:** document and propose (a) one Bluetooth earbud + one wired/USB output (the control experiment already models this), (b) a dedicated dual-headphone Bluetooth transmitter workflow (hardware), (c) LE Audio/Auracast only on newer adapter/driver/Windows builds, or (d) a Voicemeeter-style virtual mixer dependency — each with its trade-offs, after stopping and reporting to the user.

---

## 11. Reproduce and paste back

```powershell
cd E:\projects\DuoSound\spike

# 1. Snapshot endpoints + adapter + LE probe
.\target\release\duosound-spike.exe list

# 2. Full Milestone 0A gate (interactive; ~20–25 min; needs 2 active Bluetooth Stereo outputs)
.\target\release\duosound-spike.exe gate
```

Before running `gate`:

- Connect/pair **both** sets of earbuds and confirm both appear as active **Stereo / Headphones** outputs in Settings → System → Sound → All sound devices (not only Hands-Free).
- Keep both earbuds awake, in range and wearing/in use for the whole 10 minutes (the AirPods Pro went `Unplugged` after 31 s in run 1).
- Make sure the laptop speakers are unmuted and audible for the control run (output B of experiment 2).
- Answer the human-observation prompts honestly; the tool now asks phase-2 and sync questions only if phase 2 actually played.

Outputs land in `E:\projects\DuoSound\spike\reports\`:

- `gate-summary-<timestamp>.txt` — **paste this back**
- `spike-two_bluetooth-<timestamp>.txt` and `.json` — **paste the .txt back**
- `spike-control_bluetooth_plus_non_bluetooth-<timestamp>.txt` and `.json` — **paste the .txt back**
- `gate-blocked-<timestamp>.txt` — written instead if fewer than two active Bluetooth Stereo endpoints exist

To rebuild the release binary after edits (GNU toolchain + shim):

```powershell
cd E:\projects\DuoSound\spike
$d = 'C:\Users\Noraj\AppData\Local\Temp\opencode\dlltool-only'
$env:Path = "$d;$env:USERPROFILE\.cargo\bin;$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;C:\Windows\System32;C:\Windows"
cargo build --release
```

---

## 12. Status after Milestones 2–8 (2026-12-21)

The gate outcome in §1 is **unchanged: CONDITIONAL GO (`VERIFIED-HW`, limited)**. The Tauri
application now implements device management, the dual-output shared-mode WASAPI engine,
loopback sharing with a hard feedback guard, per-output controls and the full UI/tray
(D-016). On this machine's endpoints (soundcore R50i + AirPods Pro, Realtek adapter/driver
1.9.1041.3002) the release app was observed over CDP to enumerate 33 endpoints (4 active:
2 Bluetooth Stereo, 2 non-Bluetooth), open both Bluetooth Stereo outputs as shared-mode
event-driven 48 kHz streams, render test-tone frames with 0 underruns, and start a
process-loopback capture of `chrome.exe` (`VERIFIED-HW` for stream/capture plumbing only).
**Audible playback, shared content, sync by ear, drift control on real clocks, device
removal mid-playback, auto-reconnect on real reconnect and tray menu interaction through
the Tauri app remain `UNVERIFIED`** — see `docs/TESTING.md` §3 (H-01…H-21). The Hands-Free
endpoints were still never opened. The ≥ 10-minute gate, phase 2 and valid control remain
open items closed only by the full interactive `duosound-spike gate` run (§11).
