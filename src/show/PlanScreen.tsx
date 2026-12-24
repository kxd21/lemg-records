import { useCallback, useEffect, useRef, useState } from "react";
import { Card, Field, GhostButton, PrimaryButton, inputClass } from "../components/ui";
import {
  count,
  desk,
  length,
  noAnswers,
  plain,
  size,
  type Answers,
  type DestinationView,
  type Me,
  type Plan,
  type PlannedSession,
  type Question,
} from "./desk";
import { ConnectDropbox } from "./ShowApp";

const ANGLES = ["Program", ...Array.from({ length: 12 }, (_, i) => `CAM ${i + 1}`), "Slides", "Stream"];

export function PlanScreen({ me, onMe, onCancel, onStarted }: { me: Me | null; onMe: (m: Me) => void; onCancel: () => void; onStarted: (id: string) => void }) {
  const [answers, setAnswers] = useState<Answers>(noAnswers);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [where, setWhere] = useState<DestinationView | null>(null);
  const [whereError, setWhereError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const turn = useRef(0);

  // Every answer re-sorts the whole show, so what's on screen is what uploads.
  useEffect(() => {
    const mine = ++turn.current;
    desk
      .plan(answers)
      .then((p) => {
        if (mine === turn.current) {
          setPlan(p);
          setError(null);
        }
      })
      .catch((e) => mine === turn.current && setError(plain(e)));
  }, [answers]);

  const change = useCallback((f: (a: Answers) => Partial<Answers>) => setAnswers((a) => ({ ...a, ...f(a) })), []);

  const named = !!(plan?.client && plan.show && plan.start);
  const look = named && me?.connected ? [plan.client, plan.show, plan.start, plan.end].join("|") : "";
  useEffect(() => {
    if (!look || answers.add_to) return;
    let stale = false;
    setWhere(null);
    setWhereError(null);
    desk
      .destination(answers)
      .then((d) => !stale && setWhere(d))
      .catch((e) => !stale && setWhereError(plain(e)));
    return () => {
      stale = true;
    };
    // Only the show's name and dates decide where it goes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [look]);

  if (!plan) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-4 px-6 text-center">
        <p className={error ? "text-bad" : "text-muted"}>{error ?? "Sorting…"}</p>
        {error ? <GhostButton onClick={onCancel}>Back</GhostButton> : null}
      </div>
    );
  }

  const similar = where?.dest.similar ?? [];
  const mustChoose = similar.length > 0 && answers.add_to === undefined;
  const tooBig = where?.space_left != null && plan.bytes > where.space_left;
  const other = plan.questions.filter((q) => q.kind !== "show");
  const hard = plan.days.flatMap((d) => d.sessions.flatMap((s) => s.files)).filter((f) => f.hard_to_open).length;
  const waitingOn = plan.questions.length + (mustChoose ? 1 : 0);
  const why = !me?.connected
    ? "Connect Dropbox first."
    : waitingOn > 0
      ? `${count(waitingOn, "question")} left to answer.`
      : plan.files === 0
        ? "Nothing is set to upload."
        : whereError
          ? whereError
          : !where && !answers.add_to
            ? "Checking Dropbox…"
            : null;

  async function start() {
    setStarting(true);
    setError(null);
    try {
      const r = await desk.start(answers);
      if (r.job) return onStarted(r.job);
      // A coworker's copy of this show turned up in the meantime.
      setWhere(await desk.destination(answers));
    } catch (e) {
      setError(plain(e));
    } finally {
      setStarting(false);
    }
  }

  return (
    <div className="mx-auto flex max-w-4xl flex-col gap-6 px-8 pt-9 pb-32">
      <div className="flex items-start justify-between gap-4">
        <header>
          <h1 className="text-[28px] font-semibold tracking-[-0.03em]">{waitingOn > 0 ? "A few things I couldn't tell" : "Here's how I sorted it"}</h1>
          <p className="mt-1.5 text-sm text-muted">Change anything that's off. Nothing uploads until you press the button.</p>
        </header>
        <GhostButton size="sm" onClick={onCancel}>
          Cancel
        </GhostButton>
      </div>

      {me && !me.connected ? <ConnectDropbox me={me} onMe={onMe} /> : null}

      <ShowDetails plan={plan} where={where} answers={answers} change={change} />

      {similar.length > 0 ? (
        <Ask title="This show may already be in Dropbox" detail="Someone may have uploaded part of it already.">
          {similar.map((s) => (
            <Pick key={s} on={answers.add_to === s} onClick={() => change(() => ({ add_to: s }))}>
              Add to {s}
            </Pick>
          ))}
          <Pick on={answers.add_to === ""} onClick={() => change(() => ({ add_to: "" }))}>
            It's a different show
          </Pick>
          {answers.add_to === "" && similar.some((s) => s.toLowerCase() === plan.folder.toLowerCase()) ? (
            <p className="basis-full text-sm text-warn">Give this one another show name above, so the two folders don't mix.</p>
          ) : null}
        </Ask>
      ) : null}

      {other.map((q) => (
        <QuestionCard key={q.id} q={q} change={change} />
      ))}

      {plan.warnings.map((w) => (
        <p key={w} className="rounded-xl border border-warn/25 bg-warn/[0.05] px-4 py-3 text-sm text-warn">
          {w}
        </p>
      ))}

      {plan.days.map((d) => (
        <section key={d.number}>
          <h2 className="mb-3 text-sm font-semibold text-text/75">{d.folder || "Show folder"}</h2>
          <Card className="divide-y divide-line">
            {d.sessions.map((s, i) => (
              <SessionRow
                key={s.key}
                s={s}
                days={plan.days.length > 1 ? plan.days.map((x) => ({ number: x.number, folder: x.folder })) : []}
                day={d.number}
                change={change}
                onUp={i > 0 ? () => change(() => ({ session_order: swap(plan, d.number, i) })) : undefined}
              />
            ))}
          </Card>
        </section>
      ))}

      {plan.can_convert && hard > 0 ? (
        <Ask
          title={`${count(hard, "recording")} may not open on a client's computer`}
          detail="They're in a format made for editing. A 1080p copy opens anywhere, but takes a while to make."
        >
          <Pick on={answers.convert === "never"} onClick={() => change(() => ({ convert: "never" }))}>
            Upload the originals
          </Pick>
          <Pick on={answers.convert === "hard_to_open"} onClick={() => change(() => ({ convert: "hard_to_open" }))}>
            1080p copies of those
          </Pick>
          <Pick on={answers.convert === "all"} onClick={() => change(() => ({ convert: "all" }))}>
            1080p copies of everything
          </Pick>
        </Ask>
      ) : null}

      <LeftOut plan={plan} change={change} />

      <footer className="fixed inset-x-0 bottom-0 z-10 border-t border-white/[0.08] bg-ink">
        <div className="mx-auto flex max-w-4xl items-center justify-between gap-6 px-8 py-4">
          <div className="min-w-0 text-sm">
            <p>
              {count(plan.files, "file")}, {size(plan.bytes)}
            </p>
            <p className={`mt-0.5 text-xs ${error || tooBig || whereError ? "text-warn" : "text-muted"}`} role="status">
              {error ?? why ?? (tooBig ? `Dropbox only has ${size(where!.space_left!)} free, so this won't all fit.` : "Ready when you are.")}
            </p>
          </div>
          <PrimaryButton disabled={!plan.ready || !!why || starting} onClick={start}>
            {starting ? "Starting…" : "Upload to Dropbox"}
          </PrimaryButton>
        </div>
      </footer>
    </div>
  );
}

type Change = (f: (a: Answers) => Partial<Answers>) => void;

/** The day's sessions with number `i` moved up one place. */
function swap(plan: Plan, day: number, i: number): string[] {
  return plan.days.flatMap((d) => {
    const keys = d.sessions.map((s) => s.key);
    if (d.number === day) [keys[i - 1], keys[i]] = [keys[i], keys[i - 1]];
    return keys;
  });
}

function ShowDetails({ plan, where, answers, change }: { plan: Plan; where: DestinationView | null; answers: Answers; change: Change }) {
  const joining = !!answers.add_to;
  const asked = plan.questions.some((q) => q.kind === "show");
  const guess = plan.questions.find((q) => q.kind === "show")?.suggestion;
  const place = (where?.path ?? "").split("/").filter(Boolean);
  return (
    <Card className={`p-5 ${asked ? "border-gold/30 bg-gold/[0.05]" : ""}`}>
      {asked ? (
        <div className="mb-4">
          <p className="font-semibold">Which show is this?</p>
          <p className="mt-1 text-sm text-text/70">The folder doesn't say{guess ? `. It was named "${guess}"` : ""}.</p>
        </div>
      ) : null}
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label="Client">
          <Typed value={plan.client} disabled={joining} placeholder="Who the show was for" onSet={(v) => change(() => ({ client: v }))} />
        </Field>
        <Field label="Show">
          <Typed value={plan.show} disabled={joining} placeholder="What it was called" onSet={(v) => change(() => ({ show: v }))} />
        </Field>
        <Field label="First day">
          <Typed type="date" value={plan.start ?? ""} disabled={joining} onSet={(v) => change(() => ({ start: v || undefined }))} />
        </Field>
        <Field label="Last day">
          <Typed type="date" value={plan.end ?? ""} disabled={joining} onSet={(v) => change(() => ({ end: v || undefined }))} />
        </Field>
      </div>
      <p className="mt-4 text-sm break-words text-muted">
        {place.length > 0 ? (
          <>
            Goes to {place.join(" › ")} › <span className="text-text">{plan.folder}</span>
          </>
        ) : plan.folder ? (
          <>
            Folder name: <span className="text-text">{plan.folder}</span>
          </>
        ) : null}
      </p>
      {where?.dest.personal ? (
        <p className="mt-2 text-sm text-warn">
          This Event Records folder is only in your own Dropbox, not LEMG's shared one. Check that you signed in with your LEMG account.
        </p>
      ) : null}
    </Card>
  );
}

/** Saves when you leave the box or press Return, so it doesn't re-sort on every key. */
function Typed({ value, onSet, type = "text", ...rest }: { value: string; onSet: (v: string) => void; type?: string; placeholder?: string; disabled?: boolean; "aria-label"?: string }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const save = () => text.trim() !== value && onSet(text.trim());
  return (
    <input
      {...rest}
      type={type}
      className={`${inputClass()} disabled:opacity-60`}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={save}
      onKeyDown={(e) => e.key === "Enter" && save()}
    />
  );
}

function Ask({ title, detail, children }: { title: string; detail: string; children: React.ReactNode }) {
  return (
    <Card className="border-gold/30 bg-gold/[0.05] p-5">
      <p className="font-semibold break-words">{title}</p>
      <p className="mt-1 text-sm break-words text-text/70">{detail}</p>
      <div className="mt-4 flex flex-wrap gap-2">{children}</div>
    </Card>
  );
}

function Pick({ on, onClick, children }: { on: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={`rounded-xl px-3.5 py-2 text-left text-sm break-words ring-1 ring-inset ${
        on ? "bg-gold font-medium text-ink ring-gold" : "bg-white/[0.045] text-text/80 ring-white/[0.08] hover:bg-white/[0.08]"
      }`}
    >
      {children}
    </button>
  );
}

function QuestionCard({ q, change }: { q: Question; change: Change }) {
  const answer = (v: string) =>
    change((a) => {
      if (q.kind === "channel") return { channels: { ...a.channels, [q.about]: v } };
      if (q.kind === "angle") return { angles: { ...a.angles, [q.about]: v } };
      if (q.kind === "day") return { session_days: { ...a.session_days, [q.about]: Number(v) } };
      return { first_day: Number(v) };
    });
  return (
    <Ask title={q.prompt} detail={q.detail}>
      {q.choices.map((c) => (
        <button
          key={c.value}
          type="button"
          onClick={() => answer(c.value)}
          className={`rounded-xl px-3.5 py-2 text-sm ring-1 ring-inset hover:bg-white/[0.08] ${
            c.value === q.suggestion ? "bg-gold/15 text-gold ring-gold/40" : "bg-white/[0.045] text-text/80 ring-white/[0.08]"
          }`}
        >
          {c.label}
          {c.value === q.suggestion ? <span className="ml-1.5 text-xs opacity-80">my guess</span> : null}
        </button>
      ))}
      {q.kind === "angle" ? (
        <Pick on={false} onClick={() => change((a) => ({ exclude: [...a.exclude, q.about] }))}>
          Leave out
        </Pick>
      ) : null}
    </Ask>
  );
}

function SessionRow({ s, days, day, change, onUp }: { s: PlannedSession; days: { number: number; folder: string }[]; day: number; change: Change; onUp?: () => void }) {
  return (
    <div className="px-4 py-4">
      <div className="flex items-center gap-3">
        <span className="w-6 shrink-0 text-sm text-muted tabular-nums">{String(s.number).padStart(2, "0")}</span>
        <div className="min-w-0 flex-1">
          <Typed value={s.title} aria-label={`Name of session ${s.number}`} onSet={(v) => change((a) => ({ session_titles: { ...a.session_titles, [s.key]: v } }))} />
        </div>
        {days.length > 0 ? (
          <select
            aria-label={`Day of ${s.title}`}
            value={day}
            onChange={(e) => change((a) => ({ session_days: { ...a.session_days, [s.key]: Number(e.target.value) } }))}
            className="rounded-xl bg-panel-2 px-2.5 py-2.5 text-xs text-text/80 ring-1 ring-inset ring-white/[0.06]"
          >
            {days.map((d) => (
              <option key={d.number} value={d.number}>
                Day {d.number}
              </option>
            ))}
          </select>
        ) : null}
        <button
          type="button"
          disabled={!onUp}
          onClick={onUp}
          aria-label={`Move ${s.title} earlier`}
          className="rounded-lg px-2.5 py-2 text-sm text-muted hover:bg-white/5 hover:text-text disabled:opacity-20"
        >
          ↑
        </button>
      </div>
      {!s.named ? <p className="mt-1.5 pl-9 text-xs text-muted">Named from its start time. Type the real name if you know it.</p> : null}
      <ul className="mt-3 flex flex-col gap-1 pl-9">
        {s.files.map((f) => (
          <li key={f.id} className="flex items-center gap-3 text-sm">
            <select
              aria-label={`Angle of ${f.name}`}
              title={f.why}
              value={ANGLES.includes(f.angle) ? f.angle : "other"}
              onChange={(e) => change((a) => ({ angles: { ...a.angles, [f.id]: e.target.value } }))}
              className="w-28 shrink-0 rounded-lg bg-panel-2 px-2 py-1.5 text-xs ring-1 ring-inset ring-white/[0.06]"
            >
              {ANGLES.includes(f.angle) ? null : <option value="other">{f.angle}</option>}
              {ANGLES.map((x) => (
                <option key={x}>{x}</option>
              ))}
            </select>
            <span className="min-w-0 flex-1 truncate text-muted" title={f.from}>
              {f.name}
            </span>
            <span className="shrink-0 text-xs text-muted tabular-nums">
              {[length(f.duration_ms), size(f.size), f.convert ? "1080p copy" : ""].filter(Boolean).join(", ")}
            </span>
            <button
              type="button"
              onClick={() => change((a) => ({ exclude: [...a.exclude, f.id], include: a.include.filter((x) => x !== f.id) }))}
              className="shrink-0 rounded-lg px-2 py-1 text-xs text-muted hover:bg-white/5 hover:text-text"
            >
              Leave out
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

function LeftOut({ plan, change }: { plan: Plan; change: Change }) {
  if (plan.left_out.length === 0 && plan.not_recordings === 0) return null;
  return (
    <details className="rounded-2xl border border-white/[0.06] bg-panel/60 px-5 py-4" open={plan.left_out.length > 0 && plan.left_out.length <= 6}>
      <summary className="cursor-pointer text-sm font-semibold text-text/75">
        Staying on the drive: {count(plan.left_out.length, "recording")}
        {plan.not_recordings > 0 ? ` and ${count(plan.not_recordings, "other file")}` : ""}
      </summary>
      <ul className="mt-3 flex flex-col gap-3">
        {plan.left_out.map((l) => (
          <li key={l.id} className="flex items-center justify-between gap-4 text-sm">
            <span className="min-w-0">
              <span className="block truncate text-text/80" title={l.from}>
                {l.from}
              </span>
              <span className="block text-xs text-muted">{l.reason}</span>
            </span>
            {l.can_include ? (
              <GhostButton size="sm" onClick={() => change((a) => ({ include: [...a.include, l.id], exclude: a.exclude.filter((x) => x !== l.id) }))}>
                Include
              </GhostButton>
            ) : null}
          </li>
        ))}
      </ul>
    </details>
  );
}
