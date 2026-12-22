import { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Info,
  ListTree,
  RefreshCw,
  Save,
  ShieldAlert,
  Speaker,
  XCircle,
} from "lucide-react";

import { Badge, type BadgeTone } from "../components/Badge";
import { Button } from "../components/Button";
import { Card } from "../components/Card";
import { EvidenceBadge } from "../components/EvidenceBadge";
import { LoadingState } from "../components/LoadingState";
import { PageHeader } from "../components/PageHeader";
import { StatusRow } from "../components/StatusRow";
import { useErrorReporter } from "../context/ErrorContext";
import { useAudioDevices } from "../hooks/useAudioDevices";
import { setOutputSelection } from "../services/backend";
import type { AudioDevice, EndpointState } from "../types/commands";
import type { PageId } from "../types/navigation";

const STATE_TONE: Record<EndpointState, BadgeTone> = {
  active: "success",
  disabled: "warning",
  not_present: "neutral",
  unplugged: "danger",
  unknown: "neutral",
};

function DeviceRow({
  device,
  isA,
  isB,
  onPickA,
  onPickB,
  defaultRoles,
  containerNames,
}: {
  device: AudioDevice;
  isA: boolean;
  isB: boolean;
  onPickA: () => void;
  onPickB: () => void;
  defaultRoles: string[];
  containerNames: string[];
}) {
  const handsFree = device.profile === "hands_free";
  return (
    <div
      className={`rounded-lg border px-4 py-3 ${
        isA || isB
          ? "border-sky-500/50 bg-sky-500/5"
          : device.isAvailable
            ? "border-slate-800 bg-slate-950/40"
            : "border-slate-800/60 bg-slate-950/20 opacity-75"
      }`}
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-sm font-semibold text-slate-100">{device.name}</span>
            <Badge tone={STATE_TONE[device.state]}>{device.state.replace("_", " ")}</Badge>
            {isA && <Badge tone="info">Output A</Badge>}
            {isB && <Badge tone="accent">Output B</Badge>}
          </div>
          <p className="mt-1 text-xs text-slate-400">
            {device.adapterName || "Unknown adapter"}
            {device.deviceDesc ? ` · ${device.deviceDesc}` : ""}
          </p>
          <div className="mt-2 flex flex-wrap items-center gap-1.5">
            <Badge tone={device.bus === "bluetooth" || device.bus === "bluetooth_le" ? "accent" : "neutral"}>
              {device.busLabel}
            </Badge>
            {device.profileLabel && (
              <Badge tone={device.profile === "hands_free" ? "warning" : "info"}>
                {device.profileLabel}
              </Badge>
            )}
            {defaultRoles.map((role) => (
              <Badge key={role} tone="success">
                Default · {role}
              </Badge>
            ))}
            {device.formFactorName && <Badge tone="neutral">{device.formFactorName}</Badge>}
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          <Button
            variant={isA ? "primary" : "secondary"}
            className="px-2.5 py-1 text-xs"
            disabled={!device.isAvailable || isB || handsFree}
            onClick={onPickA}
            aria-label={
              handsFree
                ? `${device.name} is a Hands-Free profile and cannot be used`
                : `Use ${device.name} as output A`
            }
          >
            Use as A
          </Button>
          <Button
            variant={isB ? "primary" : "secondary"}
            className="px-2.5 py-1 text-xs"
            disabled={!device.isAvailable || isA || handsFree}
            onClick={onPickB}
            aria-label={
              handsFree
                ? `${device.name} is a Hands-Free profile and cannot be used`
                : `Use ${device.name} as output B`
            }
          >
            Use as B
          </Button>
        </div>
      </div>

      {handsFree && (
        <p className="mt-2 flex items-start gap-1.5 text-xs text-amber-300">
          <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>
            Hands-Free (HFP) profile: not usable. It is low-quality mono with extra delay and
            switches the earbuds into call mode. Pick the device&apos;s Stereo (A2DP) profile
            instead.
          </span>
        </p>
      )}

      <dl className="mt-3 grid gap-x-6 gap-y-1 text-xs sm:grid-cols-2">
        <div className="min-w-0">
          <dt className="inline text-slate-500">Enumerator: </dt>
          <dd className="inline font-mono text-slate-300">{device.enumerator || "—"}</dd>
        </div>
        <div className="min-w-0">
          <dt className="inline text-slate-500">Container: </dt>
          <dd className="inline break-all font-mono text-slate-400">
            {device.containerId ?? "—"}
          </dd>
        </div>
      </dl>

      {device.sameContainerIds.length > 0 && (
        <p className="mt-2 flex items-start gap-1.5 text-xs text-slate-400">
          <ListTree className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>
            Same physical device as{" "}
            <span className="text-slate-200">
              {containerNames.join(", ") || `${device.sameContainerIds.length} other endpoint(s)`}
            </span>
            . DuoSound only allows one profile of a physical device to be used.
          </span>
        </p>
      )}

      {device.warnings.length > 0 && (
        <ul className="mt-2 space-y-1">
          {device.warnings.map((warning) => (
            <li key={warning} className="flex items-start gap-1.5 text-xs text-amber-300">
              <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>{warning}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function AudioDevicesPage({ onNavigate }: { onNavigate?: (page: PageId) => void }) {
  const { view, loading, refreshing, error, refresh, applySelection, reload } = useAudioDevices();
  const { reportError } = useErrorReporter();
  const [selA, setSelA] = useState("");
  const [selB, setSelB] = useState("");
  const [saving, setSaving] = useState(false);
  const [savedAt, setSavedAt] = useState<string | null>(null);
  const syncedSelection = useRef<string>("");

  useEffect(() => {
    if (!view) return;
    const key = JSON.stringify(view.selection);
    if (key !== syncedSelection.current) {
      syncedSelection.current = key;
      setSelA(view.selection.a ?? "");
      setSelB(view.selection.b ?? "");
    }
  }, [view]);

  if (loading && !view) {
    return (
      <div>
        <PageHeader title="Audio Devices" description="Loading Windows playback endpoints…" />
        <LoadingState label="Enumerating render endpoints…" />
      </div>
    );
  }

  if (!view) {
    return (
      <div>
        <PageHeader title="Audio Devices" />
        <Card title="Endpoint enumeration failed" icon={<XCircle className="h-5 w-5" />}>
          <p className="text-sm text-rose-300">
            {error instanceof Error ? error.message : "The backend did not return a device snapshot."}
          </p>
          <Button className="mt-4" onClick={() => void reload()} icon={<RefreshCw className="h-4 w-4" />}>
            Try again
          </Button>
        </Card>
      </div>
    );
  }

  const { snapshot } = view;
  const byId = new Map(snapshot.endpoints.map((device) => [device.id, device]));
  const activeDevices = snapshot.endpoints.filter((device) => device.isAvailable);
  const defaultName = (id: string | null) => (id ? (byId.get(id)?.name ?? id) : "—");

  const a = selA || null;
  const b = selB || null;
  const selectedA = a ? byId.get(a) : undefined;
  const selectedB = b ? byId.get(b) : undefined;
  const missingA = !!a && !selectedA?.isAvailable;
  const missingB = !!b && !selectedB?.isAvailable;
  const handsFreeA = selectedA?.profile === "hands_free";
  const handsFreeB = selectedB?.profile === "hands_free";
  const sameEndpoint = !!a && a === b;
  const sameContainer = !!selectedA && !!selectedB && a !== b && !!selectedA.containerId && selectedA.containerId === selectedB.containerId;
  const dirty = a !== view.selection.a || b !== view.selection.b;
  // One output is a complete selection (for example Bluetooth earbuds only).
  // Clearing both is done through the dedicated "Clear selection" button.
  const canSave =
    !saving &&
    dirty &&
    !missingA &&
    !missingB &&
    !handsFreeA &&
    !handsFreeB &&
    !sameEndpoint &&
    !sameContainer &&
    (a !== null || b !== null);

  const applySelectionToBackend = async (nextA: string | null, nextB: string | null) => {
    setSaving(true);
    try {
      const result = await setOutputSelection(nextA, nextB);
      applySelection(result.selection, result.warnings);
      syncedSelection.current = JSON.stringify(result.selection);
      setSelA(result.selection.a ?? "");
      setSelB(result.selection.b ?? "");
      setSavedAt(new Date().toLocaleTimeString());
    } catch (cause) {
      reportError(cause, "Could not save the output selection");
    } finally {
      setSaving(false);
    }
  };

  const containerNamesFor = (device: AudioDevice): string[] =>
    device.sameContainerIds.map((id) => byId.get(id)?.name ?? id);

  const multiGroups = snapshot.containerGroups.filter((group) => group.endpointIds.length > 1);

  return (
    <div>
      <PageHeader
        title="Audio Devices"
        description="Live Windows playback endpoints, classified from device properties only. Choose one output (for example Bluetooth earbuds only) or two distinct physical devices for two listeners."
        actions={
          <>
            <EvidenceBadge label={snapshot.evidence} />
            <Button
              onClick={() => void refresh()}
              disabled={refreshing}
              icon={<RefreshCw className={`h-4 w-4 ${refreshing ? "animate-spin" : ""}`} aria-hidden="true" />}
            >
              {refreshing ? "Refreshing…" : "Refresh"}
            </Button>
          </>
        }
      />

      {error != null && (
        <div className="mb-5 flex items-start gap-2 rounded-lg border border-amber-500/40 bg-amber-950/40 px-4 py-3 text-sm text-amber-100">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" aria-hidden="true" />
          <span>
            The last request failed: {error instanceof Error ? error.message : String(error)}. Showing the
            most recent snapshot.
          </span>
        </div>
      )}

      <div className="grid gap-5">
        <Card
          title="Choose the listener outputs"
          description="One active endpoint plays to that device only; a second endpoint is optional. Two selections must be different active endpoints on different physical devices. Bluetooth Hands-Free (HFP) profiles are rejected in Rust — DuoSound only opens Stereo (A2DP) Bluetooth profiles."
          icon={<Speaker className="h-5 w-5" aria-hidden="true" />}
          actions={
            <Button
              variant="ghost"
              className="px-2.5 py-1 text-xs"
              disabled={saving || (!view.selection.a && !view.selection.b)}
              onClick={() => void applySelectionToBackend(null, null)}
            >
              Clear selection
            </Button>
          }
        >
          <div className="grid gap-4 sm:grid-cols-2">
            <div>
              <label htmlFor="output-a" className="block text-xs font-medium uppercase tracking-wider text-slate-400">
                Output A — listener 1 (or earbuds-only)
              </label>
              <select
                id="output-a"
                value={selA}
                onChange={(event) => setSelA(event.target.value)}
                className="mt-2 w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 focus:border-sky-500 focus:outline-none"
              >
                <option value="">Not selected</option>
                {activeDevices.map((device) => (
                  <option
                    key={device.id}
                    value={device.id}
                    disabled={device.profile === "hands_free"}
                  >
                    {device.name} — {device.busLabel}
                    {device.profileLabel ? ` (${device.profileLabel})` : ""}
                    {device.profile === "hands_free" ? " — HFP not supported" : ""}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label htmlFor="output-b" className="block text-xs font-medium uppercase tracking-wider text-slate-400">
                Output B — listener 2 (optional)
              </label>
              <select
                id="output-b"
                value={selB}
                onChange={(event) => setSelB(event.target.value)}
                className="mt-2 w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 focus:border-sky-500 focus:outline-none"
              >
                <option value="">Not selected</option>
                {activeDevices.map((device) => (
                  <option
                    key={device.id}
                    value={device.id}
                    disabled={device.id === selA || device.profile === "hands_free"}
                  >
                    {device.name} — {device.busLabel}
                    {device.profileLabel ? ` (${device.profileLabel})` : ""}
                    {device.profile === "hands_free" ? " — HFP not supported" : ""}
                  </option>
                ))}
              </select>
            </div>
          </div>

          <div className="mt-4 space-y-2">
            {missingA && (
              <p className="flex items-start gap-2 text-xs text-rose-300">
                <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                Output A is no longer available. Pick another active endpoint or clear it.
              </p>
            )}
            {missingB && (
              <p className="flex items-start gap-2 text-xs text-rose-300">
                <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                Output B is no longer available. Pick another active endpoint or clear it.
              </p>
            )}
            {handsFreeA && (
              <p className="flex items-start gap-2 text-xs text-rose-300">
                <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                Output A is a Hands-Free (HFP) profile. Pick the Stereo (A2DP) profile of the
                same device or clear it.
              </p>
            )}
            {handsFreeB && (
              <p className="flex items-start gap-2 text-xs text-rose-300">
                <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                Output B is a Hands-Free (HFP) profile. Pick the Stereo (A2DP) profile of the
                same device or clear it.
              </p>
            )}
            {sameEndpoint && (
              <p className="flex items-start gap-2 text-xs text-amber-300">
                <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                The same endpoint cannot be used for both outputs. Choose two different devices.
              </p>
            )}
            {sameContainer && (
              <p className="flex items-start gap-2 text-xs text-amber-300">
                <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                Both selections are profiles of the same physical device. The backend will reject this —
                choose one profile (prefer Stereo / A2DP) or a second physical device.
              </p>
            )}
            {view.selectionWarnings.length > 0 && (
              <ul className="space-y-1 rounded-lg border border-amber-500/30 bg-amber-950/30 px-3 py-2">
                {view.selectionWarnings.map((warning) => (
                  <li key={warning} className="flex items-start gap-2 text-xs text-amber-200">
                    <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                    <span>{warning}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>

          <div className="mt-4 flex flex-wrap items-center gap-3">
            <Button
              variant="primary"
              disabled={!canSave}
              onClick={() => void applySelectionToBackend(a, b)}
              icon={<Save className="h-4 w-4" aria-hidden="true" />}
            >
              {saving ? "Saving…" : "Save selection"}
            </Button>
            {savedAt && !saving && (
              <span className="inline-flex items-center gap-1 text-xs text-emerald-400">
                <CheckCircle2 className="h-3.5 w-3.5" aria-hidden="true" />
                Saved at {savedAt}
              </span>
            )}
            {!dirty && !savedAt && (
              <span className="text-xs text-slate-500">
                Current selection: A = {view.selection.a ? defaultName(view.selection.a) : "not set"} · B ={" "}
                {view.selection.b ? defaultName(view.selection.b) : "not set"}
                {view.selection.a && !view.selection.b ? " (single output)" : ""}
              </span>
            )}
            {onNavigate && (view.selection.a || view.selection.b) && (
              <Button variant="ghost" onClick={() => onNavigate("sharing")}>
                Continue to Audio Sharing
              </Button>
            )}
          </div>
        </Card>

        <div className="grid gap-5 lg:grid-cols-3">
          <Card title="Default devices" icon={<Info className="h-5 w-5" aria-hidden="true" />}>
            <dl>
              <StatusRow label="Console" value={defaultName(snapshot.defaults.console)} />
              <StatusRow label="Multimedia" value={defaultName(snapshot.defaults.multimedia)} />
              <StatusRow label="Communications" value={defaultName(snapshot.defaults.communications)} />
            </dl>
          </Card>
          <Card title="Endpoint counts" className="lg:col-span-2">
            <div className="flex flex-wrap gap-2">
              <Badge tone="neutral">{snapshot.counts.total} total</Badge>
              <Badge tone="success">{snapshot.counts.active} active</Badge>
              <Badge tone="accent">{snapshot.counts.activeBluetoothStereo} BT stereo (A2DP)</Badge>
              <Badge tone={snapshot.counts.activeBluetoothHandsFree > 0 ? "warning" : "neutral"}>
                {snapshot.counts.activeBluetoothHandsFree} BT hands-free (HFP)
              </Badge>
              <Badge tone="info">{snapshot.counts.activeBluetoothLe} Bluetooth LE</Badge>
              <Badge tone="neutral">{snapshot.counts.activeNonBluetooth} non-Bluetooth</Badge>
            </div>
            <p className="mt-3 text-xs text-slate-400">
              Snapshot generated at <span className="font-mono">{snapshot.generatedAt}</span>. Changes from
              Windows arrive as <code className="font-mono">devices-changed</code> events.
            </p>
            {multiGroups.length > 0 && (
              <div className="mt-3 space-y-1.5">
                <p className="text-xs font-medium uppercase tracking-wider text-slate-500">
                  Container groups (multiple profiles per physical device)
                </p>
                {multiGroups.map((group) => (
                  <p key={group.containerId} className="text-xs text-slate-300">
                    <span className="font-mono text-slate-500">{group.containerId.slice(0, 18)}…</span>{" "}
                    {group.endpointNames.join(" / ")}
                  </p>
                ))}
              </div>
            )}
          </Card>
        </div>

        <Card
          title={`All render endpoints (${snapshot.endpoints.length})`}
          description="Every Windows playback endpoint, including disconnected ones. Only active endpoints can be selected."
          icon={<Speaker className="h-5 w-5" aria-hidden="true" />}
        >
          <div className="space-y-2.5">
            {snapshot.endpoints.map((device) => {
              const defaultRoles: string[] = [];
              if (device.isDefaultConsole) defaultRoles.push("Console");
              if (device.isDefaultMultimedia) defaultRoles.push("Multimedia");
              if (device.isDefaultCommunications) defaultRoles.push("Comms");
              if (defaultRoles.length === 0 && device.isDefault) defaultRoles.push("Default");
              return (
                <DeviceRow
                  key={device.id}
                  device={device}
                  isA={device.id === view.selection.a}
                  isB={device.id === view.selection.b}
                  onPickA={() => setSelA(device.id)}
                  onPickB={() => setSelB(device.id)}
                  defaultRoles={defaultRoles}
                  containerNames={containerNamesFor(device)}
                />
              );
            })}
          </div>
        </Card>
      </div>
    </div>
  );
}
