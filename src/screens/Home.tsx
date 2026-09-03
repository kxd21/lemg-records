import { useEffect, useMemo, useState } from "react";
import { bytes } from "../lib/format";
import type { DetectedVolume, DriveSession, HomeState, IngestListItem } from "../lib/api";
import { api } from "../lib/api";
import { GhostButton, PrimaryButton, StatusPill } from "../components/ui";
import { UpdateBanner } from "../components/UpdateBanner";

export function HomeScreen({
  home,
  onSelectVolume,
  onOpenIngest,
  onOpenShow,
  onSettings,
  onCommandCenter,
  onClearRecents,
}: {
  home: HomeState;
  onSelectVolume: (v: DetectedVolume) => void;
  onOpenIngest: (id: number) => void;
  onOpenShow: (id: number) => void;
  onSettings: () => void;
  onCommandCenter: () => void;
  onClearRecents?: () => void;
}) {
  const waiting = home.volumes.filter((v) => !v.is_network);
  const hasProblems = home.problems.length > 0;
  const hasActive = home.active_ingests.length > 0;

  const engineLabel = home.media_engine?.healthy
    ? home.media_engine.videotoolbox_ok
      ? "VT Ready"
      : "SW Ready"
    : home.ffmpeg_ok
      ? "Degraded"
      : "Missing";

  return (
    <div className="mx-auto flex max-w-4xl flex-col gap-6 px-6 py-8">
      {/* ── Header ── */}
      <header className="flex items-center justify-between">
        <div>
          <p className="text-[11px] font-semibold uppercase tracking-[0.22em] text-gold">
            LEMG Records
          </p>
          <h1 className="mt-1 text-2xl font-semibold tracking-tight">
            {hasActive ? "Working" : waiting.length > 0 ? "Media detected" : "Waiting for media"}
          </h1>
        </div>
        <div className="flex gap-2">
          <GhostButton onClick={onCommandCenter}>Command Center</GhostButton>
          <GhostButton onClick={onSettings}>Settings</GhostButton>
        </div>
      </header>

      {/* ── System status bar ── */}
      <div className="flex items-center gap-2 text-xs">
        <Dot ok={!!home.media_engine?.healthy || home.ffmpeg_ok} />
        <span className="text-muted">Engine {engineLabel}</span>
        <span className="text-muted/40">·</span>
        <Dot ok={home.dropbox_connected} />
        <span className="text-muted">{home.dropbox_connected ? "Dropbox" : "Dropbox off"}</span>
        <span className="text-muted/40">·</span>
        <Dot ok={home.nas_available} />
        <span className="text-muted">
          {!home.nas_configured ? "NAS not set" : home.nas_available ? "NAS" : "NAS offline"}
        </span>
      </div>

      {/* ── OTA update banner ── */}
      <UpdateBanner />

      {/* ── Engine warning (only if broken) ── */}
      {(home.media_engine && !home.media_engine.healthy) || !home.ffmpeg_ok ? (
        <div className="rounded-lg border border-bad/40 bg-bad/10 px-4 py-2.5 text-sm text-bad">
          Media engine unavailable — transcoding is blocked.{" "}
          <span className="text-bad/70">{home.media_engine?.message || home.ffmpeg_error}</span>
        </div>
      ) : null}

      {/* ── Problems banner (only if any) ── */}
      {hasProblems ? (
        <section>
          <h2 className="mb-2 text-[11px] font-semibold uppercase tracking-[0.16em] text-bad">
            {home.problems.length} problem{home.problems.length === 1 ? "" : "s"}
          </h2>
          <div className="divide-y divide-bad/20 rounded-xl border border-bad/30 bg-bad/5">
            {home.problems.map((i) => (
              <IngestRow key={i.id} item={i} onOpen={onOpenIngest} />
            ))}
          </div>
        </section>
      ) : null}

      {/* ── Detected volumes ── */}
      {waiting.length > 0 ? (
        <section>
          <h2 className="mb-2 text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">
            New media
          </h2>
          <div className="grid gap-2">
            {waiting.map((v) => (
              <button
                key={v.mount_path}
                onClick={() => onSelectVolume(v)}
                className="flex items-center justify-between rounded-xl border border-line bg-panel px-4 py-3 text-left hover:border-gold/60"
              >
                <div className="min-w-0">
                  <p className="font-medium">{v.media_name || v.name}</p>
                  <p className="mt-0.5 text-xs text-muted">
                    {bytes(v.capacity_bytes)} · {v.protocol || "Volume"}
                    {v.media_file_count
                      ? ` · ${v.media_file_count} files`
                      : ""}
                  </p>
                </div>
                <StatusPill status="Detected" />
              </button>
            ))}
          </div>
        </section>
      ) : !hasActive ? (
        <div className="rounded-xl border border-dashed border-line px-6 py-12 text-center text-sm text-muted">
          Connect a USB or Thunderbolt SSD to get started.
        </div>
      ) : null}

      {/* ── Active transfers ── */}
      {hasActive ? (
        <section>
          <h2 className="mb-2 text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">
            Active
          </h2>
          <div className="divide-y divide-line rounded-xl border border-line bg-panel">
            {home.active_ingests.map((i) => (
              <IngestRow key={i.id} item={i} onOpen={onOpenIngest} />
            ))}
          </div>
        </section>
      ) : null}

      {/* ── Shows ── */}
      {(home.shows || []).length > 0 ? (
        <section>
          <h2 className="mb-2 text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">
            Shows
          </h2>
          <div className="divide-y divide-line rounded-xl border border-line bg-panel">
            {(home.shows || []).map((s) => (
              <button
                key={s.id}
                onClick={() => onOpenShow(s.id)}
                className="flex w-full items-center justify-between px-4 py-2.5 text-left hover:bg-panel-2"
              >
                <div className="min-w-0">
                  <p className="font-medium">{s.name}</p>
                  <p className="text-xs text-muted">
                    {s.start_date}
                    {s.end_date !== s.start_date ? ` → ${s.end_date}` : ""}
                    {" · "}
                    {s.received}/{s.expected} received
                    {s.missing > 0 ? ` · ${s.missing} missing` : ""}
                  </p>
                </div>
                <StatusPill status={s.missing > 0 ? "Missing" : "Healthy"} />
              </button>
            ))}
          </div>
        </section>
      ) : null}

      {/* ── Recent (collapsed to save space when empty) ── */}
      {home.recent_ingests.length > 0 ? (
        <section>
          <div className="mb-2 flex items-center justify-between">
            <h2 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">
              Recent
            </h2>
            <button
              onClick={async () => {
                await api.clearRecents();
                onClearRecents?.();
              }}
              className="text-[11px] text-muted hover:text-text"
            >
              Clear
            </button>
          </div>
          <div className="divide-y divide-line rounded-xl border border-line bg-panel">
            {home.recent_ingests.map((i) => (
              <IngestRow key={i.id} item={i} onOpen={onOpenIngest} />
            ))}
          </div>
        </section>
      ) : null}
    </div>
  );
}

