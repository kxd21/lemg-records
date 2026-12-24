import { useEffect, useMemo, useState } from "react";
import { bytes, recordingDateTime } from "../lib/format";
import type { DetectedVolume, DriveSession, HomeState, IngestListItem, PreviewFrame } from "../lib/api";
import { api } from "../lib/api";
import { Card, EmptyState, GhostButton, PrimaryButton, SectionHeader, StatusPill } from "../components/ui";
import { UpdateBanner } from "../components/UpdateBanner";
import { MediaPreviewDialog } from "../components/MediaPreviewDialog";

export function HomeScreen({
  home,
  onSelectVolume,
  onOpenIngest,
  onOpenShow,
  onSettings,
  onCommandCenter,
  onLeave,
  onClearRecents,
  error,
}: {
  home: HomeState;
  onSelectVolume: (v: DetectedVolume) => void;
  onOpenIngest: (id: number) => void;
  onOpenShow: (id: number) => void;
  onSettings: () => void;
  onCommandCenter: () => void;
  onLeave: () => void;
  onClearRecents?: () => void | Promise<unknown>;
  error?: string | null;
}) {
  const [clearingRecents, setClearingRecents] = useState(false);
  const [clearMessage, setClearMessage] = useState<string | null>(null);
  const waiting = home.volumes.filter((v) => !v.is_network);
  const hasProblems = home.problems.length > 0;
  const hasActive = home.active_ingests.length > 0;
  const hasShowsAndRecents = home.shows.length > 0 && home.recent_ingests.length > 0;

  const engineOk = !!home.media_engine?.healthy || home.ffmpeg_ok;
  const engineLabel = home.media_engine?.healthy
    ? home.media_engine.videotoolbox_ok ? "Hardware" : "Software"
    : home.ffmpeg_ok ? "Degraded" : "Missing";

  return (
    <div className="mx-auto flex max-w-5xl flex-col gap-8 px-8 py-10">
      {/* Header */}
      <header className="flex items-start justify-between gap-6 border-b border-white/[0.06] pb-7">
        <div className="flex items-start gap-3.5">
          <div className="mt-0.5 flex h-10 w-10 items-center justify-center rounded-xl bg-gold text-sm font-extrabold text-ink shadow-[0_8px_24px_rgba(230,170,53,0.16)]">
            LR
          </div>
          <div>
            <p className="text-xs font-medium text-muted">LEMG Records</p>
            <h1 className="mt-0.5 text-[28px] font-semibold leading-tight tracking-[-0.035em]">
              {hasActive ? "Ingests in progress" : waiting.length > 0 ? "Media is ready" : "Ready for media"}
            </h1>
            <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
              <StatusDot ok={engineOk} label={`Engine ${engineLabel.toLowerCase()}`} />
              <StatusDot ok={home.dropbox_connected} label={home.dropbox_connected ? "Dropbox connected" : "Dropbox off"} />
              <StatusDot
                ok={home.nas_available}
                label={!home.nas_configured ? "NAS not set" : home.nas_available ? "NAS online" : "NAS offline"}
              />
            </div>
          </div>
        </div>
        <nav className="flex shrink-0 gap-2" aria-label="App navigation">
          <GhostButton size="sm" onClick={onLeave}>← Drop a show</GhostButton>
          <GhostButton size="sm" onClick={onCommandCenter}>Operations</GhostButton>
          <GhostButton size="sm" onClick={onSettings}>Settings</GhostButton>
        </nav>
      </header>

      <UpdateBanner compact />

      {error ? (
        <div className="rounded-lg border border-bad/30 bg-bad/5 px-4 py-3 text-sm text-bad" role="alert">
          {error}
        </div>
      ) : null}

      {/* Engine error */}
      {!engineOk ? (
        <div className="rounded-lg border border-bad/30 bg-bad/5 px-4 py-3 text-sm">
          <p className="font-medium text-bad">Media engine unavailable</p>
          <p className="mt-0.5 text-xs text-bad/70">{home.media_engine?.message || home.ffmpeg_error}</p>
        </div>
      ) : null}

      {/* Problems */}
      {hasProblems ? (
        <section>
          <SectionHeader>
            <span className="text-bad">Needs attention · {home.problems.length}</span>
          </SectionHeader>
          <Card className="divide-y divide-bad/10 border-bad/20 bg-bad/[0.035]">
            {home.problems.map((i) => (
              <IngestRow key={i.id} item={i} onOpen={onOpenIngest} />
            ))}
          </Card>
        </section>
      ) : null}

      {/* Detected volumes */}
      {waiting.length > 0 ? (
        <section>
          <SectionHeader>New media</SectionHeader>
          <div className="grid gap-2">
            {waiting.map((v) => (
              <button
                key={v.mount_path}
                onClick={() => onSelectVolume(v)}
                className="group flex items-center gap-4 rounded-2xl border border-gold/20 bg-gradient-to-br from-gold/[0.09] to-panel p-5 text-left shadow-[0_18px_60px_rgba(0,0,0,0.18)] hover:border-gold/40"
              >
                <span className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-gold/10 text-gold ring-1 ring-inset ring-gold/15">
                  <DriveIcon />
                </span>
                <div className="min-w-0 flex-1">
                  <p className="font-semibold tracking-tight group-hover:text-gold">{v.media_name || v.name}</p>
                  <p className="mt-1 text-xs text-muted">
                    {bytes(v.capacity_bytes)} · {v.protocol || "USB"}
                    {v.media_file_count ? ` · ${v.media_file_count} files` : ""}
                  </p>
                </div>
                <span className="shrink-0 text-sm font-medium text-gold">Review media →</span>
              </button>
            ))}
          </div>
        </section>
      ) : !hasActive ? (
        <EmptyState>
          <p className="font-medium text-text/80">No media connected</p>
          <p className="mt-1 text-xs">Connect a USB or Thunderbolt SSD to begin an ingest.</p>
        </EmptyState>
      ) : null}

      {/* Active */}
      {hasActive ? (
        <section>
          <SectionHeader>In progress</SectionHeader>
          <Card className="divide-y divide-line">
            {home.active_ingests.map((i) => (
              <IngestRow key={i.id} item={i} onOpen={onOpenIngest} />
            ))}
          </Card>
        </section>
      ) : null}

      {(home.shows.length > 0 || home.recent_ingests.length > 0) ? (
        <div className={`grid items-start gap-8 ${hasShowsAndRecents ? "lg:grid-cols-2" : ""}`}>
          {/* Shows */}
          {home.shows.length > 0 ? (
            <section>
              <SectionHeader>Shows</SectionHeader>
              <Card className="divide-y divide-line">
                {home.shows.map((s) => (
                  <button
                    key={s.id}
                    onClick={() => onOpenShow(s.id)}
                    className="flex w-full items-center justify-between gap-3 px-4 py-3.5 text-left hover:bg-panel-2"
                  >
                    <div className="min-w-0">
                      <p className="truncate font-medium">{s.name}</p>
                      <p className="mt-0.5 truncate text-xs text-muted">
                        {s.start_date}
                        {s.end_date !== s.start_date ? ` → ${s.end_date}` : ""}
                        {" · "}{s.received}/{s.expected} received
                      </p>
                    </div>
                    <StatusPill status={s.missing > 0 ? `${s.missing} missing` : "Healthy"} />
                  </button>
                ))}
              </Card>
            </section>
          ) : null}

          {/* Recent */}
          {home.recent_ingests.length > 0 ? (
            <section>
              <SectionHeader
                action={
                  <button
                    type="button"
                    disabled={clearingRecents}
                    onClick={async (e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      const count = home.recent_ingests.length;
                      const confirmed = window.confirm(
                        `Clear ${count} completed ingest${count === 1 ? "" : "s"} from Recent? Records and delivered media files will remain untouched.`,
                      );
                      if (!confirmed) return;
                      setClearingRecents(true);
                      setClearMessage(null);
                      try {
                        await api.clearRecents();
                        await onClearRecents?.();
                        setClearMessage("Completed items cleared from Recent.");
                      } catch (err) {
                        setClearMessage(`Could not clear completed history: ${String(err)}`);
                      } finally {
                        setClearingRecents(false);
                      }
                    }}
                    className="rounded-lg px-2 py-1 text-[11px] text-muted hover:bg-white/5 hover:text-text disabled:opacity-40"
                  >
                    {clearingRecents ? "Clearing…" : "Clear"}
                  </button>
                }
              >
                Recent
              </SectionHeader>
              <Card className="divide-y divide-line">
                {home.recent_ingests.map((i) => (
                  <IngestRow key={i.id} item={i} onOpen={onOpenIngest} />
                ))}
              </Card>
              {clearMessage ? (
                <p className={`mt-2 text-xs ${clearMessage.startsWith("Could not") ? "text-bad" : "text-muted"}`} role="status">
                  {clearMessage}
                </p>
              ) : null}
            </section>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/* ── Helpers ── */

function DriveIcon() {
  return (
    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="3.5" y="5" width="17" height="14" rx="3" stroke="currentColor" strokeWidth="1.6" />
      <path d="M7 14.5h10" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
      <circle cx="8" cy="10" r="1" fill="currentColor" />
      <circle cx="12" cy="10" r="1" fill="currentColor" opacity=".55" />
    </svg>
  );
}

function StatusDot({ ok, label }: { ok: boolean; label: string }) {
  return (
    <div className="flex items-center gap-1.5 text-xs">
      <span aria-hidden="true" className={`inline-block h-1.5 w-1.5 rounded-full ${ok ? "bg-ok" : "bg-warn"}`} />
      <span className="text-muted">{label}</span>
    </div>
  );
}

function IngestRow({ item, onOpen }: { item: IngestListItem; onOpen: (id: number) => void }) {
  return (
    <button
      onClick={() => onOpen(item.id)}
      className="flex w-full items-center justify-between gap-3 px-4 py-3.5 text-left hover:bg-panel-2"
    >
      <div className="min-w-0">
        <p className="truncate font-medium">{item.show_name || "Untitled show"}</p>
        <p className="mt-0.5 truncate text-xs text-muted">
          {item.show_date} · {item.delivered_count}/{item.recording_count} delivered
        </p>
      </div>
      <StatusPill status={item.status} />
    </button>
  );
}

/* ── MediaDetectedScreen ── */

export function MediaDetectedScreen({
  volume,
  inspecting,
  error,
  onBack,
  onStart,
}: {
  volume: DetectedVolume;
  inspecting: boolean;
  error?: string | null;
  onBack: () => void;
  onStart: (selectedPrefixes: string[]) => void;
}) {
  const sessions = volume.sessions || [];
  const multiple = sessions.length > 1;
  const [selected, setSelected] = useState<string[]>([]);
  const [previewingPath, setPreviewingPath] = useState<string | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [preview, setPreview] = useState<{ title: string; frames: PreviewFrame[] } | null>(null);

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

  async function previewFile(path: string) {
    setPreviewingPath(path);
    setPreviewError(null);
    try {
      const frames = await api.previewVolumeFile(volume.mount_path, path);
      if (frames.length === 0) {
        setPreviewError("No preview frames could be created for this file.");
      } else {
        setPreview({ title: fileName(path), frames });
      }
    } catch (err) {
      setPreviewError(`Could not preview this file: ${String(err).replace(/^Error:\s*/, "")}`);
    } finally {
      setPreviewingPath(null);
    }
  }

  return (
    <div className="mx-auto max-w-3xl px-8 py-10">
      <GhostButton size="sm" onClick={onBack}>← Home</GhostButton>

      <div className="mt-8">
        <p className="text-xs font-medium text-muted">New media detected</p>
        <h1 className="mt-1 text-[28px] font-semibold tracking-[-0.035em]">{volume.media_name || volume.name}</h1>
        <p className="mt-1 text-sm text-muted">{bytes(volume.capacity_bytes)} · {bytes(volume.used_bytes)} used</p>
      </div>

      <Card className="mt-6 p-5">
        <p className="text-sm text-muted">Potential recordings</p>
        <p className="mt-1 text-2xl font-semibold">
          {volume.media_file_count} <span className="text-lg font-normal text-muted">files across {Math.max(sessions.length, 1)} folder{sessions.length === 1 ? "" : "s"}</span>
        </p>
        {inspecting ? <p className="mt-2 text-sm text-gold/70">Scanning…</p> : null}
      </Card>

      {error ? (
        <div className="mt-4 rounded-lg border border-bad/30 bg-bad/5 px-4 py-3 text-sm text-bad" role="alert">
          {error}
        </div>
      ) : null}

      {multiple ? (
        <div className="mt-5 rounded-lg border border-warn/30 bg-warn/5 px-4 py-3 text-sm">
          <p className="font-medium text-warn">Multiple shows detected</p>
          <p className="mt-0.5 text-xs text-muted">Select only the folders for this ingest.</p>
        </div>
      ) : null}

      {sessions.length > 0 ? (
        <section className="mt-6">
          <SectionHeader
            action={multiple ? (
              <div className="flex gap-1.5">
                <GhostButton size="sm" onClick={() => setSelected(sessions.map((s) => s.id))}>All</GhostButton>
                <GhostButton size="sm" onClick={() => setSelected([])}>None</GhostButton>
              </div>
            ) : undefined}
          >
            Folders
          </SectionHeader>
          <div className="grid gap-2">
            {sessions.map((session) => (
              <SessionRow
                key={session.id || "root"}
                session={session}
                checked={selected.includes(session.id)}
                onToggle={() => toggle(session.id)}
                onPreview={previewFile}
                previewingPath={previewingPath}
              />
            ))}
          </div>
        </section>
      ) : null}

      <div className="mt-6 flex items-center justify-between">
        <p className="text-sm text-muted">
          {selected.length === 0 ? "Select folders to continue." : `${selectedCount} files selected`}
        </p>
        <PrimaryButton disabled={selected.length === 0 || inspecting} onClick={() => onStart(selected)}>
          Start ingest
        </PrimaryButton>
      </div>
      {previewError ? <p className="mt-3 text-sm text-bad" role="alert">{previewError}</p> : null}
      {preview ? (
        <MediaPreviewDialog title={preview.title} frames={preview.frames} onClose={() => setPreview(null)} />
      ) : null}
    </div>
  );
}

function SessionRow({
  session,
  checked,
  onToggle,
  onPreview,
  previewingPath,
}: {
  session: DriveSession;
  checked: boolean;
  onToggle: () => void;
  onPreview: (path: string) => void;
  previewingPath: string | null;
}) {
  const paths = session.sample_paths || [];
  return (
    <div
      className={`rounded-xl border p-4 transition-colors ${
        checked ? "border-gold/40 bg-panel-2" : "border-line bg-panel hover:border-line hover:bg-panel-2"
      }`}
    >
      <label className="flex cursor-pointer items-start gap-3">
        <input type="checkbox" className="mt-0.5 accent-gold" checked={checked} onChange={onToggle} />
        <div className="min-w-0 flex-1">
          <div className="flex items-start justify-between gap-3">
            <p className="font-medium">{session.label}</p>
            {session.already_ingested ? <StatusPill status="Already ingested" /> : null}
          </div>
          <p className="mt-0.5 text-xs text-muted">
            {session.file_count} files · {bytes(session.bytes)}
            {session.previous_show_name ? ` · prev: ${session.previous_show_name}` : ""}
          </p>
          {session.first_media_at ? (
            <p className="mt-1 text-[11px] text-muted/60">First file: {recordingDateTime(session.first_media_at)}</p>
          ) : null}
        </div>
      </label>
      {paths.length > 0 ? (
        <details className="ml-6 mt-3 border-t border-line pt-3">
          <summary className="w-fit cursor-pointer text-xs font-medium text-gold/80">
            View files and previews
          </summary>
          <div className="mt-2 grid gap-1.5">
            {paths.map((path) => (
              <div key={path} className="flex items-center justify-between gap-3 rounded-lg bg-black/10 px-3 py-2">
                <span className="min-w-0 truncate font-mono text-[11px] text-muted" title={path}>
                  {pathWithinSession(path, session.id)}
                </span>
                <GhostButton size="sm" disabled={previewingPath != null} onClick={() => onPreview(path)}>
                  {previewingPath === path ? "Loading…" : "Preview"}
                </GhostButton>
              </div>
            ))}
          </div>
          {session.file_count > paths.length ? (
            <p className="mt-2 text-[11px] text-muted/50">Showing {paths.length} of {session.file_count} files</p>
          ) : null}
        </details>
      ) : null}
    </div>
  );
}

function pathWithinSession(path: string, sessionId: string): string {
  const prefix = sessionId ? `${sessionId}/` : "";
  return prefix && path.startsWith(prefix) ? path.slice(prefix.length) : path;
}

function fileName(path: string): string {
  return path.split(/[/\\]/).pop() || path;
}
