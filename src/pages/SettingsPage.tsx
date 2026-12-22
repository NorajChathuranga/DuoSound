import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  FileText,
  Info,
  Palette,
  PlugZap,
  Power,
  RefreshCw,
  SlidersHorizontal,
} from "lucide-react";

import { Badge } from "../components/Badge";
import { Button } from "../components/Button";
import { Card } from "../components/Card";
import { PageHeader } from "../components/PageHeader";
import { StatusRow } from "../components/StatusRow";
import { Toggle } from "../components/Toggle";
import { useErrorReporter } from "../context/ErrorContext";
import {
  getAppSettings,
  getAudioDevices,
  getAudioDiagnostics,
  setAutoReconnect,
  setLogLevel,
  setMuteLeakingOutputs,
  setStartMinimized,
  setStartWithWindows,
} from "../services/backend";
import type {
  AppSettings,
  AppStatus,
  AudioDiagnostics,
  LogInfo,
  LogLevel,
  OutputRole,
} from "../types/commands";

interface Props {
  status: AppStatus | null;
  onLogInfoApplied: (info: LogInfo) => void;
}

const LEVEL_DESCRIPTIONS: Record<LogLevel, string> = {
  error: "Only errors.",
  warn: "Errors and warnings.",
  info: "Startup, commands and events (default).",
  debug: "Detailed diagnostics for development.",
  trace: "Very verbose — every traced span.",
};

type SettingKey = "startWithWindows" | "startMinimized" | "autoReconnect" | "muteLeakingOutputs";

