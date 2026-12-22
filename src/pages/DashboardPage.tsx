import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  AlertCircle,
  CheckCircle2,
  Clock,
  FileText,
  Gauge,
  ListChecks,
  Play,
  RefreshCw,
  Server,
  Share2,
  Speaker,
  Square,
  Terminal,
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
import { MILESTONES } from "../data/milestones";
import { useAudioDevices } from "../hooks/useAudioDevices";
import { useAudioStatus } from "../hooks/useAudioStatus";
import {
  getAppSettings,
  startAudioSharing,
  startTestTone,
  stopAudioSharing,
  stopTestTone,
  toBackendError,
} from "../services/backend";
import type {
  AppSettings,
  AppStatus,
  AudioStatus,
  GateSummary,
  OutputRole,
} from "../types/commands";
import type { PageId } from "../types/navigation";

interface Props {
  status: AppStatus | null;
  gate: GateSummary | null;
  loading: boolean;
  error: unknown;
  onRefresh: () => Promise<void>;
  onNavigate?: (page: PageId) => void;
}

function formatUptime(totalSeconds: number): string {
  const seconds = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  return [h, m, s].map((part) => String(part).padStart(2, "0")).join(":");
}

function gateTone(outcome: GateSummary["outcome"]) {
  return outcome === "GO" ? "success" : outcome === "CONDITIONAL GO" ? "warning" : "danger";
}

