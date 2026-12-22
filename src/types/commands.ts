export type EvidenceLabel = "VERIFIED-HW" | "AUTOMATED" | "SIMULATED" | "UNVERIFIED";

export type LogLevel = "error" | "warn" | "info" | "debug" | "trace";

export type GateOutcome = "GO" | "CONDITIONAL GO" | "PIVOT";

export interface LogInfo {
  level: LogLevel;
  availableLevels: LogLevel[];
  logDir: string;
  filePattern: string;
  nonBlocking: boolean;
}

export interface AppStatus {
  appName: string;
  appVersion: string;
  tauriVersion: string;
  os: string;
  arch: string;
  milestone: string;
  milestoneStatus: string;
  gateOutcome: GateOutcome;
  gateEvidence: EvidenceLabel;
  audioEngineStatus: string;
  startedAt: string;
  uptimeSeconds: number;
  eventsEmitted: number;
  log: LogInfo;
}

export interface TestedHardware {
  machine: string;
  os: string;
  bluetoothAdapter: string;
  driver: string;
  endpoints: string[];
  provenDurationSeconds: number;
}

export interface GateSummary {
  outcome: GateOutcome;
  evidence: EvidenceLabel;
  recordedDate: string;
  recordedIn: string[];
  summary: string;
  testedHardware: TestedHardware;
  verifiedHighlights: string[];
  conditions: string[];
  unverified: string[];
  rerunCommand: string;
}

export interface EvidenceDefinition {
  label: EvidenceLabel;
  meaning: string;
}

export interface DocLink {
  label: string;
  path: string;
}

export interface AboutInfo {
  appName: string;
  appVersion: string;
  tauriVersion: string;
  description: string;
  os: string;
  arch: string;
  logDir: string;
  logFilePattern: string;
  evidenceLabels: EvidenceDefinition[];
  docs: DocLink[];
}

// ---------------------------------------------------------------------------
// Audio devices (Milestone 2)
// ---------------------------------------------------------------------------

export type EndpointState = "active" | "disabled" | "not_present" | "unplugged" | "unknown";

export type BusType = "bluetooth" | "bluetooth_le" | "usb" | "wired" | "virtual" | "unknown";

export type BtProfile = "stereo" | "hands_free";

export interface AudioDevice {
  id: string;
  name: string;
  adapterName: string;
  deviceDesc: string;
  state: EndpointState;
  stateRaw: number;
  isAvailable: boolean;
  isDefault: boolean;
  isDefaultConsole: boolean;
  isDefaultMultimedia: boolean;
  isDefaultCommunications: boolean;
  bus: BusType;
  busLabel: string;
  profile: BtProfile | null;
  profileLabel: string | null;
  containerId: string | null;
  enumerator: string;
  formFactor: number;
  formFactorName: string;
  sameContainerIds: string[];
  warnings: string[];
}

export interface ContainerGroup {
  containerId: string;
  endpointIds: string[];
  endpointNames: string[];
}

export interface Defaults {
  console: string | null;
  multimedia: string | null;
  communications: string | null;
}

export interface EndpointCounts {
  total: number;
  active: number;
  activeBluetoothStereo: number;
  activeBluetoothHandsFree: number;
  activeBluetoothLe: number;
  activeNonBluetooth: number;
}

export interface DeviceSnapshot {
  generatedAt: string;
  evidence: EvidenceLabel;
  endpoints: AudioDevice[];
  containerGroups: ContainerGroup[];
  defaults: Defaults;
  counts: EndpointCounts;
}

export interface OutputSelection {
  a: string | null;
  b: string | null;
}

export interface AudioDevicesView {
  snapshot: DeviceSnapshot;
  selection: OutputSelection;
  selectionWarnings: string[];
}

export interface SelectionResult {
  selection: OutputSelection;
  warnings: string[];
}

// ---------------------------------------------------------------------------
// Audio engine (Milestones 3, 4, 6)
// ---------------------------------------------------------------------------

export type OutputRole = "a" | "b";

export interface SourceSummary {
  kind: string;
  label: string;
  pid: number | null;
}

export interface OutputStatus {
  role: OutputRole;
  endpointId: string;
  endpointName: string;
  busLabel: string;
  profileLabel: string | null;
  started: boolean;
  finished: boolean;
  failed: boolean;
  active: boolean;
  volume: number;
  muted: boolean;
  delayMs: number;
  framesWritten: number;
  secondsRendered: number;
  underrunEvents: number;
  zeroFilledFrames: number;
  eventTimeouts: number;
  lateEvents: number;
  emptyEvents: number;
  writeErrors: number;
  waitErrors: number;
  maxGapMs: number;
  bufferFrames: number;
  bufferMs: number | null;
  streamLatencyMs: number | null;
  mmcssRegistered: boolean;
  requestedFormat: string;
  mixFormat: string | null;
  ringOccupancyFrames: number | null;
  ringOccupancyMs: number | null;
  ringPushedFrames: number | null;
  ringPoppedFrames: number | null;
  ringOverflowFrames: number | null;
  correctionPpm: number | null;
  resamplerRatio: number | null;
  emergencyDroppedFrames: number;
  deviceLost: boolean;
  peak: number;
  peakDb: number;
  error: string | null;
}

