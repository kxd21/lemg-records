import { useMemo, useState } from "react";
import { bytes, duration, pct } from "../lib/format";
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
    <div className="mx-auto max-w-6xl px-6 py-8">
      <p className="text-[10px] font-bold uppercase tracking-[0.25em] text-gold/80">Review</p>
      <h1 className="mt-2 text-2xl font-semibold">{detail.show?.name}</h1>
      <p className="mt-1 text-sm text-muted">
        {detail.show?.show_date} · {detail.recordings.length} recordings · {groups.length} session{groups.length === 1 ? "" : "s"}
      </p>
      <p className="mt-2 max-w-xl text-xs text-muted/70">
        Grouped by day, room, and session. Pick CAM 1–12, GFX, ISO, PGM, Audio — or type a custom role.
      </p>

      <div className="mt-6 grid gap-8">
        {groups.map((group) => (
          <section key={group.key}>
            <div className="mb-3 border-b border-line pb-2">
              <p className="text-[10px] font-bold uppercase tracking-[0.16em] text-gold/80">{group.dayLabel}</p>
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
                          {!assigned || r.classification_origin === "hint" ? (
                            <StatusPill status="Needs Review" />
                          ) : null}
                        </div>
                        <p className="mt-2 font-medium">{r.original_filename}</p>
                        <p className="mt-0.5 text-xs text-muted">
                          {duration(r.duration_ms)} · {r.width}×{r.height} · {r.fps} · {r.codec} · {bytes(r.size_bytes)}
                          {r.audio_channels ? ` · ${r.audio_channels}ch${r.audio_codec ? ` ${r.audio_codec}` : ""}` : " · no audio"}
                          {r.is_interlaced ? " · interlaced" : ""}
                          {r.recorder_label ? ` · ${r.recorder_label}` : ""}
                          {r.confidence != null ? ` · ${pct(r.confidence * 100)} confidence` : ""}
                        </p>
                        {r.evidence.length > 0 ? (
                          <ul className="mt-2 space-y-0.5 text-[11px] text-muted/50">
                            {r.evidence.map((e, i) => (
                              <li key={i}>· {e.detail}</li>
                            ))}
                          </ul>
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
                                  await onChangeType(r.id, customValue.trim(), rememberId === r.id);
                                  setCustomFor(null);
                                  setCustomValue("");
                                }
                              }}
                            />
                            <GhostButton
                              size="sm"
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
                        <label className="flex items-center gap-2 text-[11px] text-muted/60">
                          <input
                            type="checkbox"
                            className="accent-gold"
                            checked={rememberId === r.id}
                            onChange={(e) => setRememberId(e.target.checked ? r.id : null)}
                          />
                          Remember this recorder
                        </label>
                        <GhostButton
                          size="sm"
                          onClick={async () => {
                            const frames = await onPreview(r);
                            setPreview({ rec: r, frames });
                          }}
                        >
                          Preview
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

      {/* Preview modal */}
      {preview ? (
        <div
          className="fixed inset-0 z-20 flex items-center justify-center bg-black/80 backdrop-blur-sm p-6"
          onClick={() => setPreview(null)}
        >
          <Card
            className="max-h-[90vh] max-w-4xl overflow-auto p-5"
          >
            <div className="flex items-center justify-between" onClick={(e) => e.stopPropagation()}>
              <h2 className="text-lg font-semibold">{preview.rec.original_filename}</h2>
              <GhostButton size="sm" onClick={() => setPreview(null)}>Close</GhostButton>
            </div>
            <div className="mt-4 grid grid-cols-2 gap-3" onClick={(e) => e.stopPropagation()}>
              {preview.frames.map((f) => (
                <img key={f.timestamp_ms} src={f.data_url} alt="" className="rounded-lg border border-line" />
              ))}
            </div>
          </Card>
        </div>
      ) : null}
    </div>
  );
}
