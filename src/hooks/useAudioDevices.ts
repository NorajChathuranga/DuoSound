import { useCallback, useEffect, useRef, useState } from "react";

import { getAudioDevices, refreshAudioDevices } from "../services/backend";
import type { AudioDevicesView, OutputSelection } from "../types/commands";
import type { BackendEvent } from "../types/events";
import { useBackendEvents } from "./useBackendEvents";

export interface AudioDevicesState {
  view: AudioDevicesView | null;
  loading: boolean;
  refreshing: boolean;
  error: unknown;
  refresh: () => Promise<void>;
  reload: () => Promise<void>;
  applySelection: (selection: OutputSelection, warnings: string[]) => void;
  applyView: (view: AudioDevicesView) => void;
}

/**
 * Live device snapshot + stored output selection. Keeps itself current with
 * `devices-changed` and `output-selection-changed` events pushed by Rust.
 */
export function useAudioDevices(): AudioDevicesState {
  const [view, setView] = useState<AudioDevicesView | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const reload = useCallback(async () => {
    try {
      const next = await getAudioDevices();
      if (mounted.current) {
        setView(next);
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

  const refresh = useCallback(async () => {
    setRefreshing(true);
    try {
      const next = await refreshAudioDevices();
      if (mounted.current) {
        setView(next);
        setError(null);
      }
    } catch (cause) {
      if (mounted.current) {
        setError(cause);
      }
    } finally {
      if (mounted.current) {
        setRefreshing(false);
      }
    }
  }, []);

  const applySelection = useCallback((selection: OutputSelection, warnings: string[]) => {
    setView((current) =>
      current ? { ...current, selection, selectionWarnings: warnings } : current,
    );
  }, []);

  const applyView = useCallback((next: AudioDevicesView) => {
    setView(next);
    setError(null);
    setLoading(false);
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  useBackendEvents(
    useCallback(
      (event: BackendEvent) => {
        if (event.type === "devices-changed") {
          setView((current) =>
            current ? { ...current, snapshot: event.payload.snapshot } : current,
          );
        } else if (event.type === "output-selection-changed") {
          setView((current) =>
            current
              ? {
                  ...current,
                  selection: event.payload.selection,
                  selectionWarnings: event.payload.warnings,
                }
              : current,
          );
        }
      },
      [],
    ),
  );

  return { view, loading, refreshing, error, refresh, reload, applySelection, applyView };
}
