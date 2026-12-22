import { useCallback, useEffect, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Clock,
  Info,
  Play,
  RefreshCw,
  ShieldAlert,
  SlidersHorizontal,
  Speaker,
  Square,
  Volume2,
  VolumeX,
} from "lucide-react";

import { Badge } from "../components/Badge";
import { Button } from "../components/Button";
import { Card } from "../components/Card";
import { EvidenceBadge } from "../components/EvidenceBadge";
import { LevelMeter } from "../components/LevelMeter";
import { LoadingState } from "../components/LoadingState";
import { PageHeader } from "../components/PageHeader";
import { StatusRow } from "../components/StatusRow";
import { useErrorReporter } from "../context/ErrorContext";
import { useAudioDevices } from "../hooks/useAudioDevices";
import { useAudioStatus } from "../hooks/useAudioStatus";
import { useBackendEvents } from "../hooks/useBackendEvents";
import {
  getAudioDiagnostics,
  getAvailableAudioSources,
  setMasterVolume,
  setOutputDelay,
  setOutputMute,
  setOutputVolume,
  startAudioSharing,
  stopAudioSharing,
} from "../services/backend";
import type {
  AudioDiagnostics,
  AudioSourceInfo,
  AudioSourcesView,
  CaptureRequest,
  OutputRole,
  OutputStatus,
} from "../types/commands";
import type { PageId } from "../types/navigation";

function formatSeconds(seconds: number): string {
  if (!Number.isFinite(seconds)) return "—";
  const total = Math.max(0, seconds);
  if (total < 60) return `${total.toFixed(1)} s`;
  const minutes = Math.floor(total / 60);
  const rest = Math.floor(total % 60);
  if (minutes < 60) return `${minutes}m ${rest}s`;
  const hours = Math.floor(minutes / 60);
  return `${hours}h ${minutes % 60}m`;
}

function formatMs(value: number | null | undefined, digits = 1): string {
  return value == null || !Number.isFinite(value) ? "—" : `${value.toFixed(digits)} ms`;
}

