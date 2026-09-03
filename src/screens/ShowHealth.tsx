import type { ShowHealth } from "../lib/api";
import { Card, GhostButton, SectionHeader, StatusPill } from "../components/ui";

export function ShowHealthScreen({
  health,
  onBack,
}: {
  health: ShowHealth;
  onBack: () => void;
}) {
  const totalSessions = health.days.reduce((n, d) => n + d.rooms.reduce((m, r) => m + r.sessions.length, 0), 0);

  return (
    <div className="mx-auto max-w-5xl px-6 py-8">
      <GhostButton size="sm" onClick={onBack}>← Home</GhostButton>

      <div className="mt-8">
        <p className="text-[10px] font-bold uppercase tracking-[0.25em] text-gold/80">Show health</p>
        <h1 className="mt-2 text-2xl font-semibold">{health.show.name}</h1>
        <p className="mt-1 text-sm text-muted">
          {health.show.start_date}
          {health.show.end_date !== health.show.start_date ? ` → ${health.show.end_date}` : ""}
          {health.show.venue ? ` · ${health.show.venue}` : ""}
        </p>
      </div>

      <div className="mt-6 grid grid-cols-4 gap-2">
        <StatCard label="Sessions" value={String(totalSessions)} />
        <StatCard label="Expected" value={String(health.expected)} />
        <StatCard label="Received" value={String(health.received)} ok />
        <StatCard label="Missing" value={String(health.missing.length)} ok={health.missing.length === 0} />
      </div>

      {health.missing.length > 0 ? (
        <div className="mt-5 rounded-lg border border-warn/30 bg-warn/5 px-4 py-3 text-sm">
          <p className="font-medium text-warn">Missing recordings</p>
          <ul className="mt-2 space-y-0.5 text-xs text-muted">
            {health.missing.map((m, i) => (
              <li key={`${m.day}-${m.room}-${m.session}-${m.role}-${i}`}>
                ⚠ {m.day} / {m.room} / {m.session} / {m.role}
              </li>
            ))}
          </ul>
        </div>
      ) : null}

      <section className="mt-8">
        <SectionHeader>Ingests (SSD provenance)</SectionHeader>
        {health.ingests.length === 0 ? (
          <p className="text-sm text-muted">No SSDs attached to this show yet.</p>
        ) : (
          <Card className="divide-y divide-line">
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
          </Card>
        )}
      </section>

      <div className="mt-8 space-y-8">
        {health.days.map((day) => (
          <section key={day.id}>
            <h2 className="text-lg font-semibold">
              Day {day.day_number}
              <span className="ml-2 text-sm font-normal text-muted">{day.date}</span>
            </h2>
            <div className="mt-4 space-y-5">
              {day.rooms.map((room) => (
                <div key={room.id}>
                  <h3 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">{room.name}</h3>
                  <div className="mt-2 space-y-3">
                    {room.sessions.map((session) => (
                      <Card key={session.id} className="p-4">
                        <p className="font-medium">{session.title}</p>
                        <div className="mt-3 grid gap-1 sm:grid-cols-2">
                          {session.slots.map((slot) => (
                            <div key={slot.role} className="flex items-center justify-between text-sm">
                              <span className="text-muted">{slot.role}</span>
                              <span className={slot.status === "received" ? "text-ok" : "text-warn"}>
                                {slot.status === "received" ? "✓" : "⚠"}
                              </span>
                            </div>
                          ))}
                        </div>
                      </Card>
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

function StatCard({ label, value, ok = true }: { label: string; value: string; ok?: boolean }) {
  return (
    <Card className="px-4 py-3">
      <p className="text-[10px] uppercase tracking-wider text-muted">{label}</p>
      <p className={`mt-1 text-lg font-semibold ${ok ? "text-text" : "text-warn"}`}>{value}</p>
    </Card>
  );
}
