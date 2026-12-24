import { useState } from "react";
import { Card, GhostButton, PrimaryButton, ProgressBar } from "../components/ui";
import { count, desk, length, plain, size, type Job, type JobFile, type Me } from "./desk";
import { ConnectDropbox } from "./ShowApp";

export function progress(job: Job) {
  const files = job.files.filter((f) => f.state !== "skipped");
  const total = files.reduce((n, f) => n + f.size, 0);
  const sent = files.reduce((n, f) => n + (f.state === "verified" ? f.size : Math.min(f.sent, f.size)), 0);
  // Never says 100% before Dropbox has been checked.
  const percent = job.state === "done" ? 100 : total > 0 ? Math.min(99, (sent / total) * 100) : 0;
  return { total, sent, percent, left: job.bytes_per_sec > 0 ? (total - sent) / job.bytes_per_sec : null };
}

export function UploadScreen({ job, me, onMe, onHome, refresh }: { job: Job; me: Me | null; onMe: (m: Me) => void; onHome: () => void; refresh: () => Promise<unknown> }) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const p = progress(job);
  const live = job.state === "uploading" || job.state === "checking";
  const stuck = job.files.filter((f) => f.state === "failed" || f.state === "different");

  const act = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
      await refresh();
    } catch (e) {
      setError(plain(e));
    } finally {
      setBusy(false);
    }
  };

  const title = {
    uploading: "Uploading to Dropbox",
    checking: "Checking everything arrived",
    done: "It's all in Dropbox",
    paused: "Paused",
    needs_you: "This needs you",
  }[job.state];

  return (
    <div className="mx-auto flex max-w-3xl flex-col gap-6 px-8 py-9">
      <div>
        <GhostButton size="sm" onClick={onHome}>
          ← All shows
        </GhostButton>
      </div>
      <header>
        <p className="text-sm text-muted">
          {job.show} for {job.client}
        </p>
        <h1 className="mt-1 text-[28px] font-semibold tracking-[-0.03em]">{title}</h1>
        <p className="mt-2 text-sm text-muted">{job.path.split("/").filter(Boolean).join(" › ")}</p>
      </header>

      {job.state === "done" ? (
        <ClientLink job={job} busy={busy} onMake={() => act(() => desk.link(job.id))} />
      ) : (
        <Card className="p-5">
          <ProgressBar value={p.percent} tone={job.state === "needs_you" ? "bad" : "gold"} />
          <p className="mt-3 text-sm" role="status">
            {job.message ??
              `${size(p.sent)} of ${size(p.total)}${job.bytes_per_sec > 0 ? `, ${size(job.bytes_per_sec)} a second` : ""}${p.left ? `, ${left(p.left)} left` : ""}`}
          </p>
          {live ? (
            <p className="mt-1.5 text-xs text-muted">
              Keep the drive plugged in. If the internet drops or the app closes, it carries on from here when it's back.
            </p>
          ) : null}
          <div className="mt-4 flex gap-2">
            {job.state === "uploading" ? (
              <GhostButton disabled={busy} onClick={() => act(() => desk.pause(job.id))}>
                Pause
              </GhostButton>
            ) : null}
            {job.state === "paused" ? (
              <PrimaryButton disabled={busy} onClick={() => act(() => desk.resume(job.id))}>
                Carry on
              </PrimaryButton>
            ) : null}
            {job.state === "needs_you" ? (
              <PrimaryButton disabled={busy} onClick={() => act(() => desk.resume(job.id))}>
                Try again
              </PrimaryButton>
            ) : null}
          </div>
        </Card>
      )}

      {me?.connected && job.state === "needs_you" && stuck.length === 0 ? <ConnectDropbox me={me} onMe={(m) => (onMe(m), void refresh())} again /> : null}
      {me && !me.connected && !live ? <ConnectDropbox me={me} onMe={(m) => (onMe(m), void refresh())} /> : null}
      {error ? (
        <p className="rounded-xl border border-bad/30 bg-bad/[0.06] px-4 py-3 text-sm text-bad" role="alert">
          {error}
        </p>
      ) : null}

      {stuck.length > 0 && !live ? (
        <Card className="divide-y divide-line border-warn/20">
          {stuck.map((f) => (
            <div key={f.id} className="px-4 py-3.5">
              <p className="text-sm font-medium break-words">{f.to}</p>
              <p className="mt-1 text-xs text-warn">{f.error}</p>
              <div className="mt-3 flex flex-wrap gap-2">
                {f.state === "different" ? (
                  <GhostButton size="sm" disabled={busy} onClick={() => act(() => desk.settle(job.id, f.id, true))}>
                    Upload mine beside it
                  </GhostButton>
                ) : null}
                <GhostButton size="sm" disabled={busy} onClick={() => act(() => desk.settle(job.id, f.id, false))}>
                  Leave mine out
                </GhostButton>
              </div>
            </div>
          ))}
        </Card>
      ) : null}

      <section>
        <h2 className="mb-3 text-sm font-semibold text-text/75">
          {job.files.filter((f) => f.state === "verified").length} of {count(job.files.length, "file")} in Dropbox and matching the recording
        </h2>
        <Card className="divide-y divide-line">
          {job.files.map((f) => (
            <FileRow key={f.id} f={f} />
          ))}
        </Card>
      </section>
    </div>
  );
}