/* ── Small helpers ── */

function Dot({ ok }: { ok: boolean }) {
  return (
    <span
      className={`inline-block h-1.5 w-1.5 rounded-full ${ok ? "bg-ok" : "bg-warn"}`}
    />
  );
}

function IngestRow({
  item,
  onOpen,
}: {
  item: IngestListItem;
  onOpen: (id: number) => void;
}) {
  return (
    <button
      onClick={() => onOpen(item.id)}
      className="flex w-full items-center justify-between px-4 py-2.5 text-left hover:bg-panel-2"
    >
      <div className="min-w-0">
        <p className="font-medium">{item.show_name || "Untitled show"}</p>
        <p className="text-xs text-muted">
          {item.show_date} · {item.delivered_count}/{item.recording_count} delivered
        </p>
      </div>
      <StatusPill status={item.status} />
    </button>
  );
}

/* ── MediaDetectedScreen (unchanged) ── */

export function MediaDetectedScreen({
  volume,
  inspecting,
  onBack,
  onStart,
}: {
  volume: DetectedVolume;
  inspecting: boolean;
  onBack: () => void;
  onStart: (selectedPrefixes: string[]) => void;
}) {
  const sessions = volume.sessions || [];
  const multiple = sessions.length > 1;
  const [selected, setSelected] = useState<string[]>([]);

  useEffect(() => {
    if (sessions.length <= 1) {
      setSelected(sessions.map((s) => s.id));
    } else {
      setSelected([]);
    }
  }, [volume.mount_path, sessions.length]);

  const selectedCount = useMemo(
    () => sessions.filter((s) => selected.includes(s.id)).reduce((n, s) => n + s.file_count, 0),
    [sessions, selected],
  );

  function toggle(id: string) {
    setSelected((cur) => (cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id]));
  }

  return (
    <div className="mx-auto max-w-3xl p-8">
      <GhostButton onClick={onBack}>Home</GhostButton>
      <p className="mt-8 text-[11px] font-semibold uppercase tracking-[0.22em] text-gold">New media detected</p>
      <h1 className="mt-2 text-3xl font-semibold">{volume.media_name || volume.name}</h1>
      <p className="mt-2 text-muted">
        {bytes(volume.capacity_bytes)} · {bytes(volume.used_bytes)} used
      </p>
      <div className="mt-8 rounded-xl border border-line bg-panel p-5">
        <p className="text-sm text-muted">Potential recordings found</p>
        <p className="mt-2 text-2xl font-semibold">
          {volume.media_file_count} files across {Math.max(sessions.length, 1)} folder
          {sessions.length === 1 ? "" : "s"}
        </p>
        {inspecting ? <p className="mt-3 text-sm text-muted">Scanning folders…</p> : null}
      </div>

      {multiple ? (
        <div className="mt-6 rounded-lg border border-warn/40 bg-warn/10 p-4 text-sm">
          <p className="font-semibold text-warn">This drive looks like it has more than one show.</p>
          <p className="mt-2 text-muted">
            Select only the folders for this ingest. Leave the other show on the SSD and run a second ingest when this one is done.
          </p>
        </div>
      ) : null}

      {sessions.length > 0 ? (
        <section className="mt-6">
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">Folders on this drive</h2>
            {multiple ? (
              <div className="flex gap-2">
                <GhostButton onClick={() => setSelected(sessions.map((s) => s.id))}>Select all</GhostButton>
                <GhostButton onClick={() => setSelected([])}>Clear</GhostButton>
              </div>
            ) : null}
          </div>
          <div className="grid gap-2">
            {sessions.map((session) => (
              <SessionRow
                key={session.id || "root"}
                session={session}
                checked={selected.includes(session.id)}
                onToggle={() => toggle(session.id)}
              />
            ))}
          </div>
        </section>
      ) : null}

      <p className="mt-6 text-sm text-muted">
        {selected.length === 0
          ? "Select at least one folder to continue."
          : `${selectedCount} files selected for this show.`}
      </p>
      <div className="mt-4">
        <PrimaryButton disabled={selected.length === 0 || inspecting} onClick={() => onStart(selected)}>
          Start ingest
        </PrimaryButton>
      </div>
    </div>
  );
}

function SessionRow({
  session,
  checked,
  onToggle,
}: {
  session: DriveSession;
  checked: boolean;
  onToggle: () => void;
}) {
  return (
    <label
      className={`flex cursor-pointer items-start gap-3 rounded-xl border p-4 ${checked ? "border-gold/60 bg-panel" : "border-line bg-panel"}`}
    >
      <input type="checkbox" className="mt-1" checked={checked} onChange={onToggle} />
      <div className="min-w-0 flex-1">
        <div className="flex items-start justify-between gap-3">
          <p className="font-medium">{session.label}</p>
          {session.already_ingested ? <StatusPill status="Already ingested" /> : null}
        </div>
        <p className="mt-1 text-sm text-muted">
          {session.file_count} files · {bytes(session.bytes)}
          {session.previous_show_name ? ` · previously ${session.previous_show_name}` : ""}
        </p>
        {session.sample_names.length > 0 ? (
          <p className="mt-1 truncate text-xs text-muted">{session.sample_names.join(" · ")}</p>
        ) : null}
      </div>
    </label>
  );
}
