import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

export interface KpiMetricCardProps {
  label: string;
  value: string;
  unit?: string;
  detail: string;
  icon?: ReactNode;
  accent?: "primary" | "ok" | "neutral";
  valueTestId?: string;
  compact?: boolean;
  className?: string;
}

/**
 * Infrastructure KPI card adapted from 21st.dev monitoring stat card idioms.
 * Keeps missing data strictly uninterpolated ("—") with tabular alignment.
 */
export function KpiMetricCard({
  label,
  value,
  unit,
  detail,
  icon,
  accent = "neutral",
  valueTestId,
  compact = false,
  className,
}: KpiMetricCardProps) {
  const iconTone =
    accent === "primary"
      ? "border-[color-mix(in_srgb,var(--accent-primary)_30%,transparent)] bg-[var(--accent-soft)] text-[var(--accent-primary)]"
      : accent === "ok"
        ? "border-[color-mix(in_srgb,var(--status-ok)_30%,transparent)] bg-[var(--status-ok-soft)] text-[var(--status-ok)]"
        : "border-[var(--border-subtle)] bg-[var(--bg-surface)] text-[var(--text-secondary)]";

  return (
    <div
      className={cn(
        "rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)]",
        compact ? "px-3.5 py-2.5" : "p-3.5",
        className,
      )}
    >
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-[var(--text-secondary)] truncate">{label}</span>
        {icon ? (
          <span
            className={cn(
              "inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-md border",
              iconTone,
            )}
            aria-hidden="true"
          >
            {icon}
          </span>
        ) : null}
      </div>

      <div className="mt-1.5 flex items-baseline gap-1.5">
        <span
          className={cn(
            "font-semibold tracking-tight tabular-nums text-[var(--text-primary)]",
            compact ? "text-xl leading-7" : "text-[26px] leading-8",
          )}
          data-testid={valueTestId}
        >
          {value}
        </span>
        {unit ? (
          <span className="text-xs font-medium text-[var(--text-muted)]">{unit}</span>
        ) : null}
      </div>

      <p className="mt-1 text-[11px] leading-4 text-[var(--text-muted)] tabular-nums truncate" title={detail}>
        {detail}
      </p>
    </div>
  );
}
