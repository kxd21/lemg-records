import type { ReactNode } from "react";

export function StatusPill({ status }: { status: string }) {
  const tone = toneFor(status);
  return (
    <span
      className={`inline-flex items-center rounded-full px-2.5 py-0.5 text-[11px] font-semibold tracking-wide uppercase ${tone}`}
    >
      {status}
    </span>
  );
}

function toneFor(status: string): string {
  if (status === "Delivered" || status === "Backup verified") return "bg-ok/15 text-ok";
  if (status === "Failed") return "bg-bad/15 text-bad";
  if (
    status.includes("Waiting") ||
    status.includes("Needs") ||
    status === "Paused" ||
    status.includes("review")
  )
    return "bg-warn/15 text-warn";
  return "bg-white/10 text-text/80";
}

export function PrimaryButton({
  children,
  onClick,
  disabled,
  type = "button",
}: {
  children: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  type?: "button" | "submit";
}) {
  return (
    <button
      type={type}
      onClick={onClick}
      disabled={disabled}
      className="rounded-md bg-gold px-4 py-2 text-sm font-semibold text-ink disabled:opacity-40 hover:bg-gold-2"
    >
      {children}
    </button>
  );
}

export function GhostButton({
  children,
  onClick,
  disabled,
}: {
  children: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className="rounded-md border border-line px-4 py-2 text-sm text-text/80 hover:bg-panel-2 disabled:opacity-40"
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
      {hint ? <span className="mt-1 block text-xs text-muted">{hint}</span> : null}
    </label>
  );
}

export function inputClass() {
  return "w-full rounded-md border border-line bg-ink px-3 py-2 text-sm text-text outline-none focus:border-gold";
}

export function ProgressBar({ value }: { value: number }) {
  return (
    <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/10">
      <div className="h-full bg-gold transition-all" style={{ width: `${Math.min(100, Math.max(0, value))}%` }} />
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
  return (
    <div className="flex items-center justify-between gap-3 text-sm">
      <span className="text-muted">{label}</span>
      <span className={done ? "text-ok" : failed ? "text-bad" : "text-text"}>
        {done ? "✓" : failed ? "✕" : "·"} {status}
        {extra ? ` ${extra}` : ""}
      </span>
    </div>
  );
}
