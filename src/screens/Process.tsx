import { duration, eta, pct } from "../lib/format";
import { groupRecordings } from "../lib/groupRecordings";
import type { IngestDetail, RecordingDetail } from "../lib/api";
import { CheckRow, GhostButton, PrimaryButton, ProgressBar, StatusPill } from "../components/ui";

export function ProcessScreen({
  detail,
  onPause,
  onResume,
  onRetry,
  onCancel,
  onHome,
}: {
  detail: IngestDetail;
  onPause: () => void;
  onResume: () => void;
  onRetry: (taskId: number) => void;
  onCancel: (recordingId: number) => void;
  onHome: () => void;
}) {
  const delivering = detail.recordings.every(
    (r) => r.verify.status === "Delivered" || r.verify.status === "Failed",
  );
  const n = detail.recordings.length || 1;
  const transcoded = detail.recordings.filter((r) => r.transcode.status === "Delivered").length;
  const verified = detail.recordings.filter((r) => r.verify.status === "Delivered").length;
  const nasDone = detail.recordings.filter((r) => r.nas.status === "Delivered").length;
  const dropboxDone = detail.recordings.filter((r) => r.dropbox.status === "Delivered").length;
  let active: (typeof detail.recordings)[number]["transcode"] | null = null;
  for (const r of detail.recordings) {
    if (r.transcode.status === "Transcoding") active = r.transcode;
    else if (r.nas.status === "Copying to NAS") active = r.nas;
    else if (r.dropbox.status === "Uploading") active = r.dropbox;
    else if (r.verify.status === "Verifying") active = r.verify;
    if (active) break;
  }
  const overallPct =
    active != null
      ? (transcoded * 100 + active.percent) / n
      : (transcoded / n) * 100;
  const groups = groupRecordings(detail.recordings);
  const waitingOther =
    detail.ingest.status === "Queued" &&
    detail.recordings.every((r) => r.transcode.status === "Queued");
  const stagingPath = detail.staging_path;
  return (
    <div className="mx-auto max-w-5xl p-8">
      <div className="flex items-start justify-between">
        <div>
          <p className="text-[11px] font-semibold uppercase tracking-[0.22em] text-gold">
            {delivering ? "Deliver" : "Process"}
          </p>
          <h1 className="mt-2 text-3xl font-semibold">{detail.show?.name}</h1>
          <p className="mt-1 text-sm text-muted">
            {detail.ingest.status} · {groups.length} session{groups.length === 1 ? "" : "s"}
          </p>
          {waitingOther ? (
            <p className="mt-2 text-sm text-warn">
              Queued — the compressor will pick this show next (newest jobs first). If another show is mid-file, this starts when that file finishes.
            </p>
          ) : null}
        </div>
        <div className="flex gap-2">
          <GhostButton onClick={onHome}>Home</GhostButton>
          {detail.paused ? (
            <PrimaryButton onClick={onResume}>Resume</PrimaryButton>
          ) : (
            <GhostButton onClick={onPause}>Pause</GhostButton>
          )}
        </div>
      </div>

      <div className="mt-6 rounded-xl border border-line bg-panel p-4">
        <div className="flex items-center justify-between gap-3 text-sm">
          <span className="font-medium">
            {active
              ? `${active.stage}: ${pct(active.percent)}`
              : `${transcoded}/${detail.recordings.length} compressed`}
          </span>
          <span className="text-muted">
            Verify {verified}/{detail.recordings.length} · NAS {nasDone}/{detail.recordings.length} · Dropbox{" "}
            {dropboxDone}/{detail.recordings.length}
          </span>
        </div>
        <div className="mt-3">
          <ProgressBar value={overallPct} />
        </div>
        {active?.eta_seconds != null ? (
          <p className="mt-2 text-xs text-muted">ETA {eta(active.eta_seconds)}</p>
        ) : null}
      </div>

      <div className="mt-8 grid gap-8">
        {groups.map((group) => (
          <section key={group.key}>
            <div className="mb-3 border-b border-line pb-2">
              <p className="text-[11px] font-semibold uppercase tracking-[0.16em] text-gold">{group.dayLabel}</p>
              <h2 className="mt-1 text-lg font-semibold">{group.sessionTitle}</h2>
              <p className="text-sm text-muted">
                {group.roomName} · {group.recordings.length} file{group.recordings.length === 1 ? "" : "s"}
              </p>
            </div>
            <div className="grid gap-4">
              {group.recordings.map((r) => (
                <JobCard key={r.id} rec={r} stagingPath={stagingPath} onRetry={onRetry} onCancel={onCancel} />
              ))}
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}

function JobCard({
  rec,
  stagingPath,
  onRetry,
  onCancel,
}: {
  rec: RecordingDetail;
  stagingPath?: string | null;
  onRetry: (taskId: number) => void;
  onCancel: (recordingId: number) => void;
}) {
  const active =
    rec.transcode.status === "Transcoding"
      ? rec.transcode
      : rec.nas.status === "Copying to NAS"
        ? rec.nas
        : rec.dropbox.status === "Uploading"
          ? rec.dropbox
          : rec.verify.status === "Verifying"
            ? rec.verify
            : null;
  return (
    <article className="rounded-xl border border-line bg-panel p-4">
      <div className="flex items-start justify-between gap-4">
        <div>
          <div className="flex items-center gap-2">
            <p className="font-semibold">{rec.classification || rec.original_filename}</p>
            <StatusPill status={rec.overall_status} />
          </div>
          <p className="mt-1 text-xs text-muted">
            {rec.output_filename || rec.original_filename} · {duration(rec.duration_ms)}
          </p>
        </div>
        <div className="flex gap-2">
          {rec.transcode.status === "Transcoding" ? (
            <GhostButton onClick={() => onCancel(rec.id)}>Cancel</GhostButton>
          ) : null}
          {[rec.transcode, rec.verify, rec.nas, rec.dropbox]
            .filter((t) => t.status === "Failed" && t.id)
            .map((t) => (
              <GhostButton key={t.stage} onClick={() => onRetry(t.id!)}>
                Retry {t.stage}
              </GhostButton>
            ))}
        </div>
      </div>
      {active ? (
        <div className="mt-3">
          <ProgressBar value={active.percent} />
          <p className="mt-1 text-xs text-muted">
            {pct(active.percent)}
            {active.eta_seconds != null ? ` · ETA ${eta(active.eta_seconds)}` : ""}
            {active.error ? ` · ${active.error}` : ""}
          </p>
        </div>
      ) : null}
      <div className="mt-4 grid gap-1">
        <CheckRow label="Transcode" status={rec.transcode.status} extra={rec.transcode.error || undefined} />
        <CheckRow label="Verify" status={rec.verify.status} extra={rec.verify.error || undefined} />
        <CheckRow
          label="NAS"
          status={rec.nas.status}
          extra={rec.nas.status === "Copying to NAS" ? pct(rec.nas.percent) : rec.nas.error || undefined}
        />
        <CheckRow
          label="Dropbox"
          status={rec.dropbox.status}
          extra={rec.dropbox.status === "Uploading" ? pct(rec.dropbox.percent) : rec.dropbox.error || undefined}
        />
      </div>
      <div className="mt-3 space-y-1 text-[11px] text-muted">
        <div className="break-all">Source: {rec.original_path}</div>
        {stagingPath && rec.output_filename ? (
          <div className="break-all">
            Staging: {stagingPath}/{rec.output_filename}
          </div>
        ) : null}
        {rec.nas.remote_path ? <div className="break-all">NAS: {rec.nas.remote_path}</div> : null}
        {rec.dropbox.remote_path ? (
          <div className="break-all">Dropbox: {rec.dropbox.remote_path}</div>
        ) : null}
      </div>
    </article>
  );
}

export function CompleteScreen({ detail, onHome }: { detail: IngestDetail; onHome: () => void }) {
  const n = detail.recordings.length;
  const transcoded = detail.recordings.filter((r) => r.transcode.status === "Delivered").length;
  const verified = detail.recordings.filter((r) => r.verify.status === "Delivered").length;
  const nas = detail.recordings.filter((r) => r.nas.status === "Delivered").length;
  const dropbox = detail.recordings.filter((r) => r.dropbox.status === "Delivered").length;
  const delivered = detail.recordings.filter(
    (r) => r.nas.status === "Delivered" && r.dropbox.status === "Delivered",
  ).length;
  const hasWork = n > 0;
  const nasComplete = hasWork && nas === n;
  const dropboxComplete = hasWork && dropbox === n;
  const backupVerified = nasComplete && dropboxComplete;
  const trulyComplete = hasWork && transcoded === n && verified === n && backupVerified;
  return (
    <div className="mx-auto max-w-2xl p-8">
      <p className="text-[11px] font-semibold uppercase tracking-[0.22em] text-gold">
        {trulyComplete ? "Complete" : "Not finished"}
      </p>
      <h1 className="mt-2 text-3xl font-semibold">{detail.show?.name}</h1>
      {!trulyComplete ? (
        <p className="mt-2 text-sm text-warn">
          Nothing has been compressed or delivered yet. Go Home, open this ingest, and confirm review to start
          processing.
        </p>
      ) : null}
      <ul className="mt-8 space-y-3 text-lg">
        <li className={transcoded === n && hasWork ? "text-ok" : "text-warn"}>
          {transcoded === n && hasWork ? "✓" : "·"} {transcoded}/{n} files transcoded
        </li>
        <li className={verified === n && hasWork ? "text-ok" : "text-warn"}>
          {verified === n && hasWork ? "✓" : "·"} {verified}/{n} files verified
        </li>
        <li className={nasComplete ? "text-ok" : "text-warn"}>
          {nasComplete ? "✓" : "·"} NAS {nasComplete ? "complete" : `${nas}/${n}`}
        </li>
        <li className={dropboxComplete ? "text-ok" : "text-warn"}>
          {dropboxComplete ? "✓" : "·"} Dropbox {dropboxComplete ? "complete" : `${dropbox}/${n}`}
        </li>
      </ul>
      <div className="mt-8 space-y-3 rounded-xl border border-line bg-panel p-5 text-sm">
        <p className="text-muted">
          NAS and Dropbox are independent. NAS {nasComplete ? "✓ delivered" : "not finished"} · Dropbox{" "}
          {dropboxComplete ? "✓ delivered" : "not finished / retrying"}.
        </p>
        <p className={backupVerified ? "text-ok font-semibold" : "text-warn"}>
          {backupVerified
            ? "Backup verified. NAS and Dropbox both completed with checksums."
            : `Not backup verified. ${delivered}/${n} completely delivered to both destinations.`}
        </p>
        <p className="text-muted">The application will never say this SSD is safe to erase.</p>
      </div>
      <div className="mt-8">
        <PrimaryButton onClick={onHome}>Home</PrimaryButton>
      </div>
    </div>
  );
}
