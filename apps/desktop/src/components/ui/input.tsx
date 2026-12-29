import * as React from "react";
import { cn } from "@/lib/utils";

const FOCUS_RING_CLASSES =
  "focus:border-[var(--accent-primary)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent-primary)]";

export const Input = React.forwardRef<
  HTMLInputElement,
  React.InputHTMLAttributes<HTMLInputElement>
>(({ className, ...props }, ref) => (
  <input
    ref={ref}
    className={cn(
      "h-9 w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3 text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] disabled:cursor-not-allowed disabled:opacity-50",
      FOCUS_RING_CLASSES,
      className,
    )}
    {...props}
  />
));
Input.displayName = "Input";

export const SelectField = React.forwardRef<
  HTMLSelectElement,
  React.SelectHTMLAttributes<HTMLSelectElement>
>(({ className, ...props }, ref) => (
  <select
    ref={ref}
    className={cn(
      "h-9 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-2.5 text-sm text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-50",
      FOCUS_RING_CLASSES,
      className,
    )}
    {...props}
  />
));
SelectField.displayName = "SelectField";
