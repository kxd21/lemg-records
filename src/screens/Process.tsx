import { duration, eta, pct } from "../lib/format";
import { groupRecordings } from "../lib/groupRecordings";
import type { IngestDetail, RecordingDetail, TaskView } from "../lib/api";
import { Card, CheckRow, GhostButton, PrimaryButton, ProgressBar, StatusPill } from "../components/ui";

export function ProcessScreen({
  detail,
  onPause,
  onResume,
  onRetry,
  onCancel,
  onHome,
  error,
}: {
  detail: IngestDetail;
  onPause: () => void;
  onResume: () => void;
  onRetry: (taskId: number) => void;
  onCancel: (recordingId: number) => void;
  onHome: () => void;
  error?: string | null;
}) {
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

  // There are four independently verified steps per recording. Averaging all
  // of them keeps the overall bar honest through verification and delivery,
  // instead of reporting 100% as soon as transcodes finish.
  const taskCount = detail.recordings.length * 4;
  const overallPct = taskCount > 0
    ? detail.recordings.reduce(
        (sum, r) => sum + [r.transcode, r.verify, r.nas, r.dropbox].reduce(
          (recordingSum, task) => recordingSum + taskPercent(task),
          0,
        ),
        0,
      ) / taskCount
    : 0;
  const delivering = detail.recordings.some(
    (r) => r.nas.status !== "Queued" || r.dropbox.status !== "Queued",
  );

  const groups = groupRecordings(detail.recordings);
  const waitingOther =
    detail.ingest.status === "Queued" &&
    detail.recordings.every((r) => r.transcode.status === "Queued");
  const stagingPath = detail.staging_path;

  return (
    <div className="mx-auto max-w-5xl px-8 py-10">
      <div className="flex items-start justify-between">
        <div>
          <p className="text-xs font-medium text-muted">
            {delivering ? "Deliver" : "Process"}
          </p>
          <h1 className="mt-1 text-[28px] font-semibold tracking-[-0.035em]">{detail.show?.name}</h1>
          <p className="mt-1 text-sm text-muted">
            {detail.ingest.status} · {groups.length} session{groups.length === 1 ? "" : "s"}
          </p>
          {waitingOther ? (
            <p className="mt-2 max-w-lg text-xs text-warn">
              Queued — will start when the current file finishes.
            </p>
          ) : null}
        </div>
        <div className="flex gap-1.5">
          <GhostButton size="sm" onClick={onHome}>← Home</GhostButton>
          {detail.paused ? (
            <PrimaryButton size="sm" onClick={onResume}>Resume</PrimaryButton>
          ) : (
            <GhostButton size="sm" onClick={onPause}>Pause</GhostButton>
          )}
        </div>
      </div>

      {/* Progress summary */}
      <Card className="mt-5 p-4">
        <div className="flex items-center justify-between gap-3 text-sm">
          <span className="font-medium">
            {active
              ? `${stageLabel(active.stage)}: ${pct(active.percent)} · ${pct(overallPct)} overall`
              : `${pct(overallPct)} overall`}
          </span>
          <div className="flex gap-3 text-xs text-muted">
            <span>Transcode {transcoded}/{n}</span>
            <span>Verify {verified}/{n}</span>
            <span>NAS {nasDone}/{n}</span>
            <span>Dropbox {dropboxDone}/{n}</span>
          </div>
        </div>
        <div className="mt-3">
          <ProgressBar value={overallPct} tone={overallPct >= 100 ? "ok" : "gold"} />
        </div>
        {active?.eta_seconds != null ? (
          <p className="mt-2 text-xs text-muted">ETA {eta(active.eta_seconds)}</p>
        ) : null}
      </Card>

      {error ? (
        <div className="mt-4 rounded-lg border border-bad/30 bg-bad/5 px-4 py-3 text-sm text-bad" role="alert">
          {error}
        </div>
      ) : null}

      {/* Recording groups */}
      <div className="mt-8 grid gap-8">
        {groups.map((group) => (
          <section key={group.key}>
            <div className="mb-3 border-b border-line pb-2">
              <p className="text-xs font-medium text-gold/80">{group.dayLabel}</p>
              <h2 className="mt-1 text-lg font-semibold">{group.sessionTitle}</h2>
              <p className="text-xs text-muted">
                {group.roomName} · {group.recordings.length} file{group.recordings.length === 1 ? "" : "s"}
              </p>
            </div>
            <div className="grid gap-3">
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

function taskPercent(task: TaskView): number {
  if (task.status === "Delivered") return 100;
  return Math.min(100, Math.max(0, task.percent || 0));
}

function stageLabel(stage: string): string {
  if (stage === "nas") return "NAS copy";
  if (stage === "dropbox") return "Dropbox upload";
  return stage.charAt(0).toUpperCase() + stage.slice(1);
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
    rec.transcode.status === "Transcoding" ? rec.transcode
    : rec.nas.status === "Copying to NAS" ? rec.nas
    : rec.dropbox.status === "Uploading" ? rec.dropbox
    : rec.verify.status === "Verifying" ? rec.verify
    : null;

  return (
    <Card className="p-4">
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <p className="font-semibold">{rec.classification || rec.original_filename}</p>
            <StatusPill status={rec.overall_status} />
          </div>
          <p className="mt-1 text-xs text-muted">
            {rec.output_filename || rec.original_filename} · {duration(rec.duration_ms)}
          </p>
        </div>
        <div className="flex shrink-0 gap-1.5">
          {rec.transcode.status === "Transcoding" ? (
            <GhostButton size="sm" onClick={() => onCancel(rec.id)}>Cancel</GhostButton>
          ) : null}
          {[rec.transcode, rec.verify, rec.nas, rec.dropbox]
            .filter((t) => t.status === "Failed" && t.id)
            .map((t) => (
              <GhostButton size="sm" key={t.stage} onClick={() => onRetry(t.id!)}>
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

      <div className="mt-3 grid gap-0.5">
        <CheckRow label="Transcode" status={rec.transcode.status} extra={rec.transcode.error || undefined} />
        <CheckRow label="Verify" status={rec.verify.status} extra={rec.verify.error || undefined} />
        <CheckRow label="NAS" status={rec.nas.status} extra={rec.nas.status === "Copying to NAS" ? pct(rec.nas.percent) : rec.nas.error || undefined} />
        <CheckRow label="Dropbox" status={rec.dropbox.status} extra={rec.dropbox.status === "Uploading" ? pct(rec.dropbox.percent) : rec.dropbox.error || undefined} />
      </div>

      {/* Data trace */}
      <div className="mt-3 space-y-0.5 rounded-lg bg-ink/50 px-3 py-2 text-[11px] text-muted/60">
        <div className="break-all"><span className="text-muted/40">src</span> {rec.original_path}</div>
        {stagingPath && rec.output_filename ? (
          <div className="break-all"><span className="text-muted/40">stg</span> {stagingPath}/{rec.output_filename}</div>
        ) : null}
        {rec.nas.remote_path ? <div className="break-all"><span className="text-muted/40">nas</span> {rec.nas.remote_path}</div> : null}
        {rec.dropbox.remote_path ? <div className="break-all"><span className="text-muted/40">dbx</span> {rec.dropbox.remote_path}</div> : null}
      </div>
    </Card>
  );
}

export function CompleteScreen({ detail, onHome }: { detail: IngestDetail; onHome: () => void }) {
  const n = detail.recordings.length;
  const transcoded = detail.recordings.filter((r) => r.transcode.status === "Delivered").length;
  const verified = detail.recordings.filter((r) => r.verify.status === "Delivered").length;
  const nas = detail.recordings.filter((r) => r.nas.status === "Delivered").length;
  const dropbox = detail.recordings.filter((r) => r.dropbox.status === "Delivered").length;
  const hasWork = n > 0;
  const nasComplete = hasWork && nas === n;
  const dropboxComplete = hasWork && dropbox === n;
  const backupVerified = nasComplete && dropboxComplete;
  const trulyComplete = hasWork && transcoded === n && verified === n && backupVerified;

  return (
    <div className="mx-auto max-w-2xl px-8 py-10">
      <p className="text-xs font-medium text-muted">
        {trulyComplete ? "Complete" : "Not finished"}
      </p>
      <h1 className="mt-1 text-[28px] font-semibold tracking-[-0.035em]">{detail.show?.name}</h1>
      {!trulyComplete ? (
        <p className="mt-2 text-sm text-warn">
          Not all steps are complete. Open this ingest to continue processing.
        </p>
      ) : null}

      <div className="mt-8 grid grid-cols-2 gap-3">
        <CompleteStat label="Transcoded" done={transcoded} total={n} />
        <CompleteStat label="Verified" done={verified} total={n} />
        <CompleteStat label="NAS" done={nas} total={n} />
        <CompleteStat label="Dropbox" done={dropbox} total={n} />
      </div>

      <Card className="mt-6 p-5 text-sm">
        <p className={backupVerified ? "font-medium text-ok" : "font-medium text-warn"}>
          {backupVerified
            ? "✓ Backup verified — NAS and Dropbox both completed with checksums."
            : `Not backup verified. ${nas + dropbox}/${n * 2} deliveries complete.`}
        </p>
        <p className="mt-2 text-xs text-muted">The application will never say this SSD is safe to erase.</p>
      </Card>

      <div className="mt-8">
        <PrimaryButton onClick={onHome}>Home</PrimaryButton>
      </div>
    </div>
  );
}

function CompleteStat({ label, done, total }: { label: string; done: number; total: number }) {
  const complete = total > 0 && done === total;
  return (
    <Card className="px-4 py-3">
      <p className="text-[11px] uppercase tracking-wider text-muted">{label}</p>
      <p className={`mt-1 text-lg font-semibold ${complete ? "text-ok" : "text-text"}`}>
        {complete ? "✓" : `${done}/${total}`}
      </p>
    </Card>
  );
}
