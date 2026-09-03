import { useEffect, useMemo, useState } from "react";
import { bytes } from "../lib/format";
import type { DetectedVolume, DriveSession, HomeState, IngestListItem } from "../lib/api";
import { api } from "../lib/api";
import { Card, EmptyState, GhostButton, PrimaryButton, SectionHeader, StatusPill } from "../components/ui";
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

  const engineOk = !!home.media_engine?.healthy || home.ffmpeg_ok;
  const engineLabel = home.media_engine?.healthy
    ? home.media_engine.videotoolbox_ok ? "Hardware" : "Software"
    : home.ffmpeg_ok ? "Degraded" : "Missing";

  return (
    <div className="mx-auto flex max-w-4xl flex-col gap-5 px-6 py-8">
      {/* Header */}
      <header className="flex items-center justify-between">
        <div>
          <p className="text-[10px] font-bold uppercase tracking-[0.25em] text-gold/80">LEMG Records</p>
          <h1 className="mt-1 text-2xl font-semibold tracking-tight">
            {hasActive ? "Working" : waiting.length > 0 ? "Media detected" : "Ready"}
          </h1>
        </div>
        <div className="flex gap-1.5">
          <GhostButton size="sm" onClick={onCommandCenter}>Command Center</GhostButton>
          <GhostButton size="sm" onClick={onSettings}>Settings</GhostButton>
        </div>
      </header>

      {/* Status strip */}
      <div className="flex items-center gap-4 rounded-lg border border-line bg-panel px-4 py-2">
        <StatusDot ok={engineOk} label={`Engine ${engineLabel}`} />
        <div className="h-3 w-px bg-line" />
        <StatusDot ok={home.dropbox_connected} label={home.dropbox_connected ? "Dropbox" : "Dropbox off"} />
        <div className="h-3 w-px bg-line" />
        <StatusDot
          ok={home.nas_available}
          label={!home.nas_configured ? "NAS not set" : home.nas_available ? "NAS online" : "NAS offline"}
        />
      </div>

      <UpdateBanner />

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
            <span className="text-bad">{home.problems.length} problem{home.problems.length === 1 ? "" : "s"}</span>
          </SectionHeader>
          <Card className="divide-y divide-bad/10 border-bad/30 bg-bad/5">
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
                className="group flex items-center justify-between rounded-xl border border-line bg-panel px-4 py-3.5 text-left transition-colors hover:border-gold/40 hover:bg-panel-2"
              >
                <div className="min-w-0">
                  <p className="font-medium group-hover:text-gold">{v.media_name || v.name}</p>
                  <p className="mt-0.5 text-xs text-muted">
                    {bytes(v.capacity_bytes)} · {v.protocol || "USB"}
                    {v.media_file_count ? ` · ${v.media_file_count} files` : ""}
                  </p>
                </div>
                <StatusPill status="Detected" />
              </button>
            ))}
          </div>
        </section>
      ) : !hasActive ? (
        <EmptyState>Connect a USB or Thunderbolt SSD to get started.</EmptyState>
      ) : null}

      {/* Active */}
      {hasActive ? (
        <section>
          <SectionHeader>Active</SectionHeader>
          <Card className="divide-y divide-line">
            {home.active_ingests.map((i) => (
              <IngestRow key={i.id} item={i} onOpen={onOpenIngest} />
            ))}
          </Card>
        </section>
      ) : null}

      {/* Shows */}
      {(home.shows || []).length > 0 ? (
        <section>
          <SectionHeader>Shows</SectionHeader>
          <Card className="divide-y divide-line">
            {(home.shows || []).map((s) => (
              <button
                key={s.id}
                onClick={() => onOpenShow(s.id)}
                className="flex w-full items-center justify-between px-4 py-3 text-left transition-colors hover:bg-panel-2"
              >
                <div className="min-w-0">
                  <p className="font-medium">{s.name}</p>
                  <p className="text-xs text-muted">
                    {s.start_date}
                    {s.end_date !== s.start_date ? ` → ${s.end_date}` : ""}
                    {" · "}{s.received}/{s.expected} received
                    {s.missing > 0 ? ` · ${s.missing} missing` : ""}
                  </p>
                </div>
                <StatusPill status={s.missing > 0 ? "Missing" : "Healthy"} />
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
                onClick={async () => { await api.clearRecents(); onClearRecents?.(); }}
                className="text-[11px] text-muted/60 transition-colors hover:text-text"
              >
                Clear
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
        </section>
      ) : null}
    </div>
  );
}

/* ── Helpers ── */

function StatusDot({ ok, label }: { ok: boolean; label: string }) {
  return (
    <div className="flex items-center gap-1.5 text-xs">
      <span className={`inline-block h-1.5 w-1.5 rounded-full ${ok ? "bg-ok shadow-[0_0_4px] shadow-ok/40" : "bg-warn shadow-[0_0_4px] shadow-warn/40"}`} />
      <span className="text-muted">{label}</span>
    </div>
  );
}

function IngestRow({ item, onOpen }: { item: IngestListItem; onOpen: (id: number) => void }) {
  return (
    <button
      onClick={() => onOpen(item.id)}
      className="flex w-full items-center justify-between px-4 py-3 text-left transition-colors hover:bg-panel-2"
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

/* ── MediaDetectedScreen ── */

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
    <div className="mx-auto max-w-3xl px-6 py-8">
      <GhostButton size="sm" onClick={onBack}>← Home</GhostButton>

      <div className="mt-8">
        <p className="text-[10px] font-bold uppercase tracking-[0.25em] text-gold/80">New media detected</p>
        <h1 className="mt-2 text-2xl font-semibold">{volume.media_name || volume.name}</h1>
        <p className="mt-1 text-sm text-muted">{bytes(volume.capacity_bytes)} · {bytes(volume.used_bytes)} used</p>
      </div>

      <Card className="mt-6 p-5">
        <p className="text-sm text-muted">Potential recordings</p>
        <p className="mt-1 text-2xl font-semibold">
          {volume.media_file_count} <span className="text-lg font-normal text-muted">files across {Math.max(sessions.length, 1)} folder{sessions.length === 1 ? "" : "s"}</span>
        </p>
        {inspecting ? <p className="mt-2 text-sm text-gold/70">Scanning…</p> : null}
      </Card>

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
    </div>
  );
}

function SessionRow({ session, checked, onToggle }: { session: DriveSession; checked: boolean; onToggle: () => void }) {
  return (
    <label
      className={`flex cursor-pointer items-start gap-3 rounded-xl border p-4 transition-colors ${
        checked ? "border-gold/40 bg-panel-2" : "border-line bg-panel hover:border-line hover:bg-panel-2"
      }`}
    >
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
        {session.sample_names.length > 0 ? (
          <p className="mt-0.5 truncate text-[11px] text-muted/50">{session.sample_names.join(" · ")}</p>
        ) : null}
      </div>
    </label>
  );
}
