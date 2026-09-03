export function bytes(n: number | null | undefined): string {
  if (n == null || Number.isNaN(n)) return "—";
  const k = 1024;
  if (n >= k * k * k) return `${(n / (k * k * k)).toFixed(2)} TB`;
  if (n >= k * k) return `${(n / (k * k)).toFixed(2)} GB`;
  if (n >= k) return `${(n / k).toFixed(0)} MB`;
  return `${n} B`;
}

export function duration(ms: number | null | undefined): string {
  if (!ms || ms <= 0) return "—";
  const total = Math.round(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}h ${m.toString().padStart(2, "0")}m`;
  if (m > 0) return `${m}m ${s.toString().padStart(2, "0")}s`;
  return `${s}s`;
}

export function eta(seconds: number | null | undefined): string {
  if (seconds == null || seconds < 0) return "—";
  return duration(seconds * 1000);
}

export function pct(n: number | null | undefined): string {
  return `${Math.round(n ?? 0)}%`;
}

export function statusTone(status: string): string {
  if (["Delivered", "Transcode complete"].includes(status)) return "ok";
  if (["Failed"].includes(status)) return "bad";
  if (status.includes("Waiting") || status.includes("Needs") || status === "Paused") return "warn";
  return "info";
}
