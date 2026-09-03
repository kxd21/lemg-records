import { useEffect, useState } from "react";
import { Card, Field, GhostButton, PrimaryButton, inputClass } from "../components/ui";
import { MediaPreviewDialog } from "../components/MediaPreviewDialog";
import { api, type DetectedVolume, DriveSession, DuplicateWarning, PreviewFrame, ShowListItem } from "../lib/api";
import { recordingDateTime } from "../lib/format";

export function ShowInfoScreen({
  volume,
  duplicate,
  selectedSessions,
  error,
  busy,
  onBack,
  onSubmit,
}: {
  volume: DetectedVolume;
  duplicate?: DuplicateWarning | null;
  selectedSessions: DriveSession[];
  error?: string | null;
  busy: boolean;
  onBack: () => void;
  onSubmit: (payload: {
    mode: "new" | "existing";
    existing_show_id?: number;
    name: string;
    start_date: string;
    end_date: string;
    client?: string;
    venue?: string;
    location?: string;
    technician?: string;
    notes?: string;
    acknowledge_duplicate: boolean;
  }) => void;
}) {
  const today = new Date().toISOString().slice(0, 10);
  const suggestedName = showNameSuggestion(selectedSessions);
  const suggestedDate = localDateValue(selectedSessions.map((session) => session.first_media_at).filter(Boolean)[0]) || today;
  const [mode, setMode] = useState<"new" | "existing">("new");
  const [shows, setShows] = useState<ShowListItem[]>([]);
  const [existingId, setExistingId] = useState<number | "">("");
  const [name, setName] = useState(suggestedName);
  const [startDate, setStartDate] = useState(suggestedDate);
  const [endDate, setEndDate] = useState(suggestedDate);
  const [client, setClient] = useState("");
  const [venue, setVenue] = useState("");
  const [location, setLocation] = useState("");
  const [technician, setTechnician] = useState("");
  const [notes, setNotes] = useState("");
  const [ackDup, setAckDup] = useState(false);
  const [previewingPath, setPreviewingPath] = useState<string | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [preview, setPreview] = useState<{ title: string; frames: PreviewFrame[] } | null>(null);

  useEffect(() => {
    api.listShows().then((list) => {
      setShows(list);
      if (list.length > 0) setMode("existing");
    }).catch(() => undefined);
  }, []);

  const selectedShow = shows.find((s) => s.id === existingId);
  const canSubmit =
    mode === "existing"
      ? existingId !== ""
      : name.trim().length > 0 && !!startDate && endDate >= startDate;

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
      <GhostButton size="sm" onClick={onBack}>← Back</GhostButton>
      <h1 className="mt-8 text-[28px] font-semibold tracking-[-0.035em]">Attach media to a show</h1>
      <p className="mt-1 text-sm text-muted/70">
        Source: {volume.media_name || volume.name}
        {selectedSessions.length ? ` · ${selectedSessions.length} folder${selectedSessions.length === 1 ? "" : "s"} selected` : ""}.
        An SSD is provenance only — it does not own the show or its sessions.
      </p>

      <Card className="mt-6 p-4">
        <div className="flex items-center justify-between gap-3">
          <div>
            <p className="text-sm font-medium">Selected drive contents</p>
            <p className="mt-0.5 text-xs text-muted">Use these folder and file names to identify the show before continuing.</p>
          </div>
          {selectedSessions[0]?.first_media_at ? (
            <span className="shrink-0 text-[11px] text-muted">{recordingDateTime(selectedSessions[0].first_media_at)}</span>
          ) : null}
        </div>
        <div className="mt-3 grid gap-2">
          {selectedSessions.map((session) => {
            const paths = session.sample_paths || [];
            return (
              <details key={session.id} className="rounded-lg border border-line bg-black/10 px-3 py-2" open={selectedSessions.length === 1}>
                <summary className="cursor-pointer text-sm font-medium">
                  {session.label} <span className="font-normal text-muted">· {session.file_count} files</span>
                </summary>
                <div className="mt-2 grid gap-1.5">
                  {paths.map((path) => (
                    <div key={path} className="flex items-center justify-between gap-3">
                      <span className="min-w-0 truncate font-mono text-[11px] text-muted" title={path}>{pathWithinSession(path, session.id)}</span>
                      <GhostButton size="sm" disabled={previewingPath != null} onClick={() => previewFile(path)}>
                        {previewingPath === path ? "Loading…" : "Preview"}
                      </GhostButton>
                    </div>
                  ))}
                </div>
              </details>
            );
          })}
        </div>
        {previewError ? <p className="mt-3 text-xs text-bad" role="alert">{previewError}</p> : null}
      </Card>

      <div className="mt-8 grid grid-cols-2 gap-2">
        <button
          type="button"
          className={`rounded-2xl px-4 py-3.5 text-left text-sm ring-1 ring-inset ${mode === "existing" ? "bg-gold/[0.07] ring-gold/30" : "bg-panel ring-white/[0.06] hover:bg-panel-2"}`}
          onClick={() => setMode("existing")}
        >
          <p className="font-semibold">Add media to existing show</p>
          <p className="mt-1 text-muted">Day 2 / Breakout SSD of a conference already in progress</p>
        </button>
        <button
          type="button"
          className={`rounded-2xl px-4 py-3.5 text-left text-sm ring-1 ring-inset ${mode === "new" ? "bg-gold/[0.07] ring-gold/30" : "bg-panel ring-white/[0.06] hover:bg-panel-2"}`}
          onClick={() => setMode("new")}
        >
          <p className="font-semibold">Create new show</p>
          <p className="mt-1 text-muted">First SSD for this event</p>
        </button>
      </div>

      <form
        className="mt-8 grid gap-5"
        onSubmit={(e) => {
          e.preventDefault();
          if (mode === "existing" && existingId !== "") {
            onSubmit({
              mode,
              existing_show_id: Number(existingId),
              name: selectedShow?.name || "",
              start_date: selectedShow?.start_date || startDate,
              end_date: selectedShow?.end_date || endDate,
              acknowledge_duplicate: ackDup,
            });
            return;
          }
          onSubmit({
            mode: "new",
            name,
            start_date: startDate,
            end_date: endDate,
            client: client || undefined,
            venue: venue || undefined,
            location: location || undefined,
            technician: technician || undefined,
            notes: notes || undefined,
            acknowledge_duplicate: ackDup,
          });
        }}
      >
        {mode === "existing" ? (
          <Field label="Existing show" hint="Do not create a second Electricities show for the next SSD.">
            {shows.length === 0 ? (
              <p className="text-sm text-muted">No shows yet. Create a new show instead.</p>
            ) : (
              <select
                className={inputClass()}
                value={existingId}
                onChange={(e) => setExistingId(e.target.value ? Number(e.target.value) : "")}
                required
              >
                <option value="">Select a show…</option>
                {shows.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name} ({s.start_date}
                    {s.end_date !== s.start_date ? ` → ${s.end_date}` : ""})
                    {s.missing > 0 ? ` · ${s.missing} missing` : ""}
                  </option>
                ))}
              </select>
            )}
          </Field>
        ) : (
          <>
            <Field label="Show name" hint={suggestedName ? "Suggested from the selected folder name — edit as needed." : "Example: Electricities Annual Conference"}>
              <input className={inputClass()} value={name} onChange={(e) => setName(e.target.value)} required />
            </Field>
            <div className="grid grid-cols-2 gap-4">
              <Field label="Start date">
                <input
                  className={inputClass()}
                  type="date"
                  value={startDate}
                  onChange={(e) => {
                    setStartDate(e.target.value);
                    if (endDate < e.target.value) setEndDate(e.target.value);
                  }}
                  required
                />
              </Field>
              <Field label="End date">
                <input
                  className={inputClass()}
                  type="date"
                  value={endDate}
                  min={startDate}
                  onChange={(e) => setEndDate(e.target.value)}
                  required
                />
              </Field>
            </div>
            <div className="grid grid-cols-2 gap-4">
              <Field label="Client">
                <input className={inputClass()} value={client} onChange={(e) => setClient(e.target.value)} />
              </Field>
              <Field label="Venue">
                <input className={inputClass()} value={venue} onChange={(e) => setVenue(e.target.value)} />
              </Field>
            </div>
            <div className="grid grid-cols-2 gap-4">
              <Field label="Location">
                <input className={inputClass()} value={location} onChange={(e) => setLocation(e.target.value)} />
              </Field>
              <Field label="Technician">
                <input className={inputClass()} value={technician} onChange={(e) => setTechnician(e.target.value)} />
              </Field>
            </div>
            <Field label="Notes">
              <textarea className={inputClass()} rows={3} value={notes} onChange={(e) => setNotes(e.target.value)} />
            </Field>
          </>
        )}

        {duplicate ? (
          <label className="flex items-start gap-3 rounded-lg border border-warn/40 bg-warn/10 p-3 text-sm">
            <input type="checkbox" checked={ackDup} onChange={(e) => setAckDup(e.target.checked)} />
            <span>
              Re-ingest anyway. Previous: {duplicate.previous_show_name} on {duplicate.previous_show_date}. NAS{" "}
              {duplicate.nas_status}, Dropbox {duplicate.dropbox_status}.
            </span>
          </label>
        ) : null}
        {error ? <p className="text-sm text-bad">{error}</p> : null}
        <PrimaryButton type="submit" disabled={busy || !canSubmit}>
          {busy ? "Analyzing…" : "Continue"}
        </PrimaryButton>
      </form>
      {preview ? (
        <MediaPreviewDialog title={preview.title} frames={preview.frames} onClose={() => setPreview(null)} />
      ) : null}
    </div>
  );
}

