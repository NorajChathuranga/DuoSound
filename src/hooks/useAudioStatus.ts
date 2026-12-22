import { useCallback, useEffect, useRef, useState } from "react";

import { getAudioStatus } from "../services/backend";
import type { AudioStatus } from "../types/commands";
import type { BackendEvent } from "../types/events";
import { useBackendEvents } from "./useBackendEvents";

export interface AudioStatusState {
  status: AudioStatus | null;
  loading: boolean;
  error: unknown;
  /** Replace the local snapshot with the result of a command. */
  applyStatus: (status: AudioStatus) => void;
  /** Fetch status again from Rust. */
  reload: () => Promise<void>;
}

/**
 * Live audio session status. Commands return the status synchronously and the
 * engine also pushes `audio-stats` (about 30/s while running), which replaces
 * the snapshot here. Nothing is estimated in the frontend.
 */
export function useAudioStatus(): AudioStatusState {
  const [status, setStatus] = useState<AudioStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<unknown>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const applyStatus = useCallback((next: AudioStatus) => {
    setStatus(next);
    setError(null);
  }, []);

  const reload = useCallback(async () => {
    try {
      const next = await getAudioStatus();
      if (mounted.current) {
        setStatus(next);
        setError(null);
      }
    } catch (cause) {
      if (mounted.current) {
        setError(cause);
      }
    } finally {
      if (mounted.current) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  useBackendEvents(
    useCallback((event: BackendEvent) => {
      if (event.type === "audio-stats") {
        setStatus(event.payload.status);
        setLoading(false);
        setError(null);
      }
    }, []),
  );

  return { status, loading, error, applyStatus, reload };
}
