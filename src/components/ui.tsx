import type { ReactNode } from "react";

export function StatusPill({ status }: { status: string }) {
  const tone = toneFor(status);
  return (
    <span
      className={`inline-flex items-center rounded-full px-2 py-0.5 text-[10px] font-semibold tracking-wider uppercase leading-none ${tone}`}
    >
      {status}
    </span>
  );
}

function toneFor(status: string): string {
  if (status === "Delivered" || status === "Backup verified" || status === "Connected" || status === "Healthy" || status === "Mounted")
    return "bg-ok/10 text-ok ring-1 ring-ok/20";
  if (status === "Failed")
    return "bg-bad/10 text-bad ring-1 ring-bad/20";
  if (status === "Detected")
    return "bg-gold/10 text-gold ring-1 ring-gold/20";
  if (
    status.includes("Waiting") ||
    status.includes("Needs") ||
    status === "Paused" ||
    status === "Missing" ||
    status.includes("review") ||
    status === "Already ingested"
  )
    return "bg-warn/10 text-warn ring-1 ring-warn/20";
  return "bg-white/5 text-text/60 ring-1 ring-white/10";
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
      className={`rounded-lg bg-gold font-semibold text-ink shadow-sm shadow-gold/20 disabled:opacity-40 disabled:shadow-none hover:bg-gold-2 hover:shadow-gold/30 active:scale-[0.98] ${
        size === "sm" ? "px-3 py-1.5 text-xs" : "px-5 py-2.5 text-sm"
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
      className={`rounded-lg border border-line text-text/70 hover:border-text/20 hover:bg-panel-2 hover:text-text disabled:opacity-40 active:scale-[0.98] ${
        size === "sm" ? "px-2.5 py-1 text-xs" : "px-4 py-2 text-sm"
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
      <span className="mb-1.5 block text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">
        {label}
      </span>
      {children}
      {hint ? <span className="mt-1.5 block text-xs text-muted/70">{hint}</span> : null}
    </label>
  );
}

export function inputClass() {
  return "w-full rounded-lg border border-line bg-ink px-3 py-2 text-sm text-text outline-none transition-colors focus:border-gold focus:ring-1 focus:ring-gold/30 placeholder:text-muted/40";
}

export function ProgressBar({ value, tone = "gold" }: { value: number; tone?: "gold" | "ok" | "bad" }) {
  const color = tone === "ok" ? "bg-ok" : tone === "bad" ? "bg-bad" : "bg-gold";
  return (
    <div className="h-1 w-full overflow-hidden rounded-full bg-white/5">
      <div
        className={`h-full rounded-full transition-all duration-300 ${color}`}
        style={{ width: `${Math.min(100, Math.max(0, value))}%` }}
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
    <div className="flex items-center justify-between gap-3 text-sm">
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
    <div className="mb-2.5 flex items-center justify-between">
      <h2 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">{children}</h2>
      {action}
    </div>
  );
}

export function Card({ children, className = "" }: { children: ReactNode; className?: string }) {
  return (
    <div className={`rounded-xl border border-line bg-panel ${className}`}>
      {children}
    </div>
  );
}

export function EmptyState({ children }: { children: ReactNode }) {
  return (
    <div className="rounded-xl border border-dashed border-line/60 px-6 py-10 text-center text-sm text-muted">
      {children}
    </div>
  );
}