export function SettingsPage({ status, onLogInfoApplied }: Props) {
  const { reportError } = useErrorReporter();
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [settingsError, setSettingsError] = useState<unknown>(null);
  const [settingsLoading, setSettingsLoading] = useState(true);
  const [endpointNames, setEndpointNames] = useState<Record<string, string>>({});
  const [pending, setPending] = useState<SettingKey | null>(null);
  const [diagnostics, setDiagnostics] = useState<AudioDiagnostics | null>(null);
  const [diagnosticsError, setDiagnosticsError] = useState<unknown>(null);
  const [diagnosticsLoading, setDiagnosticsLoading] = useState(false);

  const currentLevel = status?.log.level ?? "info";
  const [selected, setSelected] = useState<LogLevel>(currentLevel);
  const [saving, setSaving] = useState(false);
  const [savedAt, setSavedAt] = useState<string | null>(null);

  useEffect(() => {
    setSelected(currentLevel);
  }, [currentLevel]);

  const loadSettings = useCallback(async () => {
    setSettingsLoading(true);
    try {
      const [next, devices] = await Promise.all([getAppSettings(), getAudioDevices()]);
      setSettings(next);
      setEndpointNames(
        Object.fromEntries(devices.snapshot.endpoints.map((device) => [device.id, device.name])),
      );
      setSettingsError(null);
    } catch (cause) {
      setSettingsError(cause);
    } finally {
      setSettingsLoading(false);
    }
  }, []);

  const loadDiagnostics = useCallback(async () => {
    setDiagnosticsLoading(true);
    try {
      setDiagnostics(await getAudioDiagnostics());
      setDiagnosticsError(null);
    } catch (cause) {
      setDiagnosticsError(cause);
    } finally {
      setDiagnosticsLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadSettings();
    void loadDiagnostics();
  }, [loadSettings, loadDiagnostics]);

  const applyLevel = async (level: LogLevel) => {
    setSelected(level);
    setSaving(true);
    setSavedAt(null);
    try {
      const info = await setLogLevel(level);
      onLogInfoApplied(info);
      setSavedAt(new Date().toLocaleTimeString());
    } catch (error) {
      setSelected(currentLevel);
      reportError(error, "Could not change the log level");
    } finally {
      setSaving(false);
    }
  };

  const applyBooleanSetting = async (
    key: SettingKey,
    value: boolean,
    update: (enabled: boolean) => Promise<AppSettings>,
    errorTitle: string,
  ) => {
    if (!settings) return;
    const previous = settings[key];
    setPending(key);
    // Optimistic only for the switch animation; the backend result replaces it.
    setSettings({ ...settings, [key]: value });
    try {
      const next = await update(value);
      setSettings(next);
      setSettingsError(null);
    } catch (cause) {
      setSettings((current) => (current ? { ...current, [key]: previous } : current));
      reportError(cause, errorTitle);
    } finally {
      setPending(null);
    }
  };

  const preferredName = (role: OutputRole, id: string | null): string => {
    if (!id) return "Not set";
    const name = endpointNames[id];
    return `${role.toUpperCase()}: ${name ? `${name} (${id})` : id}`;
  };

  return (
    <div>
      <PageHeader
        title="Settings"
        description="Start-up behaviour, automatic device reconnection, audio preferences and logging. Every switch is wired to a real Rust command; no setting is shown unless it is stored or applied."
        actions={
          <Button
            onClick={() => {
              void loadSettings();
              void loadDiagnostics();
            }}
            disabled={settingsLoading}
            icon={<RefreshCw className={`h-4 w-4 ${settingsLoading ? "animate-spin" : ""}`} aria-hidden="true" />}
          >
            {settingsLoading ? "Refreshing…" : "Refresh settings"}
          </Button>
        }
      />

      {settingsError != null && (
        <p className="mb-5 flex items-start gap-2 rounded-lg border border-amber-500/40 bg-amber-950/30 px-4 py-3 text-sm text-amber-100">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" aria-hidden="true" />
          <span>
            Could not load application settings:{" "}
            {settingsError instanceof Error ? settingsError.message : String(settingsError)}
          </span>
        </p>
      )}

      <div className="grid gap-5 lg:grid-cols-2">
        <Card
          title="Start-up"
          description='"Start with Windows" writes a per-user entry under HKCU\Software\Microsoft\Windows\CurrentVersion\Run. "Start minimized" decides whether the window stays hidden in the tray when launched with --minimized.'
          icon={<Power className="h-5 w-5" aria-hidden="true" />}
        >
          {settings ? (
            <>
              <Toggle
                id="start-with-windows"
                label="Launch DuoSound when I sign in"
                description="Writes (or removes) the per-user Windows Run entry for this executable."
                checked={settings.startWithWindows}
                disabled={pending != null}
                onChange={(next) =>
                  void applyBooleanSetting(
                    "startWithWindows",
                    next,
                    setStartWithWindows,
                    "Could not change the Windows start-up entry",
                  )
                }
              />
              <Toggle
                id="start-minimized"
                label="Start minimized to the system tray"
                description="Only applies when launched with --minimized (the start-up entry passes it). The tray icon reopens the window."
                checked={settings.startMinimized}
                disabled={pending != null || settingsError != null}
                onChange={(next) =>
                  void applyBooleanSetting(
                    "startMinimized",
                    next,
                    setStartMinimized,
                    "Could not change the start-minimized preference",
                  )
                }
              />
              <dl className="mt-4">
                <StatusRow
                  label="Windows start-up registration"
                  value={settings.startWithWindows ? "Registered" : "Not registered"}
                />
                <StatusRow
                  label="Command written to Run"
                  value={settings.startupCommand || (settings.startWithWindows ? "Unknown (could not read executable path)" : "—")}
                  mono
                />
                <StatusRow label="Settings file" value={settings.settingsPath || "—"} mono />
              </dl>
            </>
          ) : (
            <p className="text-sm text-slate-400">
              {settingsLoading ? "Loading start-up settings…" : "Start-up settings are unavailable."}
            </p>
          )}
        </Card>

        <Card
          title="Devices and reconnection"
          description="When automatic reconnection is on, the preferred outputs stored below are re-applied as soon as they become active again."
          icon={<PlugZap className="h-5 w-5" aria-hidden="true" />}
        >
          <Toggle
            id="auto-reconnect"
            label="Reconnect outputs automatically"
            description="If a selected endpoint disappears and returns, DuoSound selects it again for future sessions. Running sessions are never rewritten; a lost output reports its own failure."
            checked={settings?.autoReconnect ?? false}
            disabled={pending != null || !settings}
            onChange={(next) =>
              void applyBooleanSetting(
                "autoReconnect",
                next,
                setAutoReconnect,
                "Could not change automatic reconnection",
              )
            }
          />
          <dl className="mt-4">
            <StatusRow
              label="Preferred output A"
              value={settings ? preferredName("a", settings.preferredSelection.a) : "—"}
              mono
            />
            <StatusRow
              label="Preferred output B (optional)"
              value={settings ? preferredName("b", settings.preferredSelection.b) : "—"}
              mono
            />
            <StatusRow
              label="Last sharing source"
              value={
                settings?.lastSource == null
                  ? "None yet"
                  : settings.lastSource.type === "system"
                    ? "System default output"
                    : `Process PID ${settings.lastSource.pid}`
              }
            />
          </dl>
          <p className="mt-3 text-xs leading-relaxed text-slate-500">
            Change the preferred outputs on the Audio Devices page. With automatic reconnection off, a
            selection cleared by a device change is not restored when the device comes back.
          </p>
        </Card>

        <Card
          title="Audio controls and leak suppression"
          description="Per-output gain, mute, delay and master volume are persisted by the audio engine in a separate settings file. Leak suppression silences non-selected outputs that would keep playing the shared source."
          icon={<SlidersHorizontal className="h-5 w-5" aria-hidden="true" />}
          actions={
            <Button
              variant="ghost"
              className="px-2.5 py-1 text-xs"
              onClick={() => void loadDiagnostics()}
              disabled={diagnosticsLoading}
            >
              {diagnosticsLoading ? "Loading…" : "Reload"}
            </Button>
          }
        >
          <Toggle
            id="mute-leaking-outputs"
            label="Mute other outputs while sharing"
            description="Example: when sharing to Bluetooth earbuds only, the PC speakers would otherwise keep playing the source. DuoSound mutes those non-selected outputs with the documented Windows endpoint mute for the sharing session and restores them when sharing stops; a crash-recovery file restores them on next launch. Endpoints you muted yourself are left alone. Applies to the next sharing session."
            checked={settings?.muteLeakingOutputs ?? true}
            disabled={pending != null || !settings}
            onChange={(next) =>
              void applyBooleanSetting(
                "muteLeakingOutputs",
                next,
                async (enabled) => {
                  await setMuteLeakingOutputs(enabled);
                  return getAppSettings();
                },
                "Could not change output leak muting",
              )
            }
          />
          {diagnostics ? (
            <>
              <dl>
                <StatusRow label="Canonical format" value={diagnostics.canonicalFormat} mono />
                <StatusRow label="Sample rate" value={`${diagnostics.sampleRate} Hz`} />
                <StatusRow label="Channels" value={diagnostics.channels} />
                <StatusRow
                  label="Software latency target (ring buffer)"
                  value={`${diagnostics.driftTargetMs} ms`}
                />
                <StatusRow
                  label="Master volume"
                  value={`${Math.round(diagnostics.status.masterVolume * 100)}%`}
                />
                {diagnostics.status.outputs.map((output) => (
                  <div key={output.role}>
                    <StatusRow
                      label={`Output ${output.role.toUpperCase()} · ${output.endpointName}`}
                      value={`${Math.round(output.volume * 100)}%${output.muted ? " · muted" : ""} · delay ${output.delayMs} ms`}
                    />
                  </div>
                ))}
              </dl>
              <p className="mt-3 text-xs leading-relaxed text-slate-500">
                Adjust these live on the Audio Sharing page. They are saved when changed and loaded
                again on the next start. Sharing plays the source at its native sample rate, so
                earbuds whose mix rate matches get the audio with no rate conversion.
              </p>
              <p className="mt-2 text-xs leading-relaxed text-slate-600">
                Latency note: DuoSound's software adds only its ring target (~18 ms of buffer).
                Bluetooth A2DP itself adds roughly 100–250 ms on the wireless link plus whatever
                the earbuds buffer internally, which no Windows app can remove — that part exists
                with any Bluetooth playback, not just DuoSound.
              </p>
            </>
          ) : (
            <p className="text-sm text-slate-400">
              {diagnosticsLoading
                ? "Loading audio diagnostics…"
                : diagnosticsError instanceof Error
                  ? diagnosticsError.message
                  : "Audio diagnostics are unavailable."}
            </p>
          )}
        </Card>

        <Card
          title="Appearance"
          description="DuoSound currently ships with one high-contrast dark theme."
          icon={<Palette className="h-5 w-5" aria-hidden="true" />}
          actions={<Badge tone="info">Dark</Badge>}
        >
          <p className="flex items-start gap-2 text-sm leading-relaxed text-slate-300">
            <Info className="mt-0.5 h-4 w-4 shrink-0 text-slate-500" aria-hidden="true" />
            <span>
              The theme is fixed to dark in this build. No light-theme switch is shown because no
              light theme exists yet.
            </span>
          </p>
          <p className="mt-3 text-xs text-slate-500">
            Fonts and colours are chosen for legibility in the Tauri WebView2 window and match the
            system tray workflow.
          </p>
        </Card>

        <Card
          className="lg:col-span-2"
          title="Logging"
          description="The level is validated in Rust and applied to the live tracing subscriber. Logs are written on a dedicated non-blocking worker thread."
          icon={<FileText className="h-5 w-5" aria-hidden="true" />}
          actions={<Badge tone="info">Non-blocking file writer</Badge>}
        >
          {status ? (
            <div className="grid gap-6 lg:grid-cols-2">
              <div>
                <label
                  htmlFor="log-level"
                  className="block text-xs font-medium uppercase tracking-wider text-slate-500"
                >
                  Log level
                </label>
                <select
                  id="log-level"
                  value={selected}
                  disabled={saving}
                  onChange={(event) => void applyLevel(event.target.value as LogLevel)}
                  className="mt-2 w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 focus:border-sky-500 focus:outline-none disabled:opacity-60"
                >
                  {status.log.availableLevels.map((level) => (
                    <option key={level} value={level}>
                      {level} — {LEVEL_DESCRIPTIONS[level]}
                    </option>
                  ))}
                </select>
                <div className="mt-2 flex min-h-5 items-center gap-2 text-xs text-slate-400">
                  {saving && <span>Applying…</span>}
                  {!saving && savedAt && (
                    <span className="inline-flex items-center gap-1 text-emerald-400">
                      <CheckCircle2 className="h-3.5 w-3.5" aria-hidden="true" />
                      Applied at {savedAt}
                    </span>
                  )}
                  {!saving && !savedAt && (
                    <span>
                      Choosing a level emits a{" "}
                      <code className="font-mono text-slate-300">log-level-changed</code> event. The
                      level applies for this session; it is not persisted.
                    </span>
                  )}
                </div>
              </div>
              <dl>
                <StatusRow label="Current level" value={<span className="font-mono">{status.log.level}</span>} />
                <StatusRow label="Log directory" value={status.log.logDir} mono />
                <StatusRow label="File pattern" value={status.log.filePattern} mono />
                <StatusRow
                  label="Writer"
                  value={status.log.nonBlocking ? "Non-blocking (dedicated worker thread)" : "Synchronous"}
                />
              </dl>
            </div>
          ) : (
            <p className="text-sm text-slate-400">
              Logging settings are unavailable until the backend responds.
            </p>
          )}
        </Card>
      </div>
    </div>
  );
}
