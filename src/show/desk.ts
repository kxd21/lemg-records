import { invoke } from "@tauri-apps/api/core";

export interface Me {
  app_ready: boolean;
  connected: boolean;
  name: string;
  email: string;
  team: boolean;
  problem: string | null;
  offline: boolean;
}

export interface Drive {
  name: string;
  path: string;
}

export interface ScanState {
  busy: boolean;
  doing: string;
  done: number;
  total: number;
}

export interface Answers {
  client?: string;
  show?: string;
  start?: string;
  end?: string;
  channels: Record<string, string>;
  angles: Record<string, string>;
  session_titles: Record<string, string>;
  session_days: Record<string, number>;
  session_order: string[];
  first_day?: number;
  include: string[];
  exclude: string[];
  convert: "never" | "hard_to_open" | "all";
  /** A folder already in Dropbox, or "" for a new one. */
  add_to?: string;
}

export const noAnswers: Answers = {
  channels: {},
  angles: {},
  session_titles: {},
  session_days: {},
  session_order: [],
  include: [],
  exclude: [],
  convert: "never",
};

export interface Question {
  id: string;
  kind: "show" | "channel" | "angle" | "day" | "first_day";
  about: string;
  prompt: string;
  detail: string;
  choices: { value: string; label: string }[];
  suggestion: string | null;
}

export interface PlannedFile {
  id: string;
  name: string;
  from: string;
  angle: string;
  to: string;
  size: number;
  duration_ms: number | null;
  convert: boolean;
  hard_to_open: boolean;
  why: string;
}

export interface PlannedSession {
  key: string;
  number: number;
  title: string;
  named: boolean;
  start: string | null;
  files: PlannedFile[];
}

export interface Plan {
  client: string;
  show: string;
  start: string | null;
  end: string | null;
  show_from: string;
  folder: string;
  year: string;
  quarter: number;
  days: { number: number; date: string | null; folder: string; sessions: PlannedSession[] }[];
  left_out: { id: string; from: string; reason: string; size: number; can_include: boolean }[];
  not_recordings: number;
  questions: Question[];
  warnings: string[];
  files: number;
  bytes: number;
  hard_to_open: number;
  can_convert: boolean;
  ready: boolean;
}

export interface DestinationView {
  dest: {
    year: string;
    year_exists: boolean;
    quarter: string;
    quarter_exists: boolean;
    similar: string[];
    personal: boolean;
  };
  path: string;
  space_left: number | null;
}

export interface Link {
  url: string;
  anyone_can_open: boolean;
  can_edit: boolean;
  expires: string | null;
  existing: boolean;
}

export interface JobFile {
  id: string;
  from: string;
  to: string;
  size: number;
  sent: number;
  state: "waiting" | "converting" | "uploading" | "verified" | "different" | "failed" | "skipped";
  error: string | null;
}

export interface Job {
  id: string;
  created: string;
  finished: string | null;
  client: string;
  show: string;
  folder: string;
  path: string;
  files: JobFile[];
  state: "uploading" | "checking" | "done" | "paused" | "needs_you";
  message: string | null;
  link: Link | null;
  bytes_per_sec: number;
}

const call = <T>(name: string, args: Record<string, unknown> = {}) => invoke<T>("desk", { name, args });

export const desk = {
  me: () => call<Me>("me"),
  connect: () => call<Me>("connect"),
  connectStop: () => call<null>("connect_stop"),
  disconnect: () => call<Me>("disconnect"),
  drives: () => call<Drive[]>("drives"),
  scan: (paths: string[]) => call<{ videos: number; unreadable: string[] }>("scan", { paths }),
  scanState: () => call<ScanState>("scan_state"),
  scanStop: () => call<null>("scan_stop"),
  plan: (answers: Answers) => call<Plan>("plan", { answers }),
  destination: (answers: Answers) => call<DestinationView>("destination", { answers }),
  start: (answers: Answers) => call<{ job: string | null; similar: string[] }>("start", { answers }),
  jobs: () => call<Job[]>("jobs"),
  pause: (id: string) => call<null>("pause", { id }),
  resume: (id: string) => call<null>("resume", { id }),
  settle: (id: string, file: string, keepBoth: boolean) => call<null>("settle", { id, file, keep_both: keepBoth }),
  forget: (id: string) => call<null>("forget", { id }),
  copy: (id: string) => call<boolean>("copy", { id }),
  link: (id: string) => call<Link>("link", { id }),
};

export const plain = (e: unknown) => String(e).replace(/^Error:\s*/, "");

export function size(n: number): string {
  if (n >= 1e12) return `${(n / 1e12).toFixed(1)} TB`;
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} MB`;
  return `${Math.max(1, Math.round(n / 1e3))} KB`;
}

export function length(ms: number | null): string {
  if (!ms) return "";
  const m = Math.round(ms / 60000);
  if (m < 1) return `${Math.round(ms / 1000)} sec`;
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} hr ${m % 60} min`;
}

export const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
