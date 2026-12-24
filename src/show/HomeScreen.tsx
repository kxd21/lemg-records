import { useState } from "react";
import { Card, GhostButton, ProgressBar, SectionHeader } from "../components/ui";
import { UpdateBanner } from "../components/UpdateBanner";
import { count, desk, size, type Drive, type Job, type Me } from "./desk";
import { ConnectDropbox } from "./ShowApp";
import { progress } from "./UploadScreen";

export function HomeScreen({
  me,
  onMe,
  jobs,
  drives,
  over,
  error,
  onDrive,
  onOpen,
  onForget,
  onClassic,
}: {
  me: Me | null;
  onMe: (m: Me) => void;
  jobs: Job[];
  drives: Drive[];
  over: boolean;
  error: string | null;
  onDrive: (d: Drive) => void;
  onOpen: (id: string) => void;
  onForget: (id: string) => void;
  onClassic: (settings: boolean) => void;
}) {
  return (
    <div className="mx-auto flex min-h-full max-w-4xl flex-col gap-7 px-8 py-9">
      <header className="flex items-center justify-between gap-6">
        <div className="flex items-center gap-3">
          <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-gold text-sm font-extrabold text-ink">LR</div>
          <p className="font-semibold tracking-tight">LEMG Records</p>
        </div>
        <div className="flex items-center gap-2">
          {me?.connected ? <Account me={me} onMe={onMe} /> : null}
          <GhostButton size="sm" onClick={() => onClassic(false)}>
            NAS tools
          </GhostButton>
          <GhostButton size="sm" onClick={() => onClassic(true)}>
            Settings
          </GhostButton>
        </div>
      </header>

      <UpdateBanner compact />

      {me && !me.connected ? <ConnectDropbox me={me} onMe={onMe} onSettings={() => onClassic(true)} /> : null}
      {me?.connected && me.problem && !me.offline ? <ConnectDropbox me={me} onMe={onMe} again /> : null}
      {me?.connected && me.problem && me.offline ? (
        <p className="rounded-xl border border-warn/25 bg-warn/[0.06] px-4 py-3 text-sm text-warn" role="alert">
          {me.problem}
        </p>
      ) : null}
      {error ? (
        <p className="rounded-xl border border-bad/30 bg-bad/[0.06] px-4 py-3 text-sm text-bad" role="alert">
          {error}
        </p>
      ) : null}

      <section
        className={`flex min-h-64 flex-col items-center justify-center rounded-3xl border-2 border-dashed px-8 py-12 text-center transition-colors ${
          over ? "border-gold bg-gold/[0.09]" : "border-white/15 bg-panel/60"
        }`}
      >
        <h1 className="text-[28px] font-semibold tracking-[-0.03em]">{over ? "Let go to start" : "Drop a show here"}</h1>
        <p className="mt-2 max-w-md text-sm text-muted">
          A show folder, a whole drive, or loose recordings. I sort it, you check it, then it goes to LEMG's Dropbox. Nothing on the drive changes.
        </p>
        {drives.length > 0 ? (
          <div className="mt-6 flex flex-wrap items-center justify-center gap-2">
            <span className="text-xs text-muted">Or use a whole drive:</span>
            {drives.map((d) => (
              <GhostButton key={d.path} size="sm" onClick={() => onDrive(d)}>
                {d.name}
              </GhostButton>
            ))}
          </div>
        ) : null}
      </section>

      {jobs.length > 0 ? (
        <section>
          <SectionHeader>Shows</SectionHeader>
          <Card className="divide-y divide-line">
            {jobs.map((j) => (
              <Row key={j.id} job={j} onOpen={() => onOpen(j.id)} onForget={() => onForget(j.id)} />
            ))}
          </Card>
        </section>
      ) : null}
    </div>
  );
}

function Row({ job, onOpen, onForget }: { job: Job; onOpen: () => void; onForget: () => void }) {
  const p = progress(job);
  const live = job.state === "uploading" || job.state === "checking";
  const line = {
    uploading: job.message ?? `${Math.floor(p.percent)}% uploaded`,
    checking: "Checking everything arrived",
    done: job.link ? "In Dropbox, link ready to copy" : "In Dropbox",
    paused: `Paused at ${Math.floor(p.percent)}%`,
    needs_you: job.message ?? "Needs you",
  }[job.state];
  return (
    <div className="flex items-center gap-2 pr-3 hover:bg-panel-2">
      <button type="button" onClick={onOpen} className="min-w-0 flex-1 px-4 py-3.5 text-left">
        <span className="flex items-baseline justify-between gap-4">
          <span className="truncate font-medium">
            {job.show} <span className="font-normal text-muted">for {job.client}</span>
          </span>
          <span className="shrink-0 text-xs text-muted">
            {count(job.files.length, "file")}, {size(p.total)}
          </span>
        </span>
        <span className={`mt-1 block text-xs ${job.state === "needs_you" ? "text-warn" : job.state === "done" ? "text-ok" : "text-muted"}`}>{line}</span>
        {live || job.state === "paused" ? (
          <span className="mt-2 block">
            <ProgressBar value={p.percent} />
          </span>
        ) : null}
      </button>
      {!live ? (
        <button
          type="button"
          onClick={onForget}
          aria-label={`Take ${job.show} off this list`}
          title="Take off this list. Nothing in Dropbox changes."
          className="rounded-lg px-2.5 py-1.5 text-xs text-muted hover:bg-white/5 hover:text-text"
        >
          Hide
        </button>
      ) : null}
    </div>
  );
}

function Account({ me, onMe }: { me: Me; onMe: (m: Me) => void }) {
  const [asking, setAsking] = useState(false);
  if (asking) {
    return (
      <span className="flex items-center gap-2 text-xs text-muted">
        Sign out of Dropbox?
        <GhostButton
          size="sm"
          onClick={() =>
            desk
              .disconnect()
              .then(onMe)
              .finally(() => setAsking(false))
          }
        >
          Sign out
        </GhostButton>
        <GhostButton size="sm" onClick={() => setAsking(false)}>
          Stay
        </GhostButton>
      </span>
    );
  }
  return (
    <button type="button" onClick={() => setAsking(true)} title={me.email} className="flex items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs text-muted hover:text-text">
      <span className="h-1.5 w-1.5 rounded-full bg-ok" />
      {me.name ? `Dropbox: ${me.name}` : "Dropbox connected"}
    </button>
  );
}
