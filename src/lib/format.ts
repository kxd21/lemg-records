export function bytes(n: number | null | undefined): string {
  if (n == null || Number.isNaN(n)) return "—";
  const k = 1024;
  if (n >= k ** 4) return `${(n / k ** 4).toFixed(2)} TB`;
  if (n >= k ** 3) return `${(n / k ** 3).toFixed(2)} GB`;
  if (n >= k ** 2) return `${(n / k ** 2).toFixed(2)} MB`;
  if (n >= k) return `${(n / k).toFixed(0)} KB`;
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

export function recordingDateTime(value: string | null | undefined): string {
  if (!value) return "Date & time unavailable";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat(undefined, {
    weekday: "short",
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
    second: "2-digit",
    timeZoneName: "short",
  }).format(date);
}

export function statusTone(status: string): string {
  if (["Delivered", "Transcode complete"].includes(status)) return "ok";
  if (["Failed"].includes(status)) return "bad";
  if (status.includes("Waiting") || status.includes("Needs") || status === "Paused") return "warn";
  return "info";
}
