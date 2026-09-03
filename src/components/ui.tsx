import type { ReactNode } from "react";

export function StatusPill({ status }: { status: string }) {
  const tone = toneFor(status);
  return (
    <span
      className={`inline-flex items-center rounded-full px-2.5 py-1 text-[11px] font-medium leading-none ${tone}`}
    >
      {status}
    </span>
  );
}

function toneFor(status: string): string {
  const value = status.toLowerCase();
  if (["delivered", "backup verified", "connected", "healthy", "mounted"].includes(value))
    return "bg-ok/10 text-ok ring-1 ring-inset ring-ok/15";
  if (value === "failed")
    return "bg-bad/10 text-bad ring-1 ring-inset ring-bad/15";
  if (value === "detected")
    return "bg-gold/10 text-gold ring-1 ring-inset ring-gold/15";
  if (
    value.includes("waiting") ||
    value.includes("needs") ||
    value === "paused" ||
    value.includes("missing") ||
    value.includes("review") ||
    value === "already ingested"
  )
    return "bg-warn/10 text-warn ring-1 ring-inset ring-warn/15";
  return "bg-white/5 text-text/60 ring-1 ring-inset ring-white/[0.06]";
}

export function PrimaryButton({
  children,
  onClick,
  disabled,
  type = "button",
  size = "default",
}: {
  children: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  type?: "button" | "submit";
  size?: "default" | "sm";
}) {
  return (
    <button
      type={type}
      onClick={onClick}
      disabled={disabled}
      className={`rounded-xl bg-gold font-semibold text-ink shadow-[0_1px_8px_rgba(230,170,53,0.12)] hover:bg-gold-2 disabled:cursor-not-allowed disabled:opacity-40 disabled:shadow-none active:scale-[0.98] ${
        size === "sm" ? "px-3.5 py-2 text-xs" : "px-5 py-2.5 text-sm"
      }`}
    >
      {children}
    </button>
  );
}

export function GhostButton({
  children,
  onClick,
  disabled,
  size = "default",
}: {
  children: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  size?: "default" | "sm";
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className={`rounded-xl bg-white/[0.045] text-text/70 ring-1 ring-inset ring-white/[0.06] hover:bg-white/[0.075] hover:text-text disabled:cursor-not-allowed disabled:opacity-40 active:scale-[0.98] ${
        size === "sm" ? "px-3 py-2 text-xs" : "px-4 py-2.5 text-sm"
      }`}
    >
      {children}
    </button>
  );
}

export function Field({
  label,
  children,
  hint,
}: {
  label: string;
  children: ReactNode;
  hint?: string;
}) {
  return (
    <label className="block">
      <span className="mb-1.5 block text-xs font-medium text-text/70">
        {label}
      </span>
      {children}
      {hint ? <span className="mt-1.5 block text-xs text-muted/70">{hint}</span> : null}
    </label>
  );
}

export function inputClass() {
  return "w-full rounded-xl border border-transparent bg-panel-2 px-3.5 py-2.5 text-sm text-text outline-none ring-1 ring-inset ring-white/[0.06] transition-colors focus:border-gold/40 focus:ring-gold/25 placeholder:text-muted/40";
}

export function ProgressBar({ value, tone = "gold" }: { value: number; tone?: "gold" | "ok" | "bad" }) {
  const color = tone === "ok" ? "bg-ok" : tone === "bad" ? "bg-bad" : "bg-gold";
  const boundedValue = Math.min(100, Math.max(0, value));
  return (
    <div
      className="h-1.5 w-full overflow-hidden rounded-full bg-white/[0.06]"
      role="progressbar"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(boundedValue)}
    >
      <div
        className={`h-full rounded-full transition-all duration-300 ${color}`}
        style={{ width: `${boundedValue}%` }}
      />
    </div>
  );
}

export function CheckRow({
  label,
  status,
  extra,
}: {
  label: string;
  status: string;
  extra?: string;
}) {
  const done = status === "Delivered";
  const failed = status === "Failed";
  const active = status.includes("ing") || status.includes("Copying");
  return (
    <div className="flex items-center justify-between gap-3 text-xs">
      <span className="text-muted">{label}</span>
      <span
        className={
          done ? "text-ok" : failed ? "text-bad" : active ? "text-gold" : "text-text/40"
        }
      >
        {done ? "✓" : failed ? "✕" : active ? "⟳" : "·"} {status}
        {extra ? <span className="ml-1 text-xs text-muted">({extra})</span> : ""}
      </span>
    </div>
  );
}

export function SectionHeader({
  children,
  action,
}: {
  children: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="mb-3 flex items-center justify-between">
      <h2 className="text-sm font-semibold tracking-tight text-text/75">{children}</h2>
      {action}
    </div>
  );
}

export function Card({ children, className = "" }: { children: ReactNode; className?: string }) {
  return (
    <div className={`rounded-2xl border border-white/[0.06] bg-panel/90 shadow-[0_12px_36px_rgba(0,0,0,0.12)] ${className}`}>
      {children}
    </div>
  );
}

export function EmptyState({ children }: { children: ReactNode }) {
  return (
    <div className="rounded-2xl border border-white/[0.05] bg-panel/50 px-6 py-10 text-center text-sm text-muted">
      {children}
    </div>
  );
}
