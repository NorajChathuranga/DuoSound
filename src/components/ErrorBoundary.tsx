import { Component, type ErrorInfo, type ReactNode } from "react";
import { AlertOctagon, RotateCcw } from "lucide-react";

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
}

/** Catches render errors anywhere below it and shows a recoverable fallback. */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Uncaught UI error", error, info.componentStack);
  }

  private reset = () => {
    this.setState({ error: null });
  };

  render() {
    if (this.state.error) {
      return (
        <div className="flex min-h-screen items-center justify-center bg-slate-950 p-6 text-slate-100">
          <div className="w-full max-w-lg rounded-xl border border-rose-500/40 bg-slate-900 p-6 shadow-2xl">
            <div className="flex items-center gap-3 text-rose-300">
              <AlertOctagon className="h-6 w-6" aria-hidden="true" />
              <h1 className="text-lg font-semibold">The DuoSound interface hit an error</h1>
            </div>
            <p className="mt-3 text-sm text-slate-300">
              The audio engine is not running in Milestone 1, so nothing is affected on the
              hardware side. You can try rendering the screen again or reload the window.
            </p>
            <pre className="mt-4 max-h-40 overflow-auto rounded-lg bg-slate-950 p-3 font-mono text-xs text-rose-200">
              {this.state.error.message}
            </pre>
            <div className="mt-5 flex gap-3">
              <button
                type="button"
                onClick={this.reset}
                className="inline-flex items-center gap-2 rounded-lg bg-sky-500 px-3 py-1.5 text-sm font-medium text-slate-950 hover:bg-sky-400"
              >
                <RotateCcw className="h-4 w-4" aria-hidden="true" />
                Try again
              </button>
              <button
                type="button"
                onClick={() => window.location.reload()}
                className="rounded-lg border border-slate-700 px-3 py-1.5 text-sm font-medium text-slate-200 hover:bg-slate-800"
              >
                Reload window
              </button>
            </div>
          </div>
        </div>
      );
    }

    return this.props.children;
  }
}
