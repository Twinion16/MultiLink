import { Component, type ReactNode } from "react";

interface Props {
  title: string;
  detail: string;
  children: ReactNode;
}

export class ErrorBoundary extends Component<Props, { error: Error | null }> {
  state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: unknown) {
    return { error: error instanceof Error ? error : new Error(String(error)) };
  }

  render() {
    if (!this.state.error) return this.props.children;
    // Plain markup only: this must render even if shared components are what failed.
    return (
      <div
        role="alert"
        className="m-4 space-y-2 rounded-lg border border-[var(--status-error)] bg-[var(--bg-surface)] p-4 text-sm text-[var(--text-primary)]"
      >
        <p className="font-semibold">{this.props.title}</p>
        <p className="text-[var(--text-secondary)]">{this.props.detail}</p>
        <p className="font-mono text-xs text-[var(--text-secondary)]">{this.state.error.message}</p>
        <button
          type="button"
          className="cursor-pointer rounded-md border border-[var(--border-strong)] px-3 py-1.5 text-xs font-medium"
          onClick={() => window.location.reload()}
        >
          Reload window
        </button>
      </div>
    );
  }
}