function SourceOption({
  source,
  checked,
  selected,
  onSelect,
}: {
  source: AudioSourceInfo;
  checked: boolean;
  selected: boolean;
  onSelect: () => void;
}) {
  const blocked = source.blockedReason != null;
  const isSystem = source.kind === "system";
  return (
    <label
      className={`flex items-start gap-3 rounded-lg border px-4 py-3 transition-colors ${
        blocked
          ? "cursor-not-allowed border-slate-800/60 bg-slate-950/30"
          : selected
            ? "cursor-pointer border-sky-500/60 bg-sky-500/5"
            : "cursor-pointer border-slate-800 bg-slate-950/40 hover:border-slate-700"
      }`}
    >
      <input
        type="radio"
        name="share-source"
        value={source.id}
        checked={checked}
        disabled={blocked}
        onChange={onSelect}
        className="mt-1 h-4 w-4 shrink-0 accent-sky-500"
      />
      <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-slate-700 bg-slate-900 text-xs font-semibold uppercase text-slate-300">
        {isSystem ? <Speaker className="h-4 w-4" aria-hidden="true" /> : source.processName.slice(0, 2)}
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-1.5">
          <span className={`text-sm font-medium ${blocked ? "text-slate-400" : "text-slate-100"}`}>
            {source.displayName}
          </span>
          {isSystem ? (
            <Badge tone="info">System loopback</Badge>
          ) : (
            <Badge tone="neutral">Process tree</Badge>
          )}
          {source.activeSessions > 0 && <Badge tone="success">Active session</Badge>}
          {source.isSelf && <Badge tone="danger">DuoSound</Badge>}
          {blocked && <Badge tone="danger">Blocked</Badge>}
        </div>
        <p className="mt-1 text-xs text-slate-400">
          {isSystem ? (
            <>Everything playing on the Windows default output.</>
          ) : (
            <>
              <span className="font-mono">{source.processName}</span> · PID{" "}
              <span className="font-mono">{source.pid ?? "—"}</span> · {source.sessionCount} session
              {source.sessionCount === 1 ? "" : "s"} ({source.activeSessions} active)
            </>
          )}
        </p>
        {source.endpointNames.length > 0 && (
          <p className="mt-0.5 text-xs text-slate-500">
            Playing on: {source.endpointNames.join(", ")}
          </p>
        )}
        {source.blockedReason && (
          <p className="mt-2 flex items-start gap-1.5 text-xs leading-relaxed text-rose-300">
            <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{source.blockedReason}</span>
          </p>
        )}
        {source.warnings.length > 0 && (
          <ul className="mt-2 space-y-1">
            {source.warnings.map((warning) => (
              <li key={warning} className="flex items-start gap-1.5 text-xs text-amber-300">
                <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                <span>{warning}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
    </label>
  );
}

function OutputControlCard({
  role,
  output,
  volumePercent,
  delayMs,
  onVolume,
  onDelay,
  onMute,
}: {
  role: OutputRole;
  output: OutputStatus | null;
  volumePercent: number;
  delayMs: number;
  onVolume: (percent: number) => void;
  onDelay: (ms: number) => void;
  onMute: () => void;
}) {
  const letter = role.toUpperCase();
  if (!output) {
    return (
      <div className="rounded-lg border border-dashed border-slate-700 bg-slate-950/30 px-4 py-4">
        <p className="text-sm font-semibold text-slate-200">Output {letter}</p>
        <p className="mt-1 text-xs text-slate-400">
          Not selected. Choose an active endpoint for output {letter} on the Audio Devices page.
        </p>
      </div>
    );
  }
  const sliderId = `volume-${role}`;
  const delayId = `delay-${role}`;
  return (
    <div className="rounded-lg border border-slate-800 bg-slate-950/40 px-4 py-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <p className="text-sm font-semibold text-slate-100">
            Output {letter} — <span className="font-normal text-slate-300">{output.endpointName}</span>
          </p>
          <div className="mt-1 flex flex-wrap items-center gap-1.5">
            <Badge tone="neutral">{output.busLabel}</Badge>
            {output.profileLabel && <Badge tone="info">{output.profileLabel}</Badge>}
            {output.active && <Badge tone="success">Rendering</Badge>}
            {output.failed && <Badge tone="danger">Failed</Badge>}
            {output.deviceLost && <Badge tone="warning">Endpoint lost</Badge>}
            {output.muted && <Badge tone="warning">Muted</Badge>}
          </div>
        </div>
        <Button
          variant="secondary"
          className="px-2.5 py-1 text-xs"
          onClick={onMute}
          aria-pressed={output.muted}
          aria-label={output.muted ? `Unmute output ${letter}` : `Mute output ${letter}`}
          icon={
            output.muted ? (
              <VolumeX className="h-4 w-4" aria-hidden="true" />
            ) : (
              <Volume2 className="h-4 w-4" aria-hidden="true" />
            )
          }
        >
          {output.muted ? "Unmute" : "Mute"}
        </Button>
      </div>

      <div className="mt-4">
        <div className="flex items-center justify-between text-xs text-slate-400">
          <label htmlFor={sliderId}>Listener volume</label>
          <span className="font-mono text-slate-200">{volumePercent}%</span>
        </div>
        <input
          id={sliderId}
          type="range"
          min={0}
          max={100}
          step={1}
          value={volumePercent}
          onChange={(event) => onVolume(Number(event.target.value))}
          className="mt-1.5 w-full accent-sky-500"
        />
      </div>

      <div className="mt-3">
        <div className="flex items-center justify-between text-xs text-slate-400">
          <label htmlFor={delayId}>Manual delay</label>
          <span className="font-mono text-slate-200">{delayMs} ms</span>
        </div>
        <input
          id={delayId}
          type="range"
          min={0}
          max={500}
          step={5}
          value={delayMs}
          onChange={(event) => onDelay(Number(event.target.value))}
          className="mt-1.5 w-full accent-sky-500"
        />
      </div>

      <div className="mt-4">
        <LevelMeter
          peak={output.peak}
          peakDb={output.peakDb}
          label={`Output ${letter} activity`}
        />
      </div>

      <dl className="mt-4 text-xs">
        <StatusRow label="Rendered" value={`${formatSeconds(output.secondsRendered)}${output.framesWritten ? ` · ${output.framesWritten.toLocaleString()} frames` : ""}`} />
        <StatusRow
          label="Drift control"
          value={
            output.correctionPpm == null
              ? "Idle (not feeding from capture)"
              : `${output.correctionPpm >= 0 ? "+" : ""}${output.correctionPpm.toFixed(1)} ppm · ratio ${(output.resamplerRatio ?? 1).toFixed(5)}`
          }
        />
        <StatusRow
          label="Ring occupancy"
          value={
            output.ringOccupancyMs == null
              ? "—"
              : `${formatMs(output.ringOccupancyMs)} (${output.ringOccupancyFrames} frames)`
          }
        />
        <StatusRow
          label="Buffer / stream latency"
          value={`${output.bufferMs != null ? formatMs(output.bufferMs) : "—"} buffer · ${formatMs(output.streamLatencyMs, 2)} reported`}
        />
        <StatusRow
          label="Recovery counters"
          value={`${output.underrunEvents} underruns · ${output.zeroFilledFrames} zero-filled · ${output.emergencyDroppedFrames} dropped · overflow ${output.ringOverflowFrames ?? 0}`}
        />
        <StatusRow
          label="MMCSS / format"
          value={`${output.mmcssRegistered ? "Pro Audio" : "not registered"} · requested ${output.requestedFormat}`}
        />
        {output.mixFormat && <StatusRow label="Endpoint mix format" value={output.mixFormat} mono />}
      </dl>
      {output.error && (
        <p className="mt-3 flex items-start gap-1.5 rounded-md border border-rose-500/30 bg-rose-950/30 px-3 py-2 text-xs text-rose-200">
          <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{output.error}</span>
        </p>
      )}
    </div>
  );
}

export function AudioSharingPage({ onNavigate }: { onNavigate?: (page: PageId) => void }) {
  const { reportError } = useErrorReporter();
  const devices = useAudioDevices();
  const { status, loading: statusLoading, applyStatus, reload: reloadStatus } = useAudioStatus();

  const [sourcesView, setSourcesView] = useState<AudioSourcesView | null>(null);
  const [sourcesLoading, setSourcesLoading] = useState(true);
  const [sourcesError, setSourcesError] = useState<unknown>(null);
  const [selectedSourceId, setSelectedSourceId] = useState("");
  const [busy, setBusy] = useState<"start" | "stop" | null>(null);
  const [diagnostics, setDiagnostics] = useState<AudioDiagnostics | null>(null);
  const [diagnosticsLoading, setDiagnosticsLoading] = useState(false);
  const [pendingVolumes, setPendingVolumes] = useState<Partial<Record<OutputRole, number>>>({});
  const [pendingDelays, setPendingDelays] = useState<Partial<Record<OutputRole, number>>>({});
  const [pendingMaster, setPendingMaster] = useState<number | undefined>(undefined);

  const loadSources = useCallback(async () => {
    setSourcesLoading(true);
    try {
      const next = await getAvailableAudioSources();
      setSourcesView(next);
      setSourcesError(null);
      setSelectedSourceId((previous) => {
        if (previous && next.sources.some((source) => source.id === previous)) {
          return previous;
        }
        const firstPlayable = next.sources.find((source) => source.blockedReason == null);
        return firstPlayable ? firstPlayable.id : "";
      });
    } catch (cause) {
      setSourcesError(cause);
    } finally {
      setSourcesLoading(false);
    }
  }, []);

  const loadDiagnostics = useCallback(async () => {
    setDiagnosticsLoading(true);
    try {
      setDiagnostics(await getAudioDiagnostics());
    } catch (cause) {
      reportError(cause, "Could not load audio diagnostics");
    } finally {
      setDiagnosticsLoading(false);
    }
  }, [reportError]);

  useEffect(() => {
    void loadSources();
    void loadDiagnostics();
  }, [loadSources, loadDiagnostics]);

  const selection = devices.view?.selection ?? status?.selection ?? { a: null, b: null };
  const selectionKey = `${selection.a ?? ""}|${selection.b ?? ""}`;
  const lastSelectionKey = useRef<string | null>(null);
  const firstSourcesLoad = useRef(true);
  useEffect(() => {
    if (firstSourcesLoad.current) {
      firstSourcesLoad.current = false;
      lastSelectionKey.current = selectionKey;
      return;
    }
    if (lastSelectionKey.current === selectionKey) return;
    lastSelectionKey.current = selectionKey;
    void loadSources();
    void reloadStatus();
    void loadDiagnostics();
  }, [selectionKey, loadSources, reloadStatus, loadDiagnostics]);

  // Refresh the source list when a running sharing session ends, because the
  // feedback-guard verdicts and active session counts may have changed.
  const wasRunning = useRef(false);
  const running = !!status?.running;
  useEffect(() => {
    if (wasRunning.current && !running) {
      void loadSources();
      void loadDiagnostics();
    }
    wasRunning.current = running;
  }, [running, loadSources, loadDiagnostics]);

  useBackendEvents(
    useCallback(
      (event) => {
        if (event.type === "output-selection-changed") {
          void loadSources();
        }
      },
      [loadSources],
    ),
  );

  const selectionComplete = !!selection.a || !!selection.b;
  const selectedRoles = (["a", "b"] as OutputRole[]).filter((role) => !!selection[role]);
  const sharingRunning = running && status?.kind === "sharing";
  const toneRunning = running && status?.kind === "test_tone";
  const selectedSource = sourcesView?.sources.find((source) => source.id === selectedSourceId) ?? null;
  const canStart =
    !!selectedSource &&
    selectedSource.blockedReason == null &&
    !running &&
    selectionComplete &&
    busy == null;

  const startSharing = async () => {
    if (!selectedSource) return;
    const request: CaptureRequest =
      selectedSource.kind === "system" || selectedSource.pid == null
        ? { type: "system" }
        : { type: "process", pid: selectedSource.pid };
    setBusy("start");
    try {
      const next = await startAudioSharing(request);
      applyStatus(next);
      void loadDiagnostics();
    } catch (cause) {
      reportError(cause, "Could not start audio sharing");
    } finally {
      setBusy(null);
    }
  };

  const stopSharing = async () => {
    setBusy("stop");
    try {
      const next = await stopAudioSharing();
      applyStatus(next);
      void loadDiagnostics();
    } catch (cause) {
      reportError(cause, "Could not stop audio sharing");
    } finally {
      setBusy(null);
    }
  };

  const outputFor = (role: OutputRole): OutputStatus | null =>
    status?.outputs.find((output) => output.role === role) ?? null;

  const changeVolume = (role: OutputRole, percent: number) => {
    setPendingVolumes((previous) => ({ ...previous, [role]: percent }));
    void setOutputVolume(role, percent / 100)
      .then(applyStatus)
      .catch((cause) => reportError(cause, `Could not change output ${role.toUpperCase()} volume`))
      .finally(() =>
        setPendingVolumes((previous) => {
          if (previous[role] !== percent) return previous;
          const next = { ...previous };
          delete next[role];
          return next;
        }),
      );
  };

  const changeDelay = (role: OutputRole, ms: number) => {
    const clamped = Math.min(500, Math.max(0, Math.round(ms)));
    setPendingDelays((previous) => ({ ...previous, [role]: clamped }));
    void setOutputDelay(role, clamped)
      .then(applyStatus)
      .catch((cause) => reportError(cause, `Could not change output ${role.toUpperCase()} delay`))
      .finally(() =>
        setPendingDelays((previous) => {
          if (previous[role] !== clamped) return previous;
          const next = { ...previous };
          delete next[role];
          return next;
        }),
      );
  };

  const toggleMute = (role: OutputRole) => {
    const output = outputFor(role);
    if (!output) return;
    void setOutputMute(role, !output.muted)
      .then(applyStatus)
      .catch((cause) => reportError(cause, `Could not change output ${role.toUpperCase()} mute`));
  };

  const changeMaster = (percent: number) => {
    setPendingMaster(percent);
    void setMasterVolume(percent / 100)
      .then(applyStatus)
      .catch((cause) => reportError(cause, "Could not change the master volume"))
      .finally(() => setPendingMaster((previous) => (previous === percent ? undefined : previous)));
  };

  const outputs = status?.outputs ?? [];
  const systemSources = sourcesView?.sources.filter((source) => source.kind === "system") ?? [];
  const processSources = sourcesView?.sources.filter((source) => source.kind !== "system") ?? [];
  const selectionWarnings = status?.selectionWarnings ?? devices.view?.selectionWarnings ?? [];

  return (
    <div>
      <PageHeader
        title="Audio Sharing"
        description="Share one app or the whole default output to your selected listener output(s). Feedback guards run in Rust before any endpoint is opened."
        actions={
          <>
            {status && <EvidenceBadge label={status.evidence} />}
            <Button
              onClick={() => {
                void loadSources();
                void loadDiagnostics();
              }}
              disabled={sourcesLoading}
              icon={<RefreshCw className={`h-4 w-4 ${sourcesLoading ? "animate-spin" : ""}`} aria-hidden="true" />}
            >
              {sourcesLoading ? "Scanning…" : "Refresh sources"}
            </Button>
          </>
        }
      />

      {!selectionComplete && (
        <div className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-amber-500/40 bg-amber-950/30 px-4 py-3 text-sm text-amber-100">
          <span className="flex items-start gap-2">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" aria-hidden="true" />
            Choose at least one output on the Audio Devices page before starting a sharing session.
          </span>
          {onNavigate && (
            <Button variant="secondary" onClick={() => onNavigate("devices")}>
              Open Audio Devices
            </Button>
          )}
        </div>
      )}

      {toneRunning && (
        <div className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-sky-500/40 bg-sky-950/30 px-4 py-3 text-sm text-sky-100">
          <span className="flex items-start gap-2">
            <Info className="mt-0.5 h-4 w-4 shrink-0 text-sky-400" aria-hidden="true" />
            A test tone is running. Stop it on the Dashboard before starting a sharing session.
          </span>
          {onNavigate && (
            <Button variant="secondary" onClick={() => onNavigate("dashboard")}>
              Open Dashboard
            </Button>
          )}
        </div>
      )}

      {status?.evidenceNote && (
        <p className="mb-5 flex items-start gap-2 rounded-lg border border-slate-800 bg-slate-900/50 px-4 py-2.5 text-xs leading-relaxed text-slate-400">
          <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-slate-500" aria-hidden="true" />
          <span>
            <span className="font-semibold text-slate-300">Evidence note:</span> {status.evidenceNote}
          </span>
        </p>
      )}

      <div className="grid gap-5">
        <Card
          title="1 · Pick a source"
          description="Only processes that currently own an audio session on an active playback endpoint are listed."
          icon={<Play className="h-5 w-5" aria-hidden="true" />}
          actions={
            sharingRunning ? (
              <Button
                variant="secondary"
                onClick={() => void stopSharing()}
                disabled={busy != null}
                icon={<Square className="h-4 w-4" aria-hidden="true" />}
              >
                {busy === "stop" ? "Stopping…" : "Stop sharing"}
              </Button>
            ) : (
              <Button
                variant="primary"
                onClick={() => void startSharing()}
                disabled={!canStart}
                icon={<Play className="h-4 w-4" aria-hidden="true" />}
              >
                {busy === "start" ? "Starting…" : "Start sharing"}
              </Button>
            )
          }
        >
          {sourcesLoading && !sourcesView ? (
            <LoadingState label="Scanning audio sessions…" />
          ) : sourcesView ? (
            <>
              {sourcesView.error && (
                <p className="mb-3 flex items-start gap-2 rounded-md border border-amber-500/30 bg-amber-950/30 px-3 py-2 text-xs text-amber-200">
                  <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  <span>{sourcesView.error}</span>
                </p>
              )}
              {sourcesError != null && (
                <p className="mb-3 text-xs text-rose-300">
                  {sourcesError instanceof Error ? sourcesError.message : String(sourcesError)}
                </p>
              )}
              <fieldset>
                <legend className="text-xs font-medium uppercase tracking-wider text-slate-500">
                  System output
                </legend>
                <div className="mt-2 space-y-2">
                  {systemSources.map((source) => (
                    <SourceOption
                      key={source.id}
                      source={source}
                      checked={selectedSourceId === source.id}
                      selected={selectedSourceId === source.id}
                      onSelect={() => setSelectedSourceId(source.id)}
                    />
                  ))}
                </div>
              </fieldset>

              <fieldset className="mt-5">
                <legend className="text-xs font-medium uppercase tracking-wider text-slate-500">
                  Applications with audio sessions ({processSources.length})
                </legend>
                {processSources.length === 0 ? (
                  <p className="mt-2 rounded-lg border border-dashed border-slate-700 px-4 py-3 text-xs text-slate-400">
                    No application currently has an audio session on an active playback endpoint. Play
                    something in an app and refresh — or share the system output above.
                  </p>
                ) : (
                  <div className="mt-2 space-y-2">
                    {processSources.map((source) => (
                      <SourceOption
                        key={source.id}
                        source={source}
                        checked={selectedSourceId === source.id}
                        selected={selectedSourceId === source.id}
                        onSelect={() => setSelectedSourceId(source.id)}
                      />
                    ))}
                  </div>
                )}
              </fieldset>

              {selectedSource?.blockedReason && (
                <p className="mt-3 flex items-start gap-2 rounded-md border border-rose-500/30 bg-rose-950/30 px-3 py-2 text-xs text-rose-200">
                  <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  <span>{selectedSource.blockedReason}</span>
                </p>
              )}
              {!selectedSource && !sourcesLoading && (
                <p className="mt-3 text-xs text-slate-400">
                  Select a source above to enable sharing.
                </p>
              )}

              {sharingRunning && status && (
                <div className="mt-4 rounded-lg border border-emerald-500/30 bg-emerald-950/20 px-4 py-3">
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone="success">Sharing</Badge>
                    <span className="text-sm text-slate-200">{status.source?.label ?? "Captured audio"}</span>
                  </div>
                  <p className="mt-1 text-xs text-slate-400">
                    Elapsed {formatSeconds(status.elapsedSeconds)} · started{" "}
                    <span className="font-mono">{status.startedAt ?? "—"}</span>
                    {status.capture && (
                      <>
                        {" "}
                        · capture {formatSeconds(status.capture.secondsCaptured)} · {status.capture.packets}{" "}
                        packets · {status.capture.silentPackets} silent · {status.capture.readErrors} read
                        errors
                      </>
                    )}
                  </p>
                </div>
              )}
            </>
          ) : (
            <p className="text-sm text-rose-300">Source enumeration did not return any data.</p>
          )}
          <p className="mt-4 text-xs leading-relaxed text-slate-500">
            Sources are attributed to their top-level process so browser helper processes are captured as
            one browser tree. System loopback records everything on the default output — including
            notifications and other apps. DRM-protected playback may be captured as silence; that is a
            Windows loopback limitation, not a DuoSound setting. Process icons are not extracted in this
            build.
          </p>
        </Card>

        <Card
          title="2 · Mixer and per-listener controls"
          description="Gains, mute and delay are applied per output thread with smoothing; values persist between sessions."
          icon={<SlidersHorizontal className="h-5 w-5" aria-hidden="true" />}
          actions={statusLoading && !status ? <LoadingState label="Loading controls…" /> : undefined}
        >
          {status ? (
            <>
              <div className="mb-4 rounded-lg border border-slate-800 bg-slate-950/40 px-4 py-3">
                <div className="flex items-center justify-between text-xs text-slate-400">
                  <label htmlFor="master-volume">Master volume (selected outputs)</label>
                  <span className="font-mono text-slate-200">{pendingMaster ?? Math.round(status.masterVolume * 100)}%</span>
                </div>
                <input
                  id="master-volume"
                  type="range"
                  min={0}
                  max={100}
                  step={1}
                  value={pendingMaster ?? Math.round(status.masterVolume * 100)}
                  onChange={(event) => changeMaster(Number(event.target.value))}
                  className="mt-1.5 w-full accent-sky-500"
                />
                <p className="mt-1 text-[11px] text-slate-500">
                  Effective gain per output = listener volume × master volume, or zero while muted.
                </p>
              </div>
              <div className="grid gap-4 xl:grid-cols-2">
                {selectedRoles.length === 0 ? (
                  <p className="text-sm text-slate-400 xl:col-span-2">
                    No output is selected yet. Pick one on the Audio Devices page to show its
                    controls here.
                  </p>
                ) : (
                  selectedRoles.map((role) => {
                    const output = outputFor(role);
                    const volumePercent =
                      pendingVolumes[role] ?? (output ? Math.round(output.volume * 100) : 0);
                    const delayMs = pendingDelays[role] ?? output?.delayMs ?? 0;
                    return (
                      <OutputControlCard
                        key={role}
                        role={role}
                        output={output}
                        volumePercent={volumePercent}
                        delayMs={delayMs}
                        onVolume={(percent) => changeVolume(role, percent)}
                        onDelay={(ms) => changeDelay(role, ms)}
                        onMute={() => toggleMute(role)}
                      />
                    );
                  })
                )}
              </div>
              <p className="mt-3 flex items-start gap-2 text-xs leading-relaxed text-slate-500">
                <Activity className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                <span>
                  Activity meters show the peak sample magnitude computed on each output thread and
                  published about 30 times per second. Reported buffer and stream latencies are WASAPI
                  software figures; DuoSound does not know the true in-ear latency of any earbud.
                </span>
              </p>
            </>
          ) : (
            <p className="text-sm text-slate-400">Audio status is unavailable.</p>
          )}
        </Card>

        {(selectionWarnings.length > 0 ||
          status?.capture?.kind === "system" ||
          (status?.leakMutedEndpoints.length ?? 0) > 0 ||
          (status?.muteLeakingOutputs && sharingRunning)) && (
          <Card
            title="Leakage and feedback warnings"
            icon={<ShieldAlert className="h-5 w-5" aria-hidden="true" />}
          >
            <ul className="space-y-2 text-sm">
              {selectionWarnings.map((warning) => (
                <li key={warning} className="flex items-start gap-2 text-amber-200">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
                  <span>{warning}</span>
                </li>
              ))}
              {status?.capture?.kind === "system" && (
                <li className="flex items-start gap-2 text-amber-200">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
                  <span>
                    System loopback captures every sound on the Windows default output
                    {status.capture.systemEndpointName ? ` ("${status.capture.systemEndpointName}")` : ""}
                    , including notifications and other apps. Share a specific application to avoid
                    leaking unrelated audio to your selected output(s).
                  </span>
                </li>
              )}
              {(status?.leakMutedEndpoints.length ?? 0) > 0 && (
                <li className="flex items-start gap-2 text-emerald-200">
                  <Info className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
                  <span>
                    Muted for this sharing session because they would keep playing the shared
                    source: {status?.leakMutedEndpoints.join(", ")}. They are restored
                    automatically when sharing stops.
                  </span>
                </li>
              )}
              {status?.muteLeakingOutputs && sharingRunning && (
                <li className="flex items-start gap-2 text-xs leading-relaxed text-slate-400">
                  <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  <span>
                    Non-selected outputs that would leak the shared source (for example PC
                    speakers while sharing to Bluetooth earbuds only) are muted with the
                    documented Windows endpoint mute when sharing starts and restored when it
                    stops. You can turn this off with &ldquo;Mute other outputs while
                    sharing&rdquo; in Settings.
                  </span>
                </li>
              )}
            </ul>
          </Card>
        )}

        <Card
          title="3 · Session diagnostics"
          description="Software counters from the render and capture threads. Useful for troubleshooting; not a measurement of in-ear latency."
          icon={<Clock className="h-5 w-5" aria-hidden="true" />}
          actions={
            <Button
              onClick={() => void loadDiagnostics()}
              disabled={diagnosticsLoading}
              icon={<RefreshCw className={`h-4 w-4 ${diagnosticsLoading ? "animate-spin" : ""}`} aria-hidden="true" />}
            >
              {diagnosticsLoading ? "Loading…" : "Load diagnostics"}
            </Button>
          }
        >
          {diagnostics ? (
            <div className="grid gap-5 lg:grid-cols-2">
              <div>
                <dl>
                  <StatusRow label="Generated" value={diagnostics.generatedAt} mono />
                  <StatusRow label="Canonical format" value={diagnostics.canonicalFormat} />
                  <StatusRow
                    label="Ring capacity / drift target"
                    value={`${diagnostics.ringCapacityFrames?.toLocaleString() ?? "—"} frames · ${diagnostics.driftTargetMs.toFixed(0)} ms`}
                  />
                  <StatusRow label="Engine error" value={diagnostics.engineError ?? "None"} />
                  <StatusRow label="Evidence" value={<EvidenceBadge label={diagnostics.evidence} />} />
                </dl>
                <p className="mt-3 text-xs leading-relaxed text-slate-400">{diagnostics.evidenceNote}</p>
              </div>
              <div>
                {outputs.length > 0 && (
                  <div className="space-y-1.5">
                    {outputs.map((output) => (
                      <p key={output.role} className="flex items-center justify-between gap-3 text-xs text-slate-300">
                        <span>
                          Output {output.role.toUpperCase()} · {output.endpointName}
                        </span>
                        <span className="font-mono text-slate-400">
                          {output.underrunEvents} underruns · {output.eventTimeouts} timeouts ·{" "}
                          {output.lateEvents} late · max gap {output.maxGapMs} ms
                        </span>
                      </p>
                    ))}
                  </div>
                )}
                {diagnostics.notes.length > 0 && (
                  <ul className="mt-4 space-y-1.5 text-xs text-slate-400">
                    {diagnostics.notes.map((note) => (
                      <li key={note} className="flex items-start gap-2">
                        <span className="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-slate-500" />
                        <span>{note}</span>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            </div>
          ) : (
            <p className="text-sm text-slate-400">No diagnostics loaded yet.</p>
          )}
        </Card>
      </div>
    </div>
  );
}
