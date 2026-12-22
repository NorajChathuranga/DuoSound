import { useCallback, useEffect, useState } from "react";
import {
  AudioLines,
  Info,
  LayoutDashboard,
  Settings,
  Share2,
  Speaker,
  WifiOff,
  type LucideIcon,
} from "lucide-react";

import { Badge } from "./components/Badge";
import { ErrorBanner } from "./components/ErrorBanner";
import { EvidenceBadge } from "./components/EvidenceBadge";
import { useErrorReporter } from "./context/ErrorContext";
import { useAppStatus } from "./hooks/useAppStatus";
import { useBackendEvents } from "./hooks/useBackendEvents";
import { AboutPage } from "./pages/AboutPage";
import { AudioDevicesPage } from "./pages/AudioDevicesPage";
import { AudioSharingPage } from "./pages/AudioSharingPage";
import { DashboardPage } from "./pages/DashboardPage";
import { SettingsPage } from "./pages/SettingsPage";
import type { BackendEvent } from "./types/events";
import type { PageId } from "./types/navigation";

const NAV_ITEMS: { id: PageId; label: string; icon: LucideIcon }[] = [
  { id: "dashboard", label: "Dashboard", icon: LayoutDashboard },
  { id: "devices", label: "Audio Devices", icon: Speaker },
  { id: "sharing", label: "Audio Sharing", icon: Share2 },
  { id: "settings", label: "Settings", icon: Settings },
  { id: "about", label: "About", icon: Info },
];

export default function App() {
  const [page, setPage] = useState<PageId>("dashboard");
  const { status, gate, loading, error, refresh, applyLogInfo, applyLogLevel } = useAppStatus();
  const { reportError } = useErrorReporter();

  const onBackendEvent = useCallback(
    (event: BackendEvent) => {
      switch (event.type) {
        case "backend-ready":
          void refresh();
          break;
        case "log-level-changed":
          applyLogLevel(event.payload.current);
          break;
        case "output-failed":
          // The failed output stays visible in the status cards; surface the
          // failure as a dismissible notice instead of hiding it.
          reportError(
            new Error(
              `Output ${event.payload.output.toUpperCase()} (${event.payload.endpointName}) stopped: ${event.payload.reason}`,
            ),
            "An audio output failed",
          );
          break;
        case "source-ended":
          reportError(
            new Error(`The shared source ended: ${event.payload.reason}`),
            "Audio source ended",
          );
          break;
        case "devices-changed":
        case "output-selection-changed":
        case "audio-stats":
          // Handled by the live page hooks (`useAudioDevices`, `useAudioStatus`).
          break;
      }
    },
    [refresh, applyLogLevel, reportError],
  );
  useBackendEvents(onBackendEvent);

  useEffect(() => {
    if (error) {
      reportError(error, "Backend request failed");
    }
  }, [error, reportError]);

  const gateOutcome = gate?.outcome ?? status?.gateOutcome;
  const gateEvidence = gate?.evidence ?? status?.gateEvidence;

  return (
    <div className="flex h-full min-h-screen bg-slate-950 text-slate-100">
      <aside className="flex w-60 shrink-0 flex-col border-r border-slate-800/80 bg-slate-950/90">
        <div className="flex items-center gap-3 px-5 py-5">
          <div className="flex h-9 w-9 items-center justify-center rounded-lg bg-gradient-to-br from-sky-400 to-indigo-500 text-slate-950 shadow-lg shadow-sky-500/20">
            <AudioLines className="h-5 w-5" aria-hidden="true" />
          </div>
          <div>
            <div className="text-base font-semibold tracking-tight text-white">DuoSound</div>
            <div className="text-[11px] uppercase tracking-wider text-slate-500">
              Audio sharing
            </div>
          </div>
        </div>

        <nav className="flex-1 space-y-1 px-3 py-2" aria-label="Main navigation">
          {NAV_ITEMS.map((item) => {
            const Icon = item.icon;
            const active = page === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setPage(item.id)}
                aria-current={active ? "page" : undefined}
                className={`flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-colors ${
                  active
                    ? "bg-sky-500/10 text-sky-300"
                    : "text-slate-400 hover:bg-slate-900 hover:text-slate-200"
                }`}
              >
                <Icon className="h-4 w-4 shrink-0" aria-hidden="true" />
                {item.label}
              </button>
            );
          })}
        </nav>

        <div className="space-y-2 border-t border-slate-800/80 px-5 py-4">
          {gateOutcome && (
            <div className="flex flex-wrap items-center gap-1.5">
              <Badge
                tone={
                  gateOutcome === "GO"
                    ? "success"
                    : gateOutcome === "CONDITIONAL GO"
                      ? "warning"
                      : "danger"
                }
              >
                Gate: {gateOutcome}
              </Badge>
              {gateEvidence && <EvidenceBadge label={gateEvidence} />}
            </div>
          )}
          <div className="flex items-center gap-2 text-xs text-slate-400">
            {status ? (
              <>
                <span className="relative flex h-2 w-2">
                  <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-400 opacity-60" />
                  <span className="relative inline-flex h-2 w-2 rounded-full bg-emerald-400" />
                </span>
                Backend connected
              </>
            ) : (
              <>
                <WifiOff className="h-3.5 w-3.5 text-rose-400" aria-hidden="true" />
                Backend unavailable
              </>
            )}
          </div>
        </div>
      </aside>

      <main className="min-w-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-6xl px-8 py-7">
          <ErrorBanner />
          {page === "dashboard" && (
            <DashboardPage
              status={status}
              gate={gate}
              loading={loading}
              error={error}
              onRefresh={refresh}
              onNavigate={setPage}
            />
          )}
          {page === "devices" && <AudioDevicesPage onNavigate={setPage} />}
          {page === "sharing" && <AudioSharingPage onNavigate={setPage} />}
          {page === "settings" && <SettingsPage status={status} onLogInfoApplied={applyLogInfo} />}
          {page === "about" && <AboutPage />}
        </div>
      </main>
    </div>
  );
}
