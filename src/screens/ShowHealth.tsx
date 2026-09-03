import type { ShowHealth } from "../lib/api";
import { GhostButton, StatusPill } from "../components/ui";

export function ShowHealthScreen({
  health,
  onBack,
}: {
  health: ShowHealth;
  onBack: () => void;
}) {
  return (
    <div className="mx-auto max-w-5xl p-8">
      <GhostButton onClick={onBack}>Home</GhostButton>
      <p className="mt-8 text-[11px] font-semibold uppercase tracking-[0.22em] text-gold">Show health</p>
      <h1 className="mt-2 text-3xl font-semibold">{health.show.name}</h1>
      <p className="mt-2 text-sm text-muted">
        {health.show.start_date}
        {health.show.end_date !== health.show.start_date ? ` → ${health.show.end_date}` : ""}
        {health.show.venue ? ` · ${health.show.venue}` : ""}
      </p>

      <section className="mt-8 grid grid-cols-4 gap-3 text-sm">
        <Stat label="Sessions" value={String(health.days.reduce((n, d) => n + d.rooms.reduce((m, r) => m + r.sessions.length, 0), 0))} />
        <Stat label="Expected" value={String(health.expected)} />
        <Stat label="Received" value={String(health.received)} ok />
        <Stat label="Missing" value={String(health.missing.length)} ok={health.missing.length === 0} />
      </section>

      {health.missing.length > 0 ? (
        <section className="mt-6 rounded-lg border border-warn/40 bg-warn/10 p-4 text-sm">
          <p className="font-semibold text-warn">Missing recordings</p>
          <ul className="mt-2 space-y-1 text-muted">
            {health.missing.map((m, i) => (
              <li key={`${m.day}-${m.room}-${m.session}-${m.role}-${i}`}>
                ⚠ {m.day} / {m.room} / {m.session} / {m.role}
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      <section className="mt-8">
        <h2 className="mb-3 text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">Ingests (SSD provenance)</h2>
        {health.ingests.length === 0 ? (
          <p className="text-sm text-muted">No SSDs attached to this show yet.</p>
        ) : (
          <div className="divide-y divide-line rounded-xl border border-line bg-panel">
            {health.ingests.map((i) => (
              <div key={i.id} className="flex items-center justify-between px-4 py-3 text-sm">
                <div>
                  <p className="font-medium">Ingest #{i.id}</p>
                  <p className="text-xs text-muted">
                    NAS {i.nas_complete ? "✓" : "…"} · Dropbox {i.dropbox_complete ? "✓" : "…"}
                  </p>
                </div>
                <StatusPill status={i.status} />
              </div>
            ))}
          </div>
        )}
      </section>

      <div className="mt-10 space-y-8">
        {health.days.map((day) => (
          <section key={day.id}>
            <h2 className="text-lg font-semibold">
              Day {day.day_number}
              <span className="ml-2 text-sm font-normal text-muted">{day.date}</span>
            </h2>
            <div className="mt-4 space-y-6">
              {day.rooms.map((room) => (
                <div key={room.id}>
                  <h3 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">{room.name}</h3>
                  <div className="mt-3 space-y-4">
                    {room.sessions.map((session) => (
                      <div key={session.id} className="rounded-xl border border-line bg-panel p-4">
                        <p className="font-medium">{session.title}</p>
                        <div className="mt-3 grid gap-1 sm:grid-cols-2">
                          {session.slots.map((slot) => (
                            <div key={slot.role} className="flex items-center justify-between text-sm">
                              <span>{slot.role}</span>
                              <span className={slot.status === "received" ? "text-ok" : "text-warn"}>
                                {slot.status === "received" ? "✓" : "⚠ MISSING"}
                              </span>
                            </div>
                          ))}
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}

function Stat({ label, value, ok = true }: { label: string; value: string; ok?: boolean }) {
  return (
    <div className="rounded-lg border border-line bg-panel px-4 py-3">
      <p className="text-[11px] uppercase tracking-[0.14em] text-muted">{label}</p>
      <p className={`mt-1 font-medium ${ok ? "text-ink" : "text-warn"}`}>{value}</p>
    </div>
  );
}
