import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

/**
 * Composable status indicator pill adapted from the MIT-licensed Kibo UI
 * Status pattern inspected on 21st.dev, tuned to MultiLink CSS semantic tokens.
 */
const statusVariants = cva(
  "inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium leading-4 whitespace-nowrap",
  {
    variants: {
      tone: {
        ok: "border-[color-mix(in_srgb,var(--status-ok)_35%,transparent)] bg-[var(--status-ok-soft)] text-[var(--status-ok)]",
        info: "border-[color-mix(in_srgb,var(--status-info)_35%,transparent)] bg-[var(--status-info-soft)] text-[var(--status-info)]",
        warn: "border-[color-mix(in_srgb,var(--status-warn)_40%,transparent)] bg-[var(--status-warn-soft)] text-[var(--status-warn)]",
        error:
          "border-[color-mix(in_srgb,var(--status-error)_40%,transparent)] bg-[var(--status-error-soft)] text-[var(--status-error)]",
        accent:
          "border-[color-mix(in_srgb,var(--accent-primary)_35%,transparent)] bg-[var(--accent-soft)] text-[var(--accent-primary)]",
        neutral:
          "border-[var(--border-subtle)] bg-[var(--bg-elevated)] text-[var(--text-secondary)]",
        muted:
          "border-[var(--border-subtle)] bg-[var(--status-muted-soft)] text-[var(--status-muted)]",
      },
    },
    defaultVariants: {
      tone: "neutral",
    },
  },
);

export interface StatusProps
  extends React.HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof statusVariants> {}

export function Status({ className, tone, ...props }: StatusProps) {
  return <span className={cn(statusVariants({ tone }), className)} {...props} />;
}

export function StatusIndicator({
  pulse = false,
  className,
}: {
  pulse?: boolean;
  className?: string;
}) {
  return (
    <span className={cn("relative flex h-2 w-2 shrink-0 items-center justify-center", className)} aria-hidden="true">
      {pulse ? (
        <span className="absolute inline-flex h-full w-full rounded-full bg-current opacity-60 status-pulse" />
      ) : null}
      <span className="relative inline-flex h-1.5 w-1.5 rounded-full bg-current" />
    </span>
  );
}

export function StatusLabel({
  className,
  ...props
}: React.HTMLAttributes<HTMLSpanElement>) {
  return <span className={cn("leading-none", className)} {...props} />;
}
