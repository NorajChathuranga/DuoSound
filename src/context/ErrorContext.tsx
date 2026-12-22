import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";

import { toBackendError } from "../services/backend";

export interface ErrorNotice {
  id: number;
  title: string;
  message: string;
  code?: string;
  timestamp: string;
}

interface ErrorContextValue {
  notices: ErrorNotice[];
  reportError: (error: unknown, title?: string) => void;
  dismissError: (id: number) => void;
  clearErrors: () => void;
}

const ErrorContext = createContext<ErrorContextValue | null>(null);

/**
 * Application-wide error handling: backend command failures, render errors caught by
 * `ErrorBoundary`, and unhandled promise rejections / window errors are surfaced as
 * dismissible notices instead of being swallowed.
 */
export function ErrorProvider({ children }: { children: ReactNode }) {
  const [notices, setNotices] = useState<ErrorNotice[]>([]);
  const nextId = useRef(1);

  const reportError = useCallback((error: unknown, title?: string) => {
    const normalized = toBackendError(error);
    const notice: ErrorNotice = {
      id: nextId.current++,
      title: title ?? "Something went wrong",
      message: normalized.message,
      code: normalized.code,
      timestamp: new Date().toISOString(),
    };
    setNotices((current) => {
      // Collapse identical consecutive errors so a failing poll does not flood the UI.
      if (
        current.length > 0 &&
        current[current.length - 1].code === notice.code &&
        current[current.length - 1].message === notice.message
      ) {
        return current;
      }
      return [...current.slice(-4), notice];
    });
  }, []);

  const dismissError = useCallback((id: number) => {
    setNotices((current) => current.filter((notice) => notice.id !== id));
  }, []);

  const clearErrors = useCallback(() => setNotices([]), []);

  useEffect(() => {
    const onUnhandledRejection = (event: PromiseRejectionEvent) => {
      reportError(event.reason, "Unhandled promise rejection");
    };
    const onWindowError = (event: ErrorEvent) => {
      reportError(event.error ?? event.message, "Unexpected UI error");
    };
    window.addEventListener("unhandledrejection", onUnhandledRejection);
    window.addEventListener("error", onWindowError);
    return () => {
      window.removeEventListener("unhandledrejection", onUnhandledRejection);
      window.removeEventListener("error", onWindowError);
    };
  }, [reportError]);

  const value = useMemo(
    () => ({ notices, reportError, dismissError, clearErrors }),
    [notices, reportError, dismissError, clearErrors],
  );

  return <ErrorContext.Provider value={value}>{children}</ErrorContext.Provider>;
}

export function useErrorReporter(): ErrorContextValue {
  const context = useContext(ErrorContext);
  if (!context) {
    throw new Error("useErrorReporter must be used inside <ErrorProvider>");
  }
  return context;
}