export interface CaptureStatus {
  kind: "system" | "process";
  description: string;
  pid: number | null;
  processName: string | null;
  systemEndpointId: string | null;
  systemEndpointName: string | null;
  started: boolean;
  finished: boolean;
  failed: boolean;
  active: boolean;
  packets: number;
  framesCaptured: number;
  secondsCaptured: number;
  silentPackets: number;
  discontinuityPackets: number;
  readErrors: number;
  waitErrors: number;
  bufferFrames: number;
  mmcssRegistered: boolean;
  requestedFormat: string;
  /** Session sample rate: the loopback source's native rate, else 48 kHz. */
  sampleRate: number;
  error: string | null;
}

export interface AudioStatus {
  running: boolean;
  sessionId: number | null;
  kind: "test_tone" | "sharing" | null;
  source: SourceSummary | null;
  startedAt: string | null;
  elapsedSeconds: number;
  selection: OutputSelection;
  selectionWarnings: string[];
  muteLeakingOutputs: boolean;
  leakMutedEndpoints: string[];
  masterVolume: number;
  outputs: OutputStatus[];
  capture: CaptureStatus | null;
  canonicalFormat: string;
  sampleRate: number;
  evidence: EvidenceLabel;
  evidenceNote: string;
  lastError: string | null;
}

export interface AudioDiagnostics {
  generatedAt: string;
  status: AudioStatus;
  lastSession: AudioStatus | null;
  engineError: string | null;
  ringCapacityFrames: number | null;
  driftTargetMs: number;
  canonicalFormat: string;
  sampleRate: number;
  channels: number;
  notes: string[];
  evidence: EvidenceLabel;
  evidenceNote: string;
}

// ---------------------------------------------------------------------------
// Capture sources (Milestone 5)
// ---------------------------------------------------------------------------

export interface AudioSourceInfo {
  id: string;
  kind: "system" | "process";
  pid: number | null;
  processName: string;
  displayName: string;
  endpointIds: string[];
  endpointNames: string[];
  sessionCount: number;
  activeSessions: number;
  capturesProcessTree: boolean;
  isSelf: boolean;
  blockedReason: string | null;
  warnings: string[];
}

export interface AudioSourcesView {
  generatedAt: string;
  selection: OutputSelection;
  defaultRenderEndpointId: string | null;
  defaultRenderEndpointName: string | null;
  sources: AudioSourceInfo[];
  error: string | null;
}

/** Serializable capture request sent to `start_audio_sharing`. */
export type CaptureRequest = { type: "system" } | { type: "process"; pid: number };

// ---------------------------------------------------------------------------
// Application preferences (Milestone 7)
// ---------------------------------------------------------------------------

export interface AppSettings {
  startWithWindows: boolean;
  startMinimized: boolean;
  autoReconnect: boolean;
  muteLeakingOutputs: boolean;
  theme: string;
  preferredSelection: OutputSelection;
  lastSource: CaptureRequest | null;
  settingsPath: string;
  startupCommand: string;
}

/** Command names exposed by the Rust backend. Keep in sync with `src-tauri/src/commands.rs`. */
export const COMMANDS = {
  getAppStatus: "get_app_status",
  getGateSummary: "get_gate_summary",
  getAboutInfo: "get_about_info",
  getAudioDevices: "get_audio_devices",
  refreshAudioDevices: "refresh_audio_devices",
  setOutputSelection: "set_output_selection",
  getAudioStatus: "get_audio_status",
  getAvailableAudioSources: "get_available_audio_sources",
  startTestTone: "start_test_tone",
  stopTestTone: "stop_test_tone",
  startAudioSharing: "start_audio_sharing",
  stopAudioSharing: "stop_audio_sharing",
  setOutputVolume: "set_output_volume",
  setOutputMute: "set_output_mute",
  setOutputDelay: "set_output_delay",
  setMasterVolume: "set_master_volume",
  getAudioDiagnostics: "get_audio_diagnostics",
  getAppSettings: "get_app_settings",
  setStartWithWindows: "set_start_with_windows",
  setStartMinimized: "set_start_minimized",
  setAutoReconnect: "set_auto_reconnect",
  setMuteLeakingOutputs: "set_mute_leaking_outputs",
  setLogLevel: "set_log_level",
} as const;
