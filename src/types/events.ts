import type { AudioStatus, DeviceSnapshot, LogLevel, OutputSelection } from "./commands";

/** Tauri event channel used for every backend-to-frontend event. */
export const BACKEND_EVENT_NAME = "backend-event";

export interface BackendReadyPayload {
  startedAt: string;
  version: string;
  logDir: string;
  logFilePattern: string;
}

export interface LogLevelChangedPayload {
  previous: LogLevel;
  current: LogLevel;
  changedAt: string;
}

export interface DevicesChangedPayload {
  reason: "initial" | "notification" | "manual";
  changedAt: string;
  snapshot: DeviceSnapshot;
}

export interface OutputSelectionChangedPayload {
  selection: OutputSelection;
  warnings: string[];
  changedAt: string;
}

export interface AudioStatsPayload {
  status: AudioStatus;
}

export interface OutputFailedPayload {
  output: string;
  endpointId: string;
  endpointName: string;
  reason: string;
  failedAt: string;
}

export interface SourceEndedPayload {
  source: string;
  reason: string;
  endedAt: string;
}

/** Typed events emitted by Rust. Keep in sync with `src-tauri/src/events.rs`. */
export type BackendEvent =
  | { type: "backend-ready"; payload: BackendReadyPayload }
  | { type: "log-level-changed"; payload: LogLevelChangedPayload }
  | { type: "devices-changed"; payload: DevicesChangedPayload }
  | { type: "output-selection-changed"; payload: OutputSelectionChangedPayload }
  | { type: "audio-stats"; payload: AudioStatsPayload }
  | { type: "output-failed"; payload: OutputFailedPayload }
  | { type: "source-ended"; payload: SourceEndedPayload };
