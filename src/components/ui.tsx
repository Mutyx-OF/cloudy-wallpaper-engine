/**
 * UI primitives shared by every page. Styling follows the reference mockup:
 * 10–14px radii, 1px borders on #2b2a37, violet primary, cyan accents.
 */
import type { ButtonHTMLAttributes, InputHTMLAttributes, ReactNode, SelectHTMLAttributes } from "react";
import { useEffect } from "react";

/* --------------------------------------------------------------- button */

type ButtonVariant = "primary" | "secondary" | "ghost" | "outline" | "danger";

const buttonVariants: Record<ButtonVariant, string> = {
  primary:
    "bg-primary border border-primary-line text-white font-bold shadow-[0_6px_22px_rgba(124,58,237,.45)] hover:brightness-110",
  secondary: "bg-hover border border-primary-dim text-text font-semibold hover:border-violet-soft",
  ghost: "bg-transparent border border-transparent text-faint font-semibold hover:bg-white/5",
  outline: "bg-elevated border border-line text-text font-semibold hover:border-violet-soft",
  danger: "bg-transparent border border-danger/40 text-danger font-semibold hover:bg-danger/10",
};

const buttonSizes: Record<"sm" | "md" | "lg", string> = {
  sm: "h-8 px-3 rounded-md text-xs gap-1.5",
  md: "h-9 px-4 rounded-md text-[13px] gap-2",
  lg: "h-11 px-5 rounded-md text-sm gap-2",
};

export function Button({
  variant = "outline",
  size = "md",
  className = "",
  children,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: ButtonVariant;
  size?: "sm" | "md" | "lg";
}) {
  return (
    <button
      type="button"
      className={`inline-flex items-center justify-center whitespace-nowrap transition-colors ${buttonVariants[variant]} ${buttonSizes[size]} ${className}`}
      {...rest}
    >
      {children}
    </button>
  );
}

/* ---------------------------------------------------------------- input */

export function Input({
  className = "",
  ...rest
}: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      className={`h-9 rounded-md border border-line bg-elevated px-3 text-[13px] text-text placeholder:text-dim outline-none transition-colors focus:border-violet-soft ${className}`}
      {...rest}
    />
  );
}

export function Select({
  className = "",
  children,
  ...rest
}: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <select
      className={`h-9 rounded-md border border-line bg-elevated px-2.5 text-[13px] text-text outline-none transition-colors focus:border-violet-soft ${className}`}
      {...rest}
    >
      {children}
    </select>
  );
}

/* --------------------------------------------------------------- toggle */

export function Toggle({
  checked,
  onChange,
  label,
  description,
  disabled,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  description?: string;
  disabled?: boolean;
}) {
  return (
    <label
      className={`flex items-start justify-between gap-6 py-3 ${disabled ? "opacity-50" : "cursor-pointer"}`}
    >
      <span className="min-w-0">
        <span className="block text-[13px] font-semibold text-text">{label}</span>
        {description && (
          <span className="mt-0.5 block text-xs leading-relaxed text-dim">{description}</span>
        )}
      </span>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        className={`relative mt-0.5 h-5 w-9 flex-none rounded-full border transition-colors ${
          checked ? "border-violet-soft bg-primary" : "border-line bg-elevated"
        }`}
      >
        <span
          className={`absolute top-0.5 h-3.5 w-3.5 rounded-full bg-white transition-all ${
            checked ? "left-[18px]" : "left-0.5"
          }`}
        />
      </button>
    </label>
  );
}

/* --------------------------------------------------------------- badges */

export function Chip({
  children,
  tone = "neutral",
  className = "",
}: {
  children: ReactNode;
  tone?: "neutral" | "violet" | "cyan" | "success" | "danger";
  className?: string;
}) {
  const tones = {
    neutral: "border-line bg-elevated text-faint",
    violet: "border-primary-dim bg-primary/15 text-violet-soft",
    cyan: "border-cyan/40 bg-cyan/10 text-cyan-soft",
    success: "border-success/40 bg-success/10 text-success",
    danger: "border-danger/40 bg-danger/10 text-danger",
  };
  return (
    <span
      className={`inline-flex items-center gap-1 rounded-sm border px-2 py-0.5 text-[11px] font-semibold ${tones[tone]} ${className}`}
    >
      {children}
    </span>
  );
}

/* --------------------------------------------------------------- layout */

export function SectionHeader({
  title,
  action,
}: {
  title: string;
  action?: ReactNode;
}) {
  return (
    <div className="mb-3 flex items-center justify-between">
      <h2 className="text-[17px] font-bold tracking-tight">{title}</h2>
      {action}
    </div>
  );
}

/* ------------------------------------------------------------ empty/skel */

export function EmptyState({
  icon,
  title,
  description,
  action,
}: {
  icon: ReactNode;
  title: string;
  description: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center rounded-card border border-dashed border-line px-6 py-14 text-center">
      <div className="mb-4 flex h-12 w-12 items-center justify-center rounded-md border border-line bg-elevated text-violet-soft">
        {icon}
      </div>
      <h3 className="text-sm font-bold text-text">{title}</h3>
      <p className="mt-1.5 max-w-sm text-xs leading-relaxed text-dim">{description}</p>
      {action && <div className="mt-5">{action}</div>}
    </div>
  );
}

export function Skeleton({ className = "" }: { className?: string }) {
  return <div className={`skeleton rounded-md ${className}`} />;
}

export function Spinner({ className = "" }: { className?: string }) {
  return (
    <span
      className={`inline-block h-4 w-4 animate-spin rounded-full border-2 border-white/25 border-t-cyan ${className}`}
      aria-label="Loading"
    />
  );
}

/* -------------------------------------------------------------- tooltip */

export function Tooltip({ label, children }: { label: string; children: ReactNode }) {
  return (
    <span className="tooltip-host inline-flex">
      {children}
      <span className="tooltip-bubble absolute left-1/2 top-full z-50 mt-2 -translate-x-1/2 whitespace-nowrap rounded-md border border-line bg-[#0d0c14] px-2 py-1 text-[11px] font-medium text-faint shadow-lg">
        {label}
      </span>
    </span>
  );
}

/* ---------------------------------------------------------------- modal */

export function Modal({
  open,
  onClose,
  title,
  children,
  width = "max-w-lg",
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  width?: string;
}) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={`w-full ${width} overflow-hidden rounded-card border border-line bg-shell shadow-shell page-enter`}
      >
        <div className="flex items-center justify-between border-b border-line-soft px-5 py-3.5">
          <h3 className="text-sm font-bold">{title}</h3>
          <button
            type="button"
            aria-label="Close dialog"
            onClick={onClose}
            className="flex h-7 w-7 items-center justify-center rounded-md text-dim hover:bg-white/5 hover:text-text"
          >
            ✕
          </button>
        </div>
        <div className="px-5 py-4">{children}</div>
      </div>
    </div>
  );
}
