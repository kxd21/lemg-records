import { useMemo, useState } from "react";
import { bytes, duration, pct, recordingDateTime } from "../lib/format";
import { groupRecordings } from "../lib/groupRecordings";
import type { Classification, IngestDetail, PreviewFrame, RecordingDetail } from "../lib/api";
import { Card, GhostButton, PrimaryButton, StatusPill, inputClass } from "../components/ui";

export function ReviewScreen({
  detail,
  types,
  error,
  busy,
  onChangeType,
  onPreview,
  onConfirm,
}: {
  detail: IngestDetail;
  types: Classification[];
  error?: string | null;
  busy: boolean;
  onChangeType: (recordingId: number, classification: string, remember: boolean) => Promise<boolean>;
  onPreview: (rec: RecordingDetail) => Promise<PreviewFrame[]>;
  onConfirm: () => void;
}) {
  const [preview, setPreview] = useState<{ rec: RecordingDetail; frames: PreviewFrame[] } | null>(null);
  const [rememberId, setRememberId] = useState<number | null>(null);
  const [customFor, setCustomFor] = useState<number | null>(null);
  const [customValue, setCustomValue] = useState("");
  const [previewingId, setPreviewingId] = useState<number | null>(null);
  const unassigned = detail.recordings.filter(
    (r) => !r.classification || r.classification === "UNKNOWN",
  ).length;
  const groups = groupRecordings(detail.recordings);
  const sortedTypes = useMemo(
    () => [...types].sort((a, b) => a.label.localeCompare(b.label)),
    [types],
  );

  return (
    <div className="mx-auto max-w-6xl px-8 py-10">
      <p className="text-xs font-medium text-muted">Review recordings</p>
      <h1 className="mt-1 text-[28px] font-semibold tracking-[-0.035em]">{detail.show?.name}</h1>
      <p className="mt-1 text-sm text-muted">
        {detail.show?.show_date} · {detail.recordings.length} recordings · {groups.length} session{groups.length === 1 ? "" : "s"}
      </p>
      <p className="mt-2 max-w-xl text-xs text-muted/70">
        Grouped by day, room, and session. Corrections train the local classifier; remembered recorder mappings take priority.
      </p>
      {error ? (
        <div className="mt-4 rounded-lg border border-bad/30 bg-bad/5 px-4 py-3 text-sm text-bad" role="alert">
          {error}
        </div>
      ) : null}

      <div className="mt-6 grid gap-8">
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
              {group.recordings.map((r) => {
                const assigned = r.classification && r.classification !== "UNKNOWN";
                const known = sortedTypes.some((t) => t.id === r.classification);
                const selectValue =
                  customFor === r.id ? "__custom__"
                  : known ? r.classification || ""
                  : r.classification ? "__custom__" : "";
                return (
                  <Card key={r.id} className="p-4">
                    <div className="flex flex-wrap items-start justify-between gap-4">
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <StatusPill status={assigned ? r.classification! : "UNKNOWN"} />
                          {r.needs_review ? (
                            <StatusPill status={r.classification_origin === "learned" ? "Learned suggestion" : "Needs Review"} />
                          ) : null}
                        </div>
                        <p className="mt-2 font-medium">{r.original_filename}</p>
                        <div className="mt-2 flex flex-wrap items-center gap-2">
                          <span className="rounded-md border border-gold/20 bg-gold/10 px-2.5 py-1 text-xs font-medium tabular-nums text-gold">
                            {r.recorded_at ? `Recorded ${recordingDateTime(r.recorded_at)}` : "Date & time unavailable"}
                          </span>
                          {r.source_timecode ? (
                            <span className="rounded-md border border-line bg-white/[0.025] px-2.5 py-1 font-mono text-xs tabular-nums text-text/80">
                              TC {r.source_timecode}
                            </span>
                          ) : null}
                        </div>
                        {r.recorded_at_source ? (
                          <p className="mt-1 text-[11px] text-muted/55">Time from {r.recorded_at_source.toLowerCase()}</p>
                        ) : null}
                        <p className="mt-1.5 text-xs text-muted">
                          {duration(r.duration_ms)} · {r.width}×{r.height} · {r.fps} · {r.codec} · {bytes(r.size_bytes)}
                          {r.audio_channels ? ` · ${r.audio_channels}ch${r.audio_codec ? ` ${r.audio_codec}` : ""}` : " · no audio"}
                          {r.is_interlaced ? " · interlaced" : ""}
                          {r.recorder_label ? ` · ${r.recorder_label}` : ""}
                          {r.confidence != null ? ` · ${pct(r.confidence * 100)} confidence` : ""}
                        </p>
                        {r.evidence.length > 0 ? (
                          <details className="mt-2 text-[11px] text-muted/55">
                            <summary className="w-fit cursor-pointer select-none hover:text-muted">
                              Why this suggestion?
                            </summary>
                            <ul className="mt-1 space-y-0.5 pl-2">
                              {r.evidence.map((e, i) => (
                                <li key={i}>· {e.detail}</li>
                              ))}
                            </ul>
                          </details>
                        ) : null}
                      </div>
                      <div className="flex w-56 shrink-0 flex-col gap-2">
                        <select
                          className={inputClass()}
                          value={selectValue}
                          onChange={async (e) => {
                            const value = e.target.value;
                            if (value === "__custom__") {
                              setCustomFor(r.id);
                              setCustomValue(r.classification && !known ? r.classification : "");
                              return;
                            }
                            setCustomFor(null);
                            if (!value) return;
                            await onChangeType(r.id, value, rememberId === r.id);
                          }}
                        >
                          <option value="">Assign type…</option>
                          {sortedTypes.map((t) => (
                            <option key={t.id} value={t.id}>{t.label}</option>
                          ))}
                          <option value="__custom__">Custom type…</option>
                        </select>
                        {customFor === r.id || (r.classification && !known) ? (
                          <div className="flex gap-1.5">
                            <input
                              className={inputClass()}
                              placeholder="e.g. CAM13"
                              value={customFor === r.id ? customValue : r.classification || ""}
                              onChange={(e) => { setCustomFor(r.id); setCustomValue(e.target.value); }}
                              onKeyDown={async (e) => {
                                if (e.key === "Enter" && customValue.trim()) {
                                  const saved = await onChangeType(r.id, customValue.trim(), rememberId === r.id);
                                  if (saved) {
                                    setCustomFor(null);
                                    setCustomValue("");
                                  }
                                }
                              }}
                            />
                            <GhostButton
                              size="sm"
                              onClick={async () => {
                                if (!customValue.trim()) return;
                                const saved = await onChangeType(r.id, customValue.trim(), rememberId === r.id);
                                if (saved) {
                                  setCustomFor(null);
                                  setCustomValue("");
                                }
                              }}
                            >
                              Set
                            </GhostButton>
                          </div>
                        ) : null}
                        <label className="flex items-center gap-2 text-[11px] text-muted/60">
                          <input
                            type="checkbox"
                            className="accent-gold"
                            checked={rememberId === r.id}
                            onChange={(e) => setRememberId(e.target.checked ? r.id : null)}
                          />
                          Always use for this recorder/channel
                        </label>
                        <GhostButton
                          size="sm"
                          disabled={previewingId != null}
                          onClick={async () => {
                            setPreviewingId(r.id);
                            try {
                              const frames = await onPreview(r);
                              if (frames.length > 0) setPreview({ rec: r, frames });
                            } finally {
                              setPreviewingId(null);
                            }
                          }}
                        >
                          {previewingId === r.id ? "Creating preview…" : "Preview"}
                        </GhostButton>
                      </div>
                    </div>
                  </Card>
                );
              })}
            </div>
          </section>
        ))}
      </div>

      <div className="sticky bottom-4 mt-8 flex items-center justify-between gap-4 rounded-2xl border border-white/[0.08] bg-panel/95 p-3 shadow-[0_18px_60px_rgba(0,0,0,0.4)] backdrop-blur-xl">
        <p className={`pl-2 text-sm ${unassigned > 0 ? "text-warn" : "text-ok"}`}>
          {unassigned > 0
            ? `${unassigned} recording${unassigned === 1 ? "" : "s"} left to classify`
            : "All recordings are ready"}
        </p>
        <PrimaryButton disabled={busy || unassigned > 0} onClick={onConfirm}>
          {busy ? "Starting…" : "Start transcode"}
        </PrimaryButton>
      </div>

      {/* Preview modal */}
      {preview ? (
        <div
          className="fixed inset-0 z-20 flex items-center justify-center bg-black/80 backdrop-blur-sm p-6"
          onClick={() => setPreview(null)}
          role="dialog"
          aria-modal="true"
          aria-label={`Preview of ${preview.rec.original_filename}`}
        >
          <div onClick={(e) => e.stopPropagation()}>
            <Card className="max-h-[90vh] max-w-4xl overflow-auto p-5">
              <div className="flex items-center justify-between">
                <h2 className="text-lg font-semibold">{preview.rec.original_filename}</h2>
                <GhostButton size="sm" onClick={() => setPreview(null)}>Close</GhostButton>
              </div>
              <div className="mt-4 grid grid-cols-2 gap-3">
                {preview.frames.map((f) => (
                  <img
                    key={f.timestamp_ms}
                    src={f.data_url}
                    alt={`Preview at ${duration(f.timestamp_ms)}`}
                    className="rounded-lg border border-line"
                  />
                ))}
              </div>
            </Card>
          </div>
        </div>
      ) : null}
    </div>
  );
}
