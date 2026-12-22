import { useCallback, useEffect, useRef, useState } from "react";

import { getAppStatus, getGateSummary } from "../services/backend";
import type { AppStatus, GateSummary, LogInfo, LogLevel } from "../types/commands";

export interface AppStatusState {
  status: AppStatus | null;
  gate: GateSummary | null;
  loading: boolean;
  error: unknown;
  refresh: () => Promise<void>;
  applyLogInfo: (info: LogInfo) => void;
  applyLogLevel: (level: LogLevel) => void;
}

/** Loads the backend status + recorded gate summary and keeps log info in sync with events. */
export function useAppStatus(): AppStatusState {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [gate, setGate] = useState<GateSummary | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<unknown>(null);
  const mounted = useRef(true);
  const retryCount = useRef(0);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const [nextStatus, nextGate] = await Promise.all([getAppStatus(), getGateSummary()]);
      if (!mounted.current) return;
      retryCount.current = 0;
      setStatus(nextStatus);
      setGate(nextGate);
      setError(null);
    } catch (cause) {
      if (!mounted.current) return;
      setError(cause);
    } finally {
      if (mounted.current) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // In dev mode Tauri injects `__TAURI_INTERNALS__` slightly after the first page
  // scripts run, so the very first command can fail with a transient `not_in_tauri`
  // race. Retry a few times while we still have no status instead of staying stuck.
  useEffect(() => {
    if (status || loading || !error) {
      return;
    }
    if (retryCount.current >= 8) {
      return;
    }
    const timer = window.setTimeout(() => {
      retryCount.current += 1;
      void refresh();
    }, 300);
    return () => window.clearTimeout(timer);
  }, [status, loading, error, refresh]);

  const applyLogInfo = useCallback((info: LogInfo) => {
    setStatus((current) => (current ? { ...current, log: info } : current));
  }, []);

  const applyLogLevel = useCallback((level: LogLevel) => {
    setStatus((current) =>
      current ? { ...current, log: { ...current.log, level } } : current,
    );
  }, []);

  return { status, gate, loading, error, refresh, applyLogInfo, applyLogLevel };
}