export function DashboardPage({ status, gate, loading, error, onRefresh, onNavigate }: Props) {
  const { reportError } = useErrorReporter();
  const audio = useAudioStatus();
  const devices = useAudioDevices();
  const [tick, setTick] = useState(0);
  const [hzInput, setHzInput] = useState("440");
  const [target, setTarget] = useState<"both" | OutputRole>("both");
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [appSettings, setAppSettings] = useState<AppSettings | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  useEffect(() => {
    setTick(0);
  }, [status?.uptimeSeconds]);

  useEffect(() => {
    const timer = window.setInterval(() => setTick((value) => value + 1), 1000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    let cancelled = false;
    getAppSettings()
      .then((settings) => {
        if (!cancelled) setAppSettings(settings);
      })
      .catch(() => {
        // Non-critical for the dashboard: the sharing shortcut stays disabled.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const refreshAll = useCallback(async () => {
    setRefreshing(true);
    try {
      await Promise.all([onRefresh(), audio.reload(), devices.reload()]);
    } finally {
      setRefreshing(false);
    }
  }, [onRefresh, audio, devices]);

  const run = async (label: string, errorTitle: string, action: () => Promise<AudioStatus>) => {
    setBusyAction(label);
    try {
      audio.applyStatus(await action());
    } catch (cause) {
      reportError(cause, errorTitle);
    } finally {
      setBusyAction(null);
    }
  };

  const backendError = error ? toBackendError(error) : null;
  const live = audio.status;
  const running = !!live?.running;
  const selection = devices.view?.selection ?? live?.selection ?? { a: null, b: null };
  // One output is a complete selection (for example Bluetooth earbuds only).
  const selectionReady = !!selection.a || !!selection.b;
  const parsedHz = Number(hzInput);
  const hzValid =
    hzInput.trim() !== "" && Number.isFinite(parsedHz) && parsedHz >= 20 && parsedHz <= 20_000;
  const targetAvailable = target === "both" ? selectionReady : !!selection[target];
  const canRunTone = !running && busyAction == null && targetAvailable;
  const lastSource = appSettings?.lastSource ?? null;
  const busy = busyAction != null;

  const endpointName = (role: OutputRole): string | null => {
    const id = selection[role];
    if (!id) return null;
    const fromStatus = live?.outputs.find((output) => output.role === role)?.endpointName;
    return fromStatus ?? devices.view?.snapshot.endpoints.find((device) => device.id === id)?.name ?? id;
  };

  return (
    <div>
      <PageHeader
        title="Dashboard"
        description="Live audio session, selected listener outputs and backend health. Audio playback stays UNVERIFIED until you confirm it by ear."
        actions={
          <Button
            onClick={() => void refreshAll()}
            disabled={loading || refreshing}
            icon={<RefreshCw className={`h-4 w-4 ${loading || refreshing ? "animate-spin" : ""}`} aria-hidden="true" />}
          >
            Refresh
          </Button>
        }
      />

      {loading && !status && (
        <Card>
          <LoadingState label="Contacting the DuoSound backend…" />
        </Card>
      )}

      {backendError && !status && (
        <Card className="border-rose-500/30">
          <div className="flex items-start gap-3">
            <AlertCircle className="mt-0.5 h-5 w-5 shrink-0 text-rose-400" aria-hidden="true" />
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-rose-200">
                Backend unavailable{" "}
                <span className="ml-1 rounded bg-rose-500/20 px-1.5 py-0.5 font-mono text-[11px] font-normal">
                  {backendError.code}
                </span>
              </h2>
              <p className="mt-1 text-sm text-slate-300">{backendError.message}</p>
              <p className="mt-2 text-xs text-slate-400">
                The interface is still shown, but no backend data can be loaded until the Tauri
                backend responds.
              </p>
            </div>
          </div>
        </Card>
      )}

      {status && gate && (
        <div className="space-y-5">
          {/* ------------------------------------------------ live session */}
          <div className="grid gap-5 xl:grid-cols-5">
            <Card
              className="xl:col-span-3"
              title="Audio session"
              description="Start a generated test signal or repeat the last sharing source. All audio work runs on dedicated WASAPI threads."
              icon={<Activity className="h-5 w-5" aria-hidden="true" />}
              actions={
                live ? (
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge
                      tone={live.running ? "success" : "neutral"}
                    >
                      {live.running
                        ? live.kind === "sharing"
                          ? "Sharing"
                          : "Test tone running"
                        : "Idle"}
                    </Badge>
                    <EvidenceBadge label={live.evidence} />
                  </div>
                ) : undefined
              }
            >
              {live ? (
                <>
                  <dl>
                    <StatusRow
                      label="Source"
                      value={
                        live.source
                          ? `${live.source.label} (${live.source.kind})${
                              live.source.pid != null ? ` · PID ${live.source.pid}` : ""
                            }`
                          : "Nothing selected yet"
                      }
                    />
                    <StatusRow
                      label="Elapsed audio time"
                      value={`${live.elapsedSeconds.toFixed(1)} s${live.startedAt ? ` · started ${live.startedAt}` : ""}`}
                    />
                    <StatusRow label="Canonical format" value={live.canonicalFormat} />
                    <StatusRow
                      label="Selected outputs"
                      value={`A: ${endpointName("a") ?? "not set"} · B: ${endpointName("b") ?? "not set"}`}
                    />
                    {(live.leakMutedEndpoints?.length ?? 0) > 0 && (
                      <StatusRow
                        label="Muted while sharing"
                        value={`${live.leakMutedEndpoints.join(", ")} (restored when sharing stops)`}
                      />
                    )}
                    {live.capture && (
                      <StatusRow
                        label="Capture"
                        value={`${live.capture.description} · ${live.capture.packets} packets · ${live.capture.readErrors} read errors${
                          live.capture.mmcssRegistered ? " · MMCSS Pro Audio" : ""
                        }`}
                      />
                    )}
                  </dl>

                  {live.lastError && (
                    <p className="mt-3 flex items-start gap-2 rounded-lg border border-rose-500/30 bg-rose-950/30 px-3 py-2 text-xs text-rose-200">
                      <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                      <span>{live.lastError}</span>
                    </p>
                  )}

                  <p className="mt-3 flex items-start gap-2 text-xs leading-relaxed text-slate-500">
                    <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                    <span>{live.evidenceNote}</span>
                  </p>

                  {live.running && live.kind === "test_tone" && (
                    <div className="mt-4">
                      <Button
                        variant="secondary"
                        onClick={() => void run("stop-tone", "Could not stop the test tone", () => stopTestTone())}
                        disabled={busy}
                        icon={<Square className="h-4 w-4" aria-hidden="true" />}
                      >
                        {busyAction === "stop-tone" ? "Stopping…" : "Stop test tone"}
                      </Button>
                    </div>
                  )}
                  {live.running && live.kind === "sharing" && (
                    <div className="mt-4 flex flex-wrap items-center gap-3">
                      <Button
                        variant="secondary"
                        onClick={() => void run("stop-share", "Could not stop sharing", () => stopAudioSharing())}
                        disabled={busy}
                        icon={<Square className="h-4 w-4" aria-hidden="true" />}
                      >
                        {busyAction === "stop-share" ? "Stopping…" : "Stop sharing"}
                      </Button>
                      {onNavigate && (
                        <Button variant="ghost" onClick={() => onNavigate("sharing")}>
                          Open mixing controls
                        </Button>
                      )}
                    </div>
                  )}

                  <div className="mt-5 rounded-lg border border-slate-800 bg-slate-950/40 px-4 py-4">
                    <p className="text-xs font-semibold uppercase tracking-wider text-slate-400">
                      Test tone
                    </p>
                    {!targetAvailable && !running && (
                      <p className="mt-1 text-xs text-amber-300">
                        {target === "both"
                          ? "Select at least one output on the Audio Devices page before playing."
                          : `Output ${target.toUpperCase()} is not selected yet.`}
                      </p>
                    )}
                    <div className="mt-3 grid gap-3 sm:grid-cols-3">
                      <div>
                        <label htmlFor="tone-hz" className="block text-xs text-slate-400">
                          Frequency (Hz, 20–20000)
                        </label>
                        <input
                          id="tone-hz"
                          type="number"
                          min={20}
                          max={20_000}
                          step={1}
                          value={hzInput}
                          onChange={(event) => setHzInput(event.target.value)}
                          aria-invalid={!hzValid}
                          className={`mt-1 w-full rounded-lg border bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 focus:outline-none ${
                            hzValid ? "border-slate-700 focus:border-sky-500" : "border-rose-500/70"
                          }`}
                        />
                      </div>
                      <div>
                        <label htmlFor="tone-target" className="block text-xs text-slate-400">
                          Target output
                        </label>
                        <select
                          id="tone-target"
                          value={target}
                          onChange={(event) => setTarget(event.target.value as "both" | OutputRole)}
                          className="mt-1 w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 focus:border-sky-500 focus:outline-none"
                        >
                          <option value="both">All selected outputs</option>
                          <option value="a">Output A only</option>
                          <option value="b">Output B only</option>
                        </select>
                      </div>
                      <div className="flex items-end">
                        {!hzValid && (
                          <p className="text-xs text-rose-300">Enter a frequency from 20 to 20000 Hz.</p>
                        )}
                      </div>
                    </div>
                    <div className="mt-3 flex flex-wrap gap-2">
                      <Button
                        variant="primary"
                        disabled={!canRunTone || !hzValid}
                        onClick={() =>
                          void run(
                            "tone",
                            "Could not start the test tone",
                            () => startTestTone({ hz: parsedHz, click: false, target }),
                          )
                        }
                        icon={<Play className="h-4 w-4" aria-hidden="true" />}
                      >
                        {busyAction === "tone" ? "Starting…" : "Play test tone"}
                      </Button>
                      <Button
                        variant="secondary"
                        disabled={!canRunTone}
                        onClick={() =>
                          void run(
                            "click",
                            "Could not start the click track",
                            () => startTestTone({ hz: 1000, click: true, target }),
                          )
                        }
                        icon={<Play className="h-4 w-4" aria-hidden="true" />}
                      >
                        {busyAction === "click" ? "Starting…" : "Play click track"}
                      </Button>
                    </div>
                    <p className="mt-2 text-[11px] leading-relaxed text-slate-500">
                      The click track plays a 1 kHz, 20 ms burst once per second on the selected
                      output(s) to help judge relative delay by ear. Playback and synchronous start
                      are not hardware-verified in this build.
                    </p>
                  </div>

                  <div className="mt-4 rounded-lg border border-slate-800 bg-slate-950/40 px-4 py-4">
                    <p className="text-xs font-semibold uppercase tracking-wider text-slate-400">
                      Sharing
                    </p>
                    <p className="mt-1 text-xs text-slate-400">
                      {lastSource
                        ? `Last source: ${
                            lastSource.type === "system"
                              ? "System default output"
                              : `Process PID ${lastSource.pid}`
                          }`
                        : "No source has been shared yet. Pick one on the Audio Sharing page."}
                    </p>
                    <div className="mt-3 flex flex-wrap gap-2">
                      <Button
                        variant="secondary"
                        disabled={!lastSource || running || busy}
                        onClick={() =>
                          lastSource &&
                          void run("share", "Could not start sharing", () =>
                            startAudioSharing(lastSource),
                          )
                        }
                        icon={<Share2 className="h-4 w-4" aria-hidden="true" />}
                      >
                        {busyAction === "share" ? "Starting…" : "Start sharing last source"}
                      </Button>
                      {onNavigate && (
                        <Button variant="ghost" onClick={() => onNavigate("sharing")}>
                          Choose a source
                        </Button>
                      )}
                    </div>
                  </div>
                </>
              ) : (
                <LoadingState label="Loading audio status…" />
              )}
            </Card>

            <Card
              className="xl:col-span-2"
              title="Listener outputs"
              description="Independent render threads; one failure does not stop the other."
              icon={<Speaker className="h-5 w-5" aria-hidden="true" />}
              actions={
                onNavigate ? (
                  <Button variant="ghost" className="px-2.5 py-1 text-xs" onClick={() => onNavigate("devices")}>
                    Change
                  </Button>
                ) : undefined
              }
            >
              {!selectionReady && (
                <p className="mb-3 rounded-lg border border-amber-500/30 bg-amber-950/30 px-3 py-2 text-xs text-amber-200">
                  Select at least one active output on the Audio Devices page to enable playback.
                  One output plays to that device only; add a second for two listeners.
                </p>
              )}
              <div className="space-y-3">
                {(["a", "b"] as OutputRole[])
                  .filter(
                    (role) =>
                      !!selection[role] ||
                      !!live?.outputs.some((output) => output.role === role),
                  )
                  .map((role) => {
                  const output = live?.outputs.find((item) => item.role === role) ?? null;
                  const name = endpointName(role);
                  return (
                    <div key={role} className="rounded-lg border border-slate-800 bg-slate-950/40 px-3.5 py-3">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <p className="text-sm font-semibold text-slate-100">
                          Output {role.toUpperCase()}
                        </p>
                        <div className="flex flex-wrap items-center gap-1.5">
                          {output?.active && <Badge tone="success">Rendering</Badge>}
                          {output?.failed && <Badge tone="danger">Failed</Badge>}
                          {output?.muted && <Badge tone="warning">Muted</Badge>}
                          {!output && <Badge tone="neutral">Not selected</Badge>}
                        </div>
                      </div>
                      <p className="mt-0.5 truncate text-xs text-slate-400">{name ?? "No endpoint chosen"}</p>
                      {output && (
                        <>
                          <div className="mt-2.5">
                            <LevelMeter
                              compact
                              peak={output.peak}
                              peakDb={output.peakDb}
                              label={`Output ${role.toUpperCase()} activity`}
                            />
                          </div>
                          <p className="mt-1.5 font-mono text-[11px] text-slate-500">
                            {output.busLabel}
                            {output.profileLabel ? ` · ${output.profileLabel}` : ""} ·{" "}
                            {Math.round(output.volume * 100)}%
                            {output.muted ? " (muted)" : ""} · delay {output.delayMs} ms
                          </p>
                          {output.error && (
                            <p className="mt-1.5 text-[11px] leading-relaxed text-rose-300">{output.error}</p>
                          )}
                        </>
                      )}
                    </div>
                  );
                })}
              </div>
              {onNavigate && (
                <Button
                  variant="secondary"
                  className="mt-3 w-full"
                  onClick={() => onNavigate("sharing")}
                >
                  Open mixer and controls
                </Button>
              )}
            </Card>
          </div>

          {/* ------------------------------------------------- gate + meta */}
          <div className="grid gap-5 xl:grid-cols-5">
            <Card
              className="xl:col-span-3"
              title="Milestone 0 hardware gate"
              description={`Recorded ${gate.recordedDate} in ${gate.recordedIn.join(" and ")}.`}
              icon={<Gauge className="h-5 w-5" aria-hidden="true" />}
              actions={
                <div className="flex items-center gap-2">
                  <Badge tone={gateTone(gate.outcome)}>{gate.outcome}</Badge>
                  <EvidenceBadge label={gate.evidence} />
                </div>
              }
            >
              <p className="text-sm leading-relaxed text-slate-300">{gate.summary}</p>

              <dl className="mt-4">
                <StatusRow
                  label="Proven continuous duration"
                  value={`${gate.testedHardware.provenDurationSeconds.toFixed(1)} s (required ≥ 600 s)`}
                />
                <StatusRow label="Machine" value={gate.testedHardware.machine} />
                <StatusRow label="Bluetooth adapter" value={gate.testedHardware.bluetoothAdapter} />
                <StatusRow label="Driver" value={gate.testedHardware.driver} />
                <StatusRow
                  label="Endpoints tested"
                  value={
                    <ul className="space-y-1">
                      {gate.testedHardware.endpoints.map((endpoint) => (
                        <li key={endpoint}>{endpoint}</li>
                      ))}
                    </ul>
                  }
                />
              </dl>
            </Card>

            <Card
              className="xl:col-span-2"
              title="Not yet verified"
              description="Items that still need a full interactive gate run."
              icon={<AlertCircle className="h-5 w-5" aria-hidden="true" />}
            >
              <ul className="space-y-2.5">
                {gate.unverified.map((item) => (
                  <li key={item} className="flex items-start gap-2.5 text-sm text-slate-300">
                    <span className="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-amber-400" />
                    <span>{item}</span>
                  </li>
                ))}
              </ul>
              <div className="mt-4 rounded-lg border border-slate-800 bg-slate-950/70 p-3">
                <div className="mb-1.5 flex items-center gap-2 text-xs font-medium uppercase tracking-wider text-slate-500">
                  <Terminal className="h-3.5 w-3.5" aria-hidden="true" />
                  Close the remaining items
                </div>
                <code className="block break-all font-mono text-xs text-sky-300">
                  {gate.rerunCommand}
                </code>
              </div>
            </Card>
          </div>

          <div className="grid gap-5 lg:grid-cols-2">
            <Card
              title="Backend"
              description={status.milestone}
              icon={<Server className="h-5 w-5" aria-hidden="true" />}
              actions={
                <Badge tone="success">
                  <CheckCircle2 className="h-3.5 w-3.5" aria-hidden="true" />
                  Connected
                </Badge>
              }
            >
              <dl>
                <StatusRow label="Status" value={status.milestoneStatus} />
                <StatusRow label="Audio engine" value={status.audioEngineStatus} />
                <StatusRow label="App version" value={`${status.appName} ${status.appVersion}`} />
                <StatusRow label="Tauri version" value={status.tauriVersion} />
                <StatusRow label="Platform" value={`${status.os} · ${status.arch}`} />
                <StatusRow
                  label="Uptime"
                  value={
                    <span className="inline-flex items-center gap-1.5 font-mono">
                      <Clock className="h-3.5 w-3.5 text-slate-500" aria-hidden="true" />
                      {formatUptime(status.uptimeSeconds + tick)}
                    </span>
                  }
                />
                <StatusRow label="Backend events emitted" value={status.eventsEmitted} />
              </dl>
            </Card>

            <Card
              title="Logging"
              description="tracing with a non-blocking daily rolling file writer."
              icon={<FileText className="h-5 w-5" aria-hidden="true" />}
              actions={<Badge tone="info">Non-blocking</Badge>}
            >
              <dl>
                <StatusRow label="Level" value={<span className="font-mono">{status.log.level}</span>} />
                <StatusRow label="Log directory" value={status.log.logDir} mono />
                <StatusRow label="File pattern" value={status.log.filePattern} mono />
                <StatusRow
                  label="Writer"
                  value={status.log.nonBlocking ? "Background worker thread (tracing-appender)" : "Synchronous"}
                />
              </dl>
              <p className="mt-3 text-xs leading-relaxed text-slate-500">
                Change the verbosity in Settings. Log records are written on a dedicated writer
                thread, keeping real-time audio threads non-blocking.
              </p>
            </Card>
          </div>

          <Card
            title="Milestone roadmap"
            description="Mirrored from docs/DEVELOPMENT_ROADMAP.md."
            icon={<ListChecks className="h-5 w-5" aria-hidden="true" />}
          >
            <ol className="space-y-2">
              {MILESTONES.map((milestone) => (
                <li
                  key={milestone.id}
                  className="flex flex-col gap-1 rounded-lg border border-slate-800/70 bg-slate-950/40 px-3.5 py-2.5 sm:flex-row sm:items-start sm:gap-4"
                >
                  <div className="flex w-40 shrink-0 items-center gap-2">
                    <span className="w-7 font-mono text-xs text-slate-500">{milestone.id}</span>
                    <span className="text-sm font-medium text-slate-200">{milestone.title}</span>
                  </div>
                  <div className="flex min-w-0 flex-1 flex-col gap-1.5">
                    <div className="flex flex-wrap items-center gap-2">
                      {milestone.status === "completed" && <Badge tone="success">Completed</Badge>}
                      {milestone.status === "in-progress" && (
                        <Badge tone="info">
                          <Activity className="h-3.5 w-3.5" aria-hidden="true" />
                          In progress
                        </Badge>
                      )}
                      {milestone.status === "not-started" && <Badge>Not started</Badge>}
                      {milestone.evidence && <EvidenceBadge label={milestone.evidence} />}
                    </div>
                    <p className="text-xs leading-relaxed text-slate-400">{milestone.note}</p>
                  </div>
                </li>
              ))}
            </ol>
          </Card>
        </div>
      )}
    </div>
  );
}
