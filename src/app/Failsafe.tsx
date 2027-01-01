import { Component, type ErrorInfo, type ReactNode } from "react";
import { Button } from "../components/basics";
import { ipc } from "../lib/ipc";

const report = (error: unknown, where = "") => {
  const detail = error instanceof Error ? (error.stack ?? error.message) : String(error);
  void ipc.reportFault(`${detail}${where}`).catch(() => {});
};

/** Reports errors no component caught. */
export function watchForFaults() {
  window.addEventListener("error", (e) => report(e.error ?? e.message));
  window.addEventListener("unhandledrejection", (e) => report(e.reason));
}

/** Replaces a broken interface with a way out. Playback runs elsewhere and carries on. */
export class Failsafe extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    report(error, info.componentStack ?? "");
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <main className="mx-auto max-w-xl px-8 py-24" role="alert">
        <h1 className="text-title">This window stopped working</h1>
        <p className="mt-3 leading-relaxed text-soft">
          Your music and library are not affected. Reload the window to carry on. A report was saved in the logs folder.
        </p>
        <div className="mt-6 flex gap-2">
          <Button lit onClick={() => window.location.reload()}>Reload the window</Button>
          <Button onClick={() => void ipc.showLogs()}>Open the logs folder</Button>
        </div>
      </main>
    );
  }
}
