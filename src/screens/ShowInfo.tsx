import { useEffect, useState } from "react";
import { Field, GhostButton, PrimaryButton, inputClass } from "../components/ui";
import { api, type DetectedVolume, DuplicateWarning, ShowListItem } from "../lib/api";

export function ShowInfoScreen({
  volume,
  duplicate,
  selectedCount,
  error,
  busy,
  onBack,
  onSubmit,
}: {
  volume: DetectedVolume;
  duplicate?: DuplicateWarning | null;
  selectedCount?: number;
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
  const [mode, setMode] = useState<"new" | "existing">("new");
  const [shows, setShows] = useState<ShowListItem[]>([]);
  const [existingId, setExistingId] = useState<number | "">("");
  const [name, setName] = useState("");
  const [startDate, setStartDate] = useState(today);
  const [endDate, setEndDate] = useState(today);
  const [client, setClient] = useState("");
  const [venue, setVenue] = useState("");
  const [location, setLocation] = useState("");
  const [technician, setTechnician] = useState("");
  const [notes, setNotes] = useState("");
  const [ackDup, setAckDup] = useState(false);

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

  return (
    <div className="mx-auto max-w-2xl px-6 py-8">
      <GhostButton size="sm" onClick={onBack}>← Back</GhostButton>
      <h1 className="mt-8 text-2xl font-semibold">Attach media to a show</h1>
      <p className="mt-1 text-sm text-muted/70">
        Source: {volume.media_name || volume.name}
        {selectedCount ? ` · ${selectedCount} folder${selectedCount === 1 ? "" : "s"} selected` : ""}.
        An SSD is provenance only — it does not own the show or its sessions.
      </p>

      <div className="mt-8 grid grid-cols-2 gap-2">
        <button
          type="button"
          className={`rounded-lg border px-4 py-3 text-left text-sm ${mode === "existing" ? "border-gold/60 bg-panel" : "border-line bg-panel"}`}
          onClick={() => setMode("existing")}
        >
          <p className="font-semibold">Add media to existing show</p>
          <p className="mt-1 text-muted">Day 2 / Breakout SSD of a conference already in progress</p>
        </button>
        <button
          type="button"
          className={`rounded-lg border px-4 py-3 text-left text-sm ${mode === "new" ? "border-gold/60 bg-panel" : "border-line bg-panel"}`}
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
            <Field label="Show name" hint="Example: Electricities Annual Conference">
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
    </div>
  );
}

export function AnalysisScreen({ count }: { count?: number }) {
  return (
    <div className="flex h-full flex-col items-center justify-center p-8 text-center">
      <p className="text-[10px] font-bold uppercase tracking-[0.25em] text-gold/80">Analyzing media</p>
      <h1 className="mt-3 text-2xl font-semibold">Reading metadata</h1>
      <p className="mt-3 max-w-md text-sm text-muted">
        Scanning the drive read-only. Recorder hints are suggestions only. You will confirm every classification before transcode.
        {count ? ` ${count} files.` : ""}
      </p>
    </div>
  );
}
