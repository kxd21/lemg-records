import { useEffect, useState } from "react";
import {
  api,
  type AppConfig,
  type DropboxProbe,
  type MountedShare,
  type NasProbe,
  type NetworkServer,
} from "../lib/api";
import { Field, GhostButton, PrimaryButton, inputClass } from "../components/ui";

export function SettingsScreen({ onBack }: { onBack: () => void }) {
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [msg, setMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [nasProbe, setNasProbe] = useState<NasProbe | null>(null);
  const [dropboxProbe, setDropboxProbe] = useState<DropboxProbe | null>(null);
  const [shares, setShares] = useState<MountedShare[]>([]);
  const [servers, setServers] = useState<NetworkServer[]>([]);

  async function refreshNetwork() {
    const [mounts, smb] = await Promise.all([api.listMountedShares(), api.listSmbServers()]);
    setShares(mounts);
    setServers(smb);
    return mounts;
  }

  useEffect(() => {
    api.config().then(async (c) => {
      setConfig(c);
      const [dbx, mounts, smb] = await Promise.all([
        api.testDropbox(),
        api.listMountedShares(),
        api.listSmbServers(),
      ]);
      setDropboxProbe(dbx);
      setShares(mounts);
      setServers(smb);

      const network = mounts.filter((m) => m.is_network);
      // If a NAS share is mounted and nothing is configured yet, preselect it.
      let next = c;
      if (!c.nas_root.trim() && network.length === 1) {
        next = { ...c, nas_root: network[0].path };
        setConfig(next);
      } else if (
        !c.nas_root.trim() &&
        network.some((m) => m.name.toLowerCase().includes("lemg") || m.name.toLowerCase().includes("record"))
      ) {
        const preferred =
          network.find((m) => m.name.toLowerCase().includes("event recording")) ||
          network.find((m) => m.name.toLowerCase().includes("lemg")) ||
          network[0];
        if (preferred) {
          next = { ...c, nas_root: preferred.path };
          setConfig(next);
        }
      }

      if (next.nas_root) {
        const hit = mounts.find(
          (m) => next.nas_root === m.path || next.nas_root.startsWith(`${m.path}/`),
        );
        setNasProbe({
          configured: true,
          available: !!hit,
          writable: false,
          path: next.nas_root,
          free_bytes: null,
          message: hit
            ? `Detected mounted share: ${hit.name}. Click Test NAS, then Save.`
            : "Path set but not in the mount list yet.",
        });
      }
    });
  }, []);

  // Only poll the mount table (fast). Never re-run Bonjour on a timer — that freezes the UI.
  useEffect(() => {
    const t = setInterval(() => {
      api.listMountedShares()
        .then(setShares)
        .catch(() => undefined);
    }, 3000);
    return () => clearInterval(t);
  }, []);

  if (!config) {
    return (
      <div className="flex h-full items-center justify-center text-muted">Loading settings…</div>
    );
  }

  const networkShares = shares.filter((s) => s.is_network);
  const otherShares = shares.filter((s) => !s.is_network);

  async function selectNas(path: string) {
    setConfig((prev) => (prev ? { ...prev, nas_root: path } : prev));
    setMsg(null);
    setNasProbe({
      configured: true,
      available: true,
      writable: false,
      path,
      free_bytes: null,
      message: "Selected. Click Test NAS, then Save settings.",
    });
  }

  async function openServer(server: NetworkServer) {
    setBusy(true);
    setMsg(null);
    try {
      const result = await api.mountNetworkUrl(server.url);
      setMsg(
        `${result} Sign in if asked, then open the share folder. It will appear under Mounted shares.`,
      );
      await refreshNetwork();
    } catch (e) {
      setMsg(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function save() {
    if (!config) return;
    setBusy(true);
    setMsg(null);
    try {
      await api.saveConfig(config);
      setDropboxProbe(await api.testDropbox());
      await refreshNetwork();
      setMsg("Saved.");
    } catch (e) {
      setMsg(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="mx-auto max-w-2xl p-8">
      <GhostButton size="sm" onClick={onBack}>← Home</GhostButton>
      <h1 className="mt-8 text-2xl font-semibold">Settings</h1>
      <p className="mt-1 text-sm text-muted/70">
        Destinations and tools. Dropbox tokens live in the macOS Keychain.
      </p>

      <section className="mt-8 rounded-xl border border-line bg-panel p-5">
        <h2 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">NAS</h2>
        <p className="mt-2 text-sm text-muted">
          Finder shows <span className="font-medium text-ink">LEMG_NAS</span> under Network. That is
          the computer — you still need to open a share folder so it mounts under /Volumes.
        </p>
        <div className="mt-4 grid gap-4">
          <div>
            <p className="mb-2 text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">
              1. Open the NAS computer
            </p>
            {servers.length === 0 ? (
              <p className="text-sm text-muted">Looking for SMB servers…</p>
            ) : (
              <div className="grid gap-2">
                {servers.map((s) => (
                  <button
                    key={s.url}
                    type="button"
                    disabled={busy}
                    onClick={() => openServer(s)}
                    className={`rounded-lg border px-3 py-3 text-left text-sm ${
                      s.name.toUpperCase().includes("NAS")
                        ? "border-gold/60 bg-panel-2"
                        : "border-line bg-panel-2"
                    }`}
                  >
                    <p className="font-medium">{s.name}</p>
                    <p className="mt-1 text-xs text-muted">{s.url} · click to open in Finder</p>
                  </button>
                ))}
              </div>
            )}
          </div>

          <div>
            <div className="mb-2 flex items-center justify-between">
              <p className="text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">
                2. Pick the mounted share
              </p>
              <GhostButton onClick={() => refreshNetwork()}>Refresh</GhostButton>
            </div>
            {networkShares.length === 0 ? (
              <div className="rounded-lg border border-dashed border-line px-3 py-4 text-sm text-muted">
                Waiting for a mounted share… After LEMG_NAS opens, double-click the folder you want
                (Shows, Media, etc.). When it appears in Finder Locations with an eject icon, it will
                show up here automatically.
              </div>
            ) : (
              <div className="grid gap-2">
                {networkShares.map((s) => (
                  <button
                    key={s.path}
                    type="button"
                    onClick={() => selectNas(s.path)}
                    className={`rounded-lg border px-3 py-3 text-left text-sm ${
                      config.nas_root === s.path ? "border-gold/60 bg-panel-2" : "border-line bg-panel-2"
                    }`}
                  >
                    <p className="font-medium">{s.name}</p>
                    <p className="mt-1 text-xs text-muted">
                      {s.protocol} · {s.path}
                    </p>
                  </button>
                ))}
              </div>
            )}
          </div>

          {otherShares.length > 0 ? (
            <details className="text-sm">
              <summary className="cursor-pointer text-muted">Other local volumes</summary>
              <div className="mt-2 grid gap-2">
                {otherShares.map((s) => (
                  <button
                    key={s.path}
                    type="button"
                    onClick={() => selectNas(s.path)}
                    className="rounded-lg border border-line px-3 py-2 text-left hover:border-gold/40"
                  >
                    {s.name} <span className="text-xs text-muted">({s.path})</span>
                  </button>
                ))}
              </div>
            </details>
          ) : null}

          <Field label="NAS root path">
            <input
              className={inputClass()}
              value={config.nas_root}
              placeholder="/Volumes/Shows"
              onChange={(e) => setConfig({ ...config, nas_root: e.target.value })}
            />
          </Field>
          <Field
            label="NAS folder template"
            hint="Uses {year}/{quarter} (Q1–Q4 from show date), plus {session} and {type}"
          >
            <input
              className={inputClass()}
              value={config.nas_folder_template}
              onChange={(e) => setConfig({ ...config, nas_folder_template: e.target.value })}
            />
          </Field>
          <div className="flex flex-wrap items-center gap-3">
            <GhostButton
              disabled={busy || !config.nas_root.trim()}
              onClick={async () => {
                setBusy(true);
                setMsg(null);
                try {
                  setNasProbe(await api.testNas(config.nas_root));
                } catch (e) {
                  setMsg(String(e));
                } finally {
                  setBusy(false);
                }
              }}
            >
              {busy ? "Testing…" : "Test NAS"}
            </GhostButton>
            {nasProbe ? (
              <p className={`text-sm ${nasProbe.available && nasProbe.writable ? "text-ok" : "text-warn"}`}>
                {nasProbe.message}
              </p>
            ) : null}
          </div>
        </div>
      </section>

      <section className="mt-6 rounded-xl border border-line bg-panel p-5">
        <h2 className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted">Dropbox</h2>
        <div className="mt-4 grid gap-4">
          <Field
            label="Dropbox app key"
            hint="Create a Dropbox app (Scoped access). Add this exact redirect URI under OAuth 2:"
          >
            <input
              className={inputClass()}
              value={config.dropbox_app_key}
              onChange={(e) => setConfig({ ...config, dropbox_app_key: e.target.value })}
            />
          </Field>
          <p className="rounded-lg border border-line bg-panel-2 px-3 py-2 font-mono text-xs text-muted">
            {dropboxProbe?.redirect_uri || "http://127.0.0.1:53682/oauth"}
          </p>
          <Field
            label="Dropbox folder template"
            hint="Same year/quarter layout. A Preview still is uploaded next to each export."
          >
            <input
              className={inputClass()}
              value={config.dropbox_folder_template}
              onChange={(e) => setConfig({ ...config, dropbox_folder_template: e.target.value })}
            />
          </Field>
          <div className="flex flex-wrap items-center gap-2">
            <GhostButton
              disabled={busy}
              onClick={async () => {
                setBusy(true);
                setMsg(null);
                try {
                  await api.saveConfig(config);
                  const probe = await api.dropboxConnect(config.dropbox_app_key);
                  setDropboxProbe(probe);
                  setMsg(probe.connected ? "Dropbox connected." : probe.message);
                } catch (e) {
                  setMsg(String(e));
                  setDropboxProbe(await api.testDropbox());
                } finally {
                  setBusy(false);
                }
              }}
            >
              {busy ? "Waiting for browser…" : "Connect Dropbox"}
            </GhostButton>
            <GhostButton
              onClick={async () => {
                setDropboxProbe(await api.dropboxDisconnect());
                setMsg("Dropbox disconnected.");
              }}
            >
              Disconnect
            </GhostButton>
            <GhostButton onClick={async () => setDropboxProbe(await api.testDropbox())}>
              Test Dropbox
            </GhostButton>
          </div>
          {dropboxProbe ? (
            <p className={`text-sm ${dropboxProbe.connected ? "text-ok" : "text-warn"}`}>
              {dropboxProbe.message}
            </p>
          ) : null}
        </div>
      </section>

      <section className="mt-6 grid gap-5">
        <Field
          label="Staging root"
          hint="Local disk only. Type a path or pick a local volume below."
        >
          <input
            className={inputClass()}
            value={config.staging_root || ""}
            placeholder="Leave blank for Application Support, or e.g. /Volumes/MediaSSD/LEMG-Staging"
            onChange={(e) => setConfig({ ...config, staging_root: e.target.value })}
          />
        </Field>
        {otherShares.length > 0 ? (
          <div className="grid gap-2">
            <p className="text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">
              Local volumes for staging
            </p>
            {otherShares.map((s) => (
              <button
                key={`staging-${s.path}`}
                type="button"
                onClick={() =>
                  setConfig({
                    ...config,
                    staging_root: `${s.path}/LEMG-Staging`,
                  })
                }
                className="rounded-lg border border-line px-3 py-2 text-left text-sm hover:border-gold/40"
              >
                Use {s.name}
                <span className="mt-1 block text-xs text-muted">{s.path}/LEMG-Staging</span>
              </button>
            ))}
          </div>
        ) : null}
        <Field label="FFmpeg path override" hint="Leave blank to use Homebrew / PATH">
          <input
            className={inputClass()}
            value={config.ffmpeg_path}
            onChange={(e) => setConfig({ ...config, ffmpeg_path: e.target.value })}
          />
        </Field>
        <Field
          label="Filename template"
          hint="Tokens: {show} {date} {day} {room} {session} {type} {seq}"
        >
          <input
            className={inputClass()}
            value={config.filename_template}
            onChange={(e) => setConfig({ ...config, filename_template: e.target.value })}
          />
        </Field>
        <Field
          label="NAS folder template"
          hint="Tokens: {nas_root} {year} {quarter} {show_name} {session} {type} — e.g. …/2026/Q2/Show/Records/…"
        >
          <input
            className={inputClass()}
            value={config.nas_folder_template}
            onChange={(e) => setConfig({ ...config, nas_folder_template: e.target.value })}
          />
        </Field>
        <Field
          label="Dropbox folder template"
          hint="Same tokens as NAS. Final exports and Preview stills land under year/quarter."
        >
          <input
            className={inputClass()}
            value={config.dropbox_folder_template}
            onChange={(e) => setConfig({ ...config, dropbox_folder_template: e.target.value })}
          />
        </Field>
        <div>
          <p className="mb-1.5 text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">
            Recording types
          </p>
          <p className="mb-2 text-xs text-muted">
            Built-in catalog includes CAM 1–12, GFX, ISO, PGM, Audio, and more. Custom types typed in Review
            are saved here automatically.
          </p>
          <div className="flex flex-wrap gap-1.5">
            {config.classifications.map((c) => (
              <span
                key={c.id}
                className="rounded-md border border-line bg-panel-2 px-2 py-1 text-xs text-text/80"
              >
                {c.label}
              </span>
            ))}
          </div>
        </div>
        {msg ? <p className="text-sm text-muted">{msg}</p> : null}
        <PrimaryButton disabled={busy} onClick={save}>
          Save settings
        </PrimaryButton>
      </section>
    </div>
  );
}
