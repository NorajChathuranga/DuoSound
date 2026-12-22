import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import {
  COMMANDS,
  type AboutInfo,
  type AppSettings,
  type AppStatus,
  type AudioDevicesView,
  type AudioDiagnostics,
  type AudioSourcesView,
  type AudioStatus,
  type CaptureRequest,
  type GateSummary,
  type LogInfo,
  type LogLevel,
  type OutputRole,
  type SelectionResult,
} from "../types/commands";
import { BACKEND_EVENT_NAME, type BackendEvent } from "../types/events";

/** Error shape returned by Rust commands (`AppError` in `src-tauri/src/error.rs`). */
export class BackendError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = "BackendError";
    this.code = code;
  }
}

/** Converts anything thrown by `invoke`, the browser or React into a `BackendError`. */
export function toBackendError(error: unknown): BackendError {
  if (error instanceof BackendError) {
    return error;
  }
  if (typeof error === "object" && error !== null) {
    const candidate = error as { code?: unknown; message?: unknown };
    if (typeof candidate.code === "string" && typeof candidate.message === "string") {
      return new BackendError(candidate.code, candidate.message);
    }
    if (typeof candidate.message === "string") {
      return new BackendError("backend_error", candidate.message);
    }
  }
  if (typeof error === "string") {
    return new BackendError("backend_error", error);
  }
  return new BackendError("unknown_error", "An unexpected error occurred.");
}

/** True when the page runs inside the Tauri WebView (not a plain browser tab). */
export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new BackendError(
      "not_in_tauri",
      "The DuoSound backend is only available inside the Tauri app. Start it with `npm run tauri dev` instead of opening the Vite URL in a browser.",
    );
  }
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw toBackendError(error);
  }
}

// --- Application / logging -------------------------------------------------

export function getAppStatus(): Promise<AppStatus> {
  return call<AppStatus>(COMMANDS.getAppStatus);
}

export function getGateSummary(): Promise<GateSummary> {
  return call<GateSummary>(COMMANDS.getGateSummary);
}

export function getAboutInfo(): Promise<AboutInfo> {
  return call<AboutInfo>(COMMANDS.getAboutInfo);
}

/** Sends the requested level to Rust, where it is validated before being applied. */
export function setLogLevel(level: LogLevel): Promise<LogInfo> {
  return call<LogInfo>(COMMANDS.setLogLevel, { level });
}

// --- Devices ---------------------------------------------------------------

export function getAudioDevices(): Promise<AudioDevicesView> {
  return call<AudioDevicesView>(COMMANDS.getAudioDevices);
}

export function refreshAudioDevices(): Promise<AudioDevicesView> {
  return call<AudioDevicesView>(COMMANDS.refreshAudioDevices);
}

/**
 * Validates and stores the selected outputs in Rust: one active endpoint
 * (earbuds only) or two distinct physical devices (two listeners). Bluetooth
 * Hands-Free (HFP) endpoints are rejected; only Stereo (A2DP) is accepted.
 */
export function setOutputSelection(
  outputA: string | null,
  outputB: string | null,
): Promise<SelectionResult> {
  return call<SelectionResult>(COMMANDS.setOutputSelection, { outputA, outputB });
}

// --- Audio engine ----------------------------------------------------------

export function getAudioStatus(): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.getAudioStatus);
}

export function getAvailableAudioSources(): Promise<AudioSourcesView> {
  return call<AudioSourcesView>(COMMANDS.getAvailableAudioSources);
}

export function startTestTone(options: {
  hz?: number;
  click?: boolean;
  target?: "both" | OutputRole;
} = {}): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.startTestTone, {
    hz: options.hz ?? 440,
    click: options.click ?? false,
    target: options.target ?? "both",
  });
}

export function stopTestTone(): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.stopTestTone);
}

export function startAudioSharing(request: CaptureRequest): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.startAudioSharing, { request });
}

export function stopAudioSharing(): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.stopAudioSharing);
}

export function setOutputVolume(role: OutputRole, volume: number): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.setOutputVolume, { role, volume });
}

export function setOutputMute(role: OutputRole, muted: boolean): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.setOutputMute, { role, muted });
}

export function setOutputDelay(role: OutputRole, delayMs: number): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.setOutputDelay, { role, delayMs });
}

export function setMasterVolume(volume: number): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.setMasterVolume, { volume });
}

export function getAudioDiagnostics(): Promise<AudioDiagnostics> {
  return call<AudioDiagnostics>(COMMANDS.getAudioDiagnostics);
}

// --- Application preferences ----------------------------------------------

export function getAppSettings(): Promise<AppSettings> {
  return call<AppSettings>(COMMANDS.getAppSettings);
}

export function setStartWithWindows(enabled: boolean): Promise<AppSettings> {
  return call<AppSettings>(COMMANDS.setStartWithWindows, { enabled });
}

export function setStartMinimized(enabled: boolean): Promise<AppSettings> {
  return call<AppSettings>(COMMANDS.setStartMinimized, { enabled });
}

export function setAutoReconnect(enabled: boolean): Promise<AppSettings> {
  return call<AppSettings>(COMMANDS.setAutoReconnect, { enabled });
}

/**
 * Enables or disables muting non-selected outputs that would keep leaking the
 * shared source while sharing. Returns the live audio status; the persisted
 * setting is read again with `getAppSettings`.
 */
export function setMuteLeakingOutputs(enabled: boolean): Promise<AudioStatus> {
  return call<AudioStatus>(COMMANDS.setMuteLeakingOutputs, { enabled });
}

/** Subscribes to the typed backend event channel. */
export function subscribeBackendEvents(
  handler: (event: BackendEvent) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return Promise.resolve(() => undefined);
  }
  return listen<BackendEvent>(BACKEND_EVENT_NAME, (event) => handler(event.payload));
}