const left = (s: number) => (s < 90 ? "about a minute" : length(s * 1000));

function FileRow({ f }: { f: JobFile }) {
  const [text, tone] = {
    waiting: ["Waiting", "text-muted"],
    converting: ["Making a 1080p copy", "text-gold"],
    uploading: [`${Math.floor((f.sent / Math.max(1, f.size)) * 100)}%`, "text-gold"],
    verified: ["✓ Matches", "text-ok"],
    different: ["Needs you", "text-warn"],
    failed: ["Didn't make it", "text-warn"],
    skipped: ["Left out", "text-muted"],
  }[f.state];
  return (
    <div className="flex items-baseline justify-between gap-4 px-4 py-2.5 text-sm">
      <span className="min-w-0 break-words">{f.to}</span>
      <span className={`shrink-0 text-xs ${tone}`}>{text}</span>
    </div>
  );
}

/** The Mac's own clipboard first, then the web page's ways. */
async function copy(id: string, text: string): Promise<boolean> {
  if (await desk.copy(id).catch(() => false)) return true;
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    (document.getElementById("client-link") as HTMLInputElement | null)?.select();
    return document.execCommand("copy");
  }
}

function ClientLink({ job, busy, onMake }: { job: Job; busy: boolean; onMake: () => void }) {
  const [copied, setCopied] = useState(false);
  const [byHand, setByHand] = useState(false);
  const l = job.link;
  if (!l) {
    return (
      <Card className="border-gold/25 bg-gold/[0.05] p-5">
        <p className="font-semibold">Send it to the client</p>
        <p className="mt-1.5 text-sm text-text/70">
          This makes one link to the whole show. Anyone who has it can watch and download, and nobody can change or add files.
        </p>
        <div className="mt-4">
          <PrimaryButton disabled={busy} onClick={onMake}>
            {busy ? "Making the link…" : "Get client link"}
          </PrimaryButton>
        </div>
      </Card>
    );
  }
  return (
    <Card className="border-gold/25 bg-gold/[0.05] p-5">
      <p className="font-semibold">Client link</p>
      <div className="mt-3 flex items-center gap-2">
        <input
          readOnly
          id="client-link"
          aria-label="Client link"
          value={l.url}
          onFocus={(e) => e.target.select()}
          className="min-w-0 flex-1 rounded-xl bg-panel-2 px-3.5 py-2.5 text-sm outline-none ring-1 ring-inset ring-white/[0.06]"
        />
        <PrimaryButton
          onClick={async () => {
            const done = await copy(job.id, l.url);
            setCopied(done);
            setByHand(!done);
            setTimeout(() => setCopied(false), 2500);
          }}
        >
          {copied ? "Copied ✓" : "Copy"}
        </PrimaryButton>
      </div>
      {byHand ? <p className="mt-3 text-sm text-warn">The link is selected. Press Command and C to copy it.</p> : null}
      <p className={`mt-3 text-sm ${l.anyone_can_open && !l.can_edit ? "text-text/70" : "text-warn"}`}>
        {!l.anyone_can_open
          ? "This link only opens for people on LEMG's Dropbox team or with its password, so a client can't use it. A Dropbox admin can change that on the folder."
          : l.can_edit
            ? "Careful: this older link lets people change the files. Change it to viewing only in Dropbox before you send it."
            : "Anyone with this link can watch and download. Nobody can change anything."}
        {l.expires ? ` It stops working on ${new Date(l.expires).toLocaleDateString()}.` : ""}
      </p>
    </Card>
  );
}