function showNameSuggestion(sessions: DriveSession[]): string {
  const ignored = new Set(["aja", "atem", "dcim", "video", "videos", "recordings", "clips", "drive root"]);
  const labels = sessions
    .map((session) => session.label.replace(/[_-]+/g, " ").replace(/\s+/g, " ").trim())
    .filter((label) => label && !ignored.has(label.toLowerCase()));
  if (labels.length === 0) return "";
  if (labels.length === 1) return labels[0];
  const split = labels.map((label) => label.split(" "));
  const common: string[] = [];
  for (let index = 0; index < split[0].length; index += 1) {
    const word = split[0][index];
    if (!split.every((parts) => parts[index]?.toLowerCase() === word.toLowerCase())) break;
    common.push(word);
  }
  return common.length >= 2 ? common.join(" ") : "";
}

function localDateValue(value: string | null | undefined): string | null {
  if (!value) return null;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return null;
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

function pathWithinSession(path: string, sessionId: string): string {
  const prefix = sessionId ? `${sessionId}/` : "";
  return prefix && path.startsWith(prefix) ? path.slice(prefix.length) : path;
}

function fileName(path: string): string {
  return path.split(/[/\\]/).pop() || path;
}

export function AnalysisScreen({ count }: { count?: number }) {
  return (
    <div className="flex h-full flex-col items-center justify-center p-8 text-center">
      <p className="text-xs font-medium text-muted">Analyzing media</p>
      <h1 className="mt-2 text-[28px] font-semibold tracking-[-0.035em]">Reading metadata</h1>
      <p className="mt-3 max-w-md text-sm text-muted">
        Scanning the drive read-only. Recorder hints are suggestions only. You will confirm every classification before transcode.
        {count ? ` ${count} files.` : ""}
      </p>
    </div>
  );
}
