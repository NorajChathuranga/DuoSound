import { AlertTriangle, X } from "lucide-react";

import { useErrorReporter } from "../context/ErrorContext";

/** Dismissible stack of application-wide error notices. */
export function ErrorBanner() {
  const { notices, dismissError } = useErrorReporter();

  if (notices.length === 0) {
    return null;
  }

  return (
    <div className="mb-5 space-y-2" role="alert" aria-live="assertive">
      {notices.map((notice) => (
        <div
          key={notice.id}
          className="flex items-start gap-3 rounded-lg border border-rose-500/40 bg-rose-950/50 px-4 py-3 text-sm text-rose-100"
        >
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-rose-400" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <p className="font-semibold">
              {notice.title}
              {notice.code && (
                <span className="ml-2 rounded bg-rose-500/20 px-1.5 py-0.5 font-mono text-[11px] font-normal text-rose-200">
                  {notice.code}
                </span>
              )}
            </p>
            <p className="mt-0.5 break-words text-rose-200/90">{notice.message}</p>
          </div>
          <button
            type="button"
            onClick={() => dismissError(notice.id)}
            className="rounded p-1 text-rose-300 transition-colors hover:bg-rose-500/20 hover:text-rose-100"
            aria-label="Dismiss error"
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>
      ))}
    </div>
  );
}
