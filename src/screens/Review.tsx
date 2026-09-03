import { useMemo, useState } from "react";
import { bytes, duration, pct } from "../lib/format";
import { groupRecordings } from "../lib/groupRecordings";
import type { Classification, IngestDetail, PreviewFrame, RecordingDetail } from "../lib/api";
import { GhostButton, PrimaryButton, StatusPill, inputClass } from "../components/ui";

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
  onChangeType: (recordingId: number, classification: string, remember: boolean) => Promise<void>;
  onPreview: (rec: RecordingDetail) => Promise<PreviewFrame[]>;
  onConfirm: () => void;
}) {
  const [preview, setPreview] = useState<{ rec: RecordingDetail; frames: PreviewFrame[] } | null>(null);
  const [rememberId, setRememberId] = useState<number | null>(null);
  const [customFor, setCustomFor] = useState<number | null>(null);
  const [customValue, setCustomValue] = useState("");
  const unassigned = detail.recordings.filter(
    (r) => !r.classification || r.classification === "UNKNOWN",
  ).length;
  const groups = groupRecordings(detail.recordings);
  const sortedTypes = useMemo(
    () => [...types].sort((a, b) => a.label.localeCompare(b.label)),
    [types],
  );

  return (
    <div className="mx-auto max-w-6xl p-8">
      <p className="text-[11px] font-semibold uppercase tracking-[0.22em] text-gold">Review</p>
      <h1 className="mt-2 text-3xl font-semibold">{detail.show?.name}</h1>
      <p className="mt-1 text-sm text-muted">
        {detail.show?.show_date} · {detail.recordings.length} recordings · {groups.length} session
        {groups.length === 1 ? "" : "s"}
      </p>
      <p className="mt-3 max-w-2xl text-sm text-muted">
        Files are grouped by day, room, and session. Output names include the session. Pick CAM 1–12, GFX,
        ISO, PGM, Audio — or type a custom role.
      </p>

      <div className="mt-6 grid gap-8">
        {groups.map((group) => (
          <section key={group.key}>
            <div className="mb-3 border-b border-line pb-2">
              <p className="text-[11px] font-semibold uppercase tracking-[0.16em] text-gold">{group.dayLabel}</p>
              <h2 className="mt-1 text-xl font-semibold">{group.sessionTitle}</h2>
              <p className="text-sm text-muted">
                {group.roomName} · {group.recordings.length} file{group.recordings.length === 1 ? "" : "s"}
              </p>
            </div>
            <div className="grid gap-3">
              {group.recordings.map((r) => {
                const assigned = r.classification && r.classification !== "UNKNOWN";
                const known = sortedTypes.some((t) => t.id === r.classification);
                const selectValue =
                  customFor === r.id
                    ? "__custom__"
                    : known
                      ? r.classification || ""
                      : r.classification
                        ? "__custom__"
                        : "";
                return (
                  <article key={r.id} className="rounded-xl border border-line bg-panel p-4">
                    <div className="flex flex-wrap items-start justify-between gap-4">
                      <div>
                        <div className="flex items-center gap-2">
                          <StatusPill status={assigned ? r.classification! : "UNKNOWN"} />
                          {!assigned || r.classification_origin === "hint" ? (
                            <StatusPill status="Needs Review" />
                          ) : null}
                        </div>
                        <p className="mt-2 font-medium">{r.original_filename}</p>
                        <p className="text-xs text-muted">
                          {duration(r.duration_ms)} · {r.width}×{r.height} · {r.fps} · {r.codec} ·{" "}
                          {bytes(r.size_bytes)}
                          {r.audio_channels
                            ? ` · ${r.audio_channels}ch${r.audio_codec ? ` ${r.audio_codec}` : ""}`
                            : " · no audio"}
                          {r.is_interlaced ? " · interlaced → deinterlace" : ""}
                          {r.recorder_label ? ` · ${r.recorder_label}` : ""}
                          {r.confidence != null ? ` · Confidence ${pct(r.confidence * 100)}` : ""}
                        </p>
                        <ul className="mt-2 space-y-0.5 text-xs text-muted">
                          {r.evidence.map((e, i) => (
                            <li key={i}>· {e.detail}</li>
                          ))}
                        </ul>
                      </div>
                      <div className="flex min-w-56 flex-col gap-2">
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
                            <option key={t.id} value={t.id}>
                              {t.label}
                            </option>
                          ))}
                          <option value="__custom__">Custom type…</option>
                        </select>
                        {customFor === r.id || (r.classification && !known) ? (
                          <div className="flex gap-2">
                            <input
                              className={inputClass()}
                              placeholder="e.g. CAM13 or HANDHELD"
                              value={customFor === r.id ? customValue : r.classification || ""}
                              onChange={(e) => {
                                setCustomFor(r.id);
                                setCustomValue(e.target.value);
                              }}
                              onKeyDown={async (e) => {
                                if (e.key === "Enter" && customValue.trim()) {
                                  await onChangeType(r.id, customValue.trim(), rememberId === r.id);
                                  setCustomFor(null);
                                  setCustomValue("");
                                }
                              }}
                            />
                            <GhostButton
                              onClick={async () => {
                                if (!customValue.trim()) return;
                                await onChangeType(r.id, customValue.trim(), rememberId === r.id);
                                setCustomFor(null);
                                setCustomValue("");
                              }}
                            >
                              Set
                            </GhostButton>
                          </div>
                        ) : null}
                        <label className="flex items-center gap-2 text-xs text-muted">
                          <input
                            type="checkbox"
                            checked={rememberId === r.id}
                            onChange={(e) => setRememberId(e.target.checked ? r.id : null)}
                          />
                          Remember this recorder
                        </label>
                        <GhostButton
                          onClick={async () => {
                            const frames = await onPreview(r);
                            setPreview({ rec: r, frames });
                          }}
                        >
                          Preview
                        </GhostButton>
                      </div>
                    </div>
                  </article>
                );
              })}
            </div>
          </section>
        ))}
      </div>

      {error ? <p className="mt-4 text-sm text-bad">{error}</p> : null}
      {unassigned > 0 ? (
        <p className="mt-4 text-sm text-warn">
          {unassigned} recording{unassigned === 1 ? "" : "s"} still need a type.
        </p>
      ) : null}
      <div className="mt-6">
        <PrimaryButton disabled={busy || unassigned > 0} onClick={onConfirm}>
          {busy ? "Starting…" : "Start transcode"}
        </PrimaryButton>
      </div>

      {preview ? (
        <div
          className="fixed inset-0 z-20 flex items-center justify-center bg-black/70 p-6"
          onClick={() => setPreview(null)}
        >
          <div
            className="max-h-[90vh] max-w-4xl overflow-auto rounded-xl border border-line bg-panel p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between">
              <h2 className="text-lg font-semibold">{preview.rec.original_filename}</h2>
              <GhostButton onClick={() => setPreview(null)}>Close</GhostButton>
            </div>
            <div className="mt-4 grid grid-cols-2 gap-3">
              {preview.frames.map((f) => (
                <img key={f.timestamp_ms} src={f.data_url} alt="" className="rounded-lg border border-line" />
              ))}
            </div>
          </div>
        </div>
      ) : null}
    </div>
  );
}
