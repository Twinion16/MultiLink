import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center gap-1.5 rounded-md border px-2 py-0.5 text-xs font-medium leading-4 whitespace-nowrap",
  {
    variants: {
      tone: {
        neutral:
          "border-[var(--border-subtle)] bg-[var(--bg-elevated)] text-[var(--text-secondary)]",
        accent:
          "border-[color-mix(in_srgb,var(--accent-primary)_35%,transparent)] bg-[var(--accent-soft)] text-[var(--accent-primary)]",
        info: "border-[color-mix(in_srgb,var(--status-info)_35%,transparent)] bg-[var(--status-info-soft)] text-[var(--status-info)]",
        ok: "border-[color-mix(in_srgb,var(--status-ok)_35%,transparent)] bg-[var(--status-ok-soft)] text-[var(--status-ok)]",
        warn: "border-[color-mix(in_srgb,var(--status-warn)_40%,transparent)] bg-[var(--status-warn-soft)] text-[var(--status-warn)]",
        error:
          "border-[color-mix(in_srgb,var(--status-error)_40%,transparent)] bg-[var(--status-error-soft)] text-[var(--status-error)]",
        muted:
          "border-[var(--border-subtle)] bg-[var(--status-muted-soft)] text-[var(--status-muted)]",
      },
    },
    defaultVariants: {
      tone: "neutral",
    },
  },
);

export interface BadgeProps
  extends React.HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof badgeVariants> {}

export function Badge({ className, tone, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ tone, className }))} {...props} />;
}
