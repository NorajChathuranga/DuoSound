import { useEffect, useRef } from "react";

import { subscribeBackendEvents } from "../services/backend";
import type { BackendEvent } from "../types/events";

/** Subscribes to typed backend events for the lifetime of the component. */
export function useBackendEvents(onEvent: (event: BackendEvent) => void) {
  const handler = useRef(onEvent);

  useEffect(() => {
    handler.current = onEvent;
  }, [onEvent]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    subscribeBackendEvents((event) => {
      if (!disposed) {
        handler.current(event);
      }
    })
      .then((stop) => {
        if (disposed) {
          stop();
        } else {
          unlisten = stop;
        }
      })
      .catch(() => {
        // Event bridge unavailable (e.g. plain browser preview); commands still work.
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
}
