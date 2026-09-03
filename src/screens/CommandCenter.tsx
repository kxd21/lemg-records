import { useCallback, useEffect, useState } from "react";
import { bytes } from "../lib/format";
import {
  api,
  type DropboxProbe,
  type HomeState,
  type IngestDetail,
  type MountedShare,
  type NasProbe,
  type NetworkServer,
} from "../lib/api";
import { GhostButton, StatusPill } from "../components/ui";
import { UpdateBanner } from "../components/UpdateBanner";

export function CommandCenterScreen({
  home,
  onBack,
  onOpenIngest,
}: {
  home: HomeState;
  onBack: () => void;
  onOpenIngest: (id: number) => void;
}) {
  const [tab, setTab] = useState<"drives" | "files" | "destinations">("drives");
  const [shares, setShares] = useState<MountedShare[]>([]);
  const [servers, setServers] = useState<NetworkServer[]>([]);
  const [nasProbe, setNasProbe] = useState<NasProbe | null>(null);
  const [dropboxProbe, setDropboxProbe] = useState<DropboxProbe | null>(null);
  const [ingests, setIngests] = useState<IngestDetail[]>([]);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const [mounts, smb, dbx] = await Promise.all([
      api.listMountedShares(),
      api.listSmbServers(),
      api.testDropbox(),
    ]);
    setShares(mounts);
    setServers(smb);
    setDropboxProbe(dbx);
  }, []);

  useEffect(() => {
    refresh();
  }, [refresh]);

  // Poll mount table
  useEffect(() => {
    const t = setInterval(() => {
      api.listMountedShares().then(setShares).catch(() => undefined);
    }, 3000);
    return () => clearInterval(t);
  }, []);

  // Auto-probe NAS + Dropbox when switching to Destinations tab
  useEffect(() => {
    if (tab !== "destinations") return;
    api.testNas().then(setNasProbe).catch(() => undefined);
    api.testDropbox().then(setDropboxProbe).catch(() => undefined);
  }, [tab]);

  // Load detailed ingest data for the files tab
  useEffect(() => {
    if (tab !== "files") return;
    async function load() {
      const allIds = [
        ...home.active_ingests.map((i) => i.id),
        ...home.recent_ingests.map((i) => i.id),
      ];
      const unique = [...new Set(allIds)];
      const details = await Promise.all(unique.slice(0, 20).map((id) => api.ingest(id)));
      setIngests(details);
    }
    load();
  }, [tab, home.active_ingests, home.recent_ingests]);

  const networkShares = shares.filter((s) => s.is_network);
  const localDrives = shares.filter((s) => !s.is_network);
  const sourceVolumes = home.volumes.filter((v) => !v.is_network);

  const tabs = [
    { id: "drives" as const, label: "Drives" },
    { id: "files" as const, label: "Files" },
    { id: "destinations" as const, label: "Destinations" },
  ];

  return (
    <div className="mx-auto flex max-w-5xl flex-col gap-5 px-6 py-8">
      {/* Header */}
      <header className="flex items-center justify-between">
        <div>
          <GhostButton onClick={onBack}>← Home</GhostButton>
          <h1 className="mt-3 text-2xl font-semibold tracking-tight">Command Center</h1>
          <p className="mt-1 text-sm text-muted">
            Drives, files, and delivery destinations in one place.
          </p>
        </div>
      </header>

      {/* Tab bar */}
      <nav className="flex gap-1 rounded-lg border border-line bg-panel p-1">
        {tabs.map((t) => (
          <button
            key={t.id}
            onClick={() => setTab(t.id)}
            className={`flex-1 rounded-md px-3 py-1.5 text-sm font-medium transition-colors ${
              tab === t.id
                ? "bg-gold text-ink"
                : "text-muted hover:text-text"
            }`}
          >
            {t.label}
          </button>
        ))}
      </nav>

      <UpdateBanner />

      {msg ? (
        <div className="rounded-lg border border-line bg-panel px-4 py-2 text-sm text-muted">
          {msg}
        </div>
      ) : null}

      {/* ── DRIVES TAB ── */}
      {tab === "drives" ? (
        <div className="grid gap-5">
          {/* Source SSDs */}
          <Section title="Source drives" count={sourceVolumes.length}>
            {sourceVolumes.length === 0 ? (
              <Empty>No recording drives connected.</Empty>
            ) : (
              <div className="grid gap-2">
                {sourceVolumes.map((v) => (
                  <div
                    key={v.mount_path}
                    className="flex items-center justify-between rounded-lg border border-line bg-panel px-4 py-3"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="text-lg">💾</span>
                        <p className="font-medium">{v.media_name || v.name}</p>
                        <StatusPill status="Connected" />
                      </div>
                      <p className="mt-0.5 text-xs text-muted">
                        {v.mount_path} · {v.protocol || "USB"} · {bytes(v.capacity_bytes)} total · {bytes(v.free_bytes)} free
                      </p>
                      {v.volume_uuid ? (
                        <p className="text-[10px] text-muted/50">UUID {v.volume_uuid}</p>
                      ) : null}
                    </div>
                    <UsageBar used={v.used_bytes} total={v.capacity_bytes} />
                  </div>
                ))}
              </div>
            )}
          </Section>

          {/* Network shares */}
          <Section title="Network shares" count={networkShares.length}>
            {networkShares.length === 0 ? (
              <Empty>No network shares mounted. Open a server below to mount one.</Empty>
            ) : (
              <div className="grid gap-2">
                {networkShares.map((s) => (
                  <div
                    key={s.path}
                    className="flex items-center justify-between rounded-lg border border-line bg-panel px-4 py-3"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="text-lg">🗄️</span>
                        <p className="font-medium">{s.name}</p>
                        <StatusPill status="Mounted" />
                      </div>
                      <p className="mt-0.5 text-xs text-muted">
                        {s.protocol} · {s.path}
                      </p>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </Section>

          {/* Discovered servers */}
          <Section title="Network servers" count={servers.length}>
            <div className="flex items-center gap-2 mb-2">
              <GhostButton onClick={() => refresh()}>Refresh</GhostButton>
              <GhostButton onClick={() => api.openConnectToServer()}>Connect to Server…</GhostButton>
            </div>
            {servers.length === 0 ? (
              <Empty>Scanning for SMB servers on the network…</Empty>
            ) : (
              <div className="grid gap-2">
                {servers.map((s) => (
                  <button
                    key={s.url}
                    disabled={busy}
                    onClick={async () => {
                      setBusy(true);
                      setMsg(null);
                      try {
                        const result = await api.mountNetworkUrl(s.url);
                        setMsg(result);
                        await refresh();
                      } catch (e) {
                        setMsg(String(e));
                      } finally {
                        setBusy(false);
                      }
                    }}
                    className="flex items-center gap-3 rounded-lg border border-line bg-panel px-4 py-3 text-left hover:border-gold/60"
                  >
                    <span className="text-lg">🖥️</span>
                    <div>
                      <p className="font-medium">{s.name}</p>
                      <p className="text-xs text-muted">{s.url} · click to open</p>
                    </div>
                  </button>
                ))}
              </div>
            )}
          </Section>

          {/* Local volumes */}
          {localDrives.length > 0 ? (
            <Section title="Other local volumes" count={localDrives.length}>
              <div className="grid gap-2">
                {localDrives.map((s) => (
                  <div
                    key={s.path}
                    className="flex items-center gap-3 rounded-lg border border-line bg-panel px-4 py-2.5 text-sm"
                  >
                    <span className="text-muted">💿</span>
                    <div>
                      <p className="font-medium">{s.name}</p>
                      <p className="text-xs text-muted">{s.path} · {s.protocol}</p>
                    </div>
                  </div>
                ))}
              </div>
            </Section>
          ) : null}
        </div>
      ) : null}

      {/* ── FILES TAB ── */}
      {tab === "files" ? (
        <div className="grid gap-5">
          {ingests.length === 0 ? (
            <Empty>No ingests to show. Start one from the Home screen.</Empty>
          ) : (
            ingests.map((d) => (
              <div
                key={d.ingest.id}
                className="rounded-xl border border-line bg-panel"
              >
                {/* Ingest header */}
                <button
                  onClick={() => onOpenIngest(d.ingest.id)}
                  className="flex w-full items-center justify-between px-4 py-3 text-left hover:bg-panel-2"
                >
                  <div>
                    <p className="font-medium">{d.show?.name || "Untitled"}</p>
                    <p className="text-xs text-muted">
                      {d.source_name || "Unknown source"} → {d.staging_path ? "Staging" : "—"} → NAS / Dropbox
                    </p>
                  </div>
                  <StatusPill status={d.ingest.status} />
                </button>

                {/* File list */}
                <div className="border-t border-line divide-y divide-line/50">
                  {d.recordings.map((r) => (
                    <div key={r.id} className="px-4 py-2.5 text-sm">
                      <div className="flex items-center justify-between gap-3">
                        <div className="min-w-0 flex-1">
                          <p className="font-medium truncate">
                            {r.output_filename || r.original_filename}
                          </p>
                          <p className="text-[11px] text-muted truncate">{r.classification || "Unclassified"} · {bytes(r.size_bytes)}</p>
                        </div>
                        <StatusPill status={r.overall_status} />
                      </div>

                      {/* Data trace */}
                      <div className="mt-1.5 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-[10px] text-muted">
                        <span className="text-right font-medium">Source</span>
                        <span className="truncate">{r.original_path}</span>

                        {d.staging_path && r.output_filename ? (
                          <>
                            <span className="text-right font-medium">Staging</span>
                            <span className="truncate">{d.staging_path}/{r.output_filename}</span>
                          </>
                        ) : null}

                        <span className="text-right font-medium">NAS</span>
                        <span className="truncate">
                          {r.nas.remote_path || (r.nas.status === "Queued" ? "Pending" : r.nas.status)}
                          {r.nas.status === "Delivered" ? " ✓" : ""}
                        </span>

                        <span className="text-right font-medium">Dropbox</span>
                        <span className="truncate">
                          {r.dropbox.remote_path || (r.dropbox.status === "Queued" ? "Pending" : r.dropbox.status)}
                          {r.dropbox.status === "Delivered" ? " ✓" : ""}
                        </span>

                        {r.sha256 ? (
                          <>
                            <span className="text-right font-medium">SHA-256</span>
                            <span className="truncate font-mono">{r.sha256}</span>
                          </>
                        ) : null}
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            ))
          )}
        </div>
      ) : null}

      {/* ── DESTINATIONS TAB ── */}
      {tab === "destinations" ? (
        <div className="grid gap-5">
          {/* NAS */}
          <Section title="NAS">
            <div className="rounded-lg border border-line bg-panel p-4">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <span className="text-lg">🗄️</span>
                  <div>
                    <p className="font-medium">
                      {home.nas_configured ? "Configured" : "Not configured"}
                    </p>
                    <p className="text-xs text-muted">
                      {home.nas_available ? "Online and reachable" : home.nas_configured ? "Offline — will auto-reconnect" : "Set up in Settings"}
                    </p>
                  </div>
                </div>
                <Dot ok={home.nas_available} />
              </div>

              {nasProbe ? (
                <p className={`mt-3 text-sm ${nasProbe.writable ? "text-ok" : "text-warn"}`}>
                  {nasProbe.message}
                </p>
              ) : null}

              <div className="mt-3 flex gap-2">
                <GhostButton
                  disabled={busy}
                  onClick={async () => {
                    setBusy(true);
                    try {
                      setNasProbe(await api.testNas());
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  Test NAS
                </GhostButton>
                {!home.nas_available && home.nas_configured ? (
                  <GhostButton
                    disabled={busy}
                    onClick={async () => {
                      setBusy(true);
                      setMsg("Attempting to mount NAS…");
                      // Trigger a home refresh which will kick off auto_mount_nas
                      await api.home();
                      await new Promise((r) => setTimeout(r, 4000));
                      const probe = await api.testNas();
                      setNasProbe(probe);
                      setMsg(probe.available ? "NAS reconnected." : "NAS still offline. Try mounting in Finder.");
                      setBusy(false);
                    }}
                  >
                    Reconnect
                  </GhostButton>
                ) : null}
              </div>
            </div>
          </Section>

          {/* Dropbox */}
          <Section title="Dropbox">
            <div className="rounded-lg border border-line bg-panel p-4">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <span className="text-lg">☁️</span>
                  <div>
                    <p className="font-medium">
                      {dropboxProbe?.connected
                        ? dropboxProbe.account || "Connected"
                        : "Not connected"}
                    </p>
                    <p className="text-xs text-muted">
                      {dropboxProbe?.email || (dropboxProbe?.connected ? "Auto-reconnects via Keychain" : "Connect in Settings")}
                    </p>
                  </div>
                </div>
                <Dot ok={!!dropboxProbe?.connected} />
              </div>

              {dropboxProbe && !dropboxProbe.connected ? (
                <p className="mt-3 text-sm text-warn">{dropboxProbe.message}</p>
              ) : null}

              <div className="mt-3 flex gap-2">
                <GhostButton
                  disabled={busy}
                  onClick={async () => {
                    setBusy(true);
                    try {
                      setDropboxProbe(await api.testDropbox());
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  Test
                </GhostButton>
                {!dropboxProbe?.connected ? (
                  <GhostButton
                    disabled={busy}
                    onClick={async () => {
                      setBusy(true);
                      try {
                        const probe = await api.dropboxConnect();
                        setDropboxProbe(probe);
                        setMsg(probe.connected ? "Dropbox connected." : probe.message);
                      } catch (e) {
                        setMsg(String(e));
                      } finally {
                        setBusy(false);
                      }
                    }}
                  >
                    Connect
                  </GhostButton>
                ) : null}
              </div>
            </div>
          </Section>

          {/* Staging */}
          <Section title="Staging">
            <div className="rounded-lg border border-line bg-panel p-4">
              <div className="flex items-center gap-2">
                <span className="text-lg">📁</span>
                <div>
                  <p className="font-medium">Local staging area</p>
                  <p className="text-xs text-muted">
                    Files are transcoded and verified here before delivery.
                  </p>
                </div>
              </div>
              {ingests.length > 0 && ingests[0].staging_path ? (
                <p className="mt-2 text-xs text-muted break-all">
                  Current: {ingests[0].staging_path}
                </p>
              ) : null}
            </div>
          </Section>
        </div>
      ) : null}
    </div>
  );
}

/* ── Helpers ── */

function Section({
  title,
  count,
  children,
}: {
  title: string;
  count?: number;
  children: React.ReactNode;
}) {
  return (
    <section>
      <h2 className="mb-2 text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">
        {title}
        {count != null ? <span className="ml-1.5 text-text/50">{count}</span> : null}
      </h2>
      {children}
    </section>
  );
}

function Empty({ children }: { children: React.ReactNode }) {
  return (
    <div className="rounded-lg border border-dashed border-line px-4 py-6 text-center text-sm text-muted">
      {children}
    </div>
  );
}

function Dot({ ok }: { ok: boolean }) {
  return (
    <span
      className={`inline-block h-2.5 w-2.5 rounded-full ${ok ? "bg-ok" : "bg-warn"}`}
    />
  );
}

function UsageBar({ used, total }: { used: number; total: number }) {
  const pct = total > 0 ? Math.round((used / total) * 100) : 0;
  const danger = pct > 90;
  return (
    <div className="w-24 text-right">
      <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/10">
        <div
          className={`h-full transition-all ${danger ? "bg-bad" : "bg-gold"}`}
          style={{ width: `${pct}%` }}
        />
      </div>
      <p className="mt-0.5 text-[10px] text-muted">{pct}% used</p>
    </div>
  );
}
