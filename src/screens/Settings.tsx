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
  const [loadError, setLoadError] = useState<string | null>(null);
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

  async function loadSettings() {
    setLoadError(null);
    try {
      const c = await api.config();
      setConfig(c);
      const [dbxResult, mountsResult, smbResult] = await Promise.allSettled([
        api.testDropbox(),
        api.listMountedShares(),
        api.listSmbServers(),
      ]);

      const mounts = mountsResult.status === "fulfilled" ? mountsResult.value : [];
      if (dbxResult.status === "fulfilled") setDropboxProbe(dbxResult.value);
      setShares(mounts);
      if (smbResult.status === "fulfilled") setServers(smbResult.value);

      const unavailable: string[] = [];
      if (dbxResult.status === "rejected") unavailable.push("Dropbox status");
      if (mountsResult.status === "rejected") unavailable.push("mounted volumes");
      if (smbResult.status === "rejected") unavailable.push("network servers");
      if (unavailable.length > 0) {
        setMsg(`Settings loaded, but ${unavailable.join(", ")} could not be checked.`);
      }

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
    } catch (e) {
      setLoadError(`Could not load settings: ${String(e).replace(/^Error:\s*/, "")}`);
    }
  }

  useEffect(() => {
    void loadSettings();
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
      <div className="flex h-full flex-col items-center justify-center gap-4 px-6 text-center">
        <p className={loadError ? "text-bad" : "text-muted"} role={loadError ? "alert" : undefined}>
          {loadError || "Loading settings…"}
        </p>
        {loadError ? (
          <div className="flex gap-2">
            <GhostButton onClick={onBack}>← Home</GhostButton>
            <PrimaryButton onClick={loadSettings}>Try again</PrimaryButton>
          </div>
        ) : null}
      </div>
    );
  }

  const networkShares = shares.filter((s) => s.is_network);
  const otherShares = shares.filter((s) => !s.is_network);
  const preferredServers = servers.filter((s) => {
    const name = s.name.toLowerCase();
    return name.includes("lemg") || name.includes("nas");
  });
  const featuredServers = preferredServers.length > 0 ? preferredServers : servers;
  const otherServers = preferredServers.length > 0
    ? servers.filter((s) => !preferredServers.some((preferred) => preferred.url === s.url))
    : [];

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
    <div className="mx-auto max-w-3xl px-8 py-10">
      <GhostButton size="sm" onClick={onBack}>← Home</GhostButton>
      <h1 className="mt-8 text-[28px] font-semibold tracking-[-0.035em]">Settings</h1>
      <p className="mt-1 text-sm text-muted/70">
        Destinations and tools. Dropbox tokens live in the macOS Keychain.
      </p>

      <section className="mt-8 rounded-2xl border border-white/[0.06] bg-panel/90 p-6">
        <h2 className="text-base font-semibold tracking-tight">NAS</h2>
        <p className="mt-2 text-sm text-muted">
          Finder shows <span className="font-medium text-text">LEMG_NAS</span> under Network. That is
          the computer — you still need to open a share folder so it mounts under /Volumes.
        </p>
        <div className="mt-4 grid gap-4">
          <div>
            <p className="mb-2 text-xs font-medium text-muted">
              1. Open the NAS computer
            </p>
            {servers.length === 0 ? (
              <p className="text-sm text-muted">Looking for SMB servers…</p>
            ) : (
              <div className="grid gap-2">
                {featuredServers.map((s) => (
                  <ServerChoice key={s.url} server={s} busy={busy} onOpen={openServer} featured />
                ))}
                {otherServers.length > 0 ? (
                  <details className="mt-1 text-sm">
                    <summary className="cursor-pointer text-muted hover:text-text">
                      Other network computers ({otherServers.length})
                    </summary>
                    <div className="mt-2 grid gap-2">
                      {otherServers.map((s) => (
                        <ServerChoice key={s.url} server={s} busy={busy} onOpen={openServer} />
                      ))}
                    </div>
                  </details>
                ) : null}
              </div>
            )}
          </div>

          <div>
            <div className="mb-2 flex items-center justify-between">
              <p className="text-xs font-medium text-muted">
                2. Pick the mounted share
              </p>
              <GhostButton
                onClick={() => {
                  setMsg(null);
                  refreshNetwork().catch((e) => setMsg(`Could not refresh network shares: ${String(e)}`));
                }}
              >
                Refresh
              </GhostButton>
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
                    className={`rounded-xl px-3.5 py-3 text-left text-sm ring-1 ring-inset ${
                      config.nas_root === s.path ? "bg-gold/[0.055] ring-gold/30" : "bg-panel-2 ring-white/[0.06] hover:bg-white/[0.06]"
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
                    className="rounded-xl bg-panel-2 px-3 py-2.5 text-left ring-1 ring-inset ring-white/[0.06] hover:bg-white/[0.06]"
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

      <section className="mt-6 rounded-2xl border border-white/[0.06] bg-panel/90 p-6">
        <h2 className="text-base font-semibold tracking-tight">Dropbox</h2>
        <div
          className={`mt-3 rounded-lg border px-3 py-2 text-sm ${
            dropboxProbe?.connected
              ? "border-ok/30 bg-ok/10 text-ok"
              : "border-warn/30 bg-warn/10 text-warn"
          }`}
        >
          {dropboxProbe?.connected
            ? dropboxProbe.message
            : "Not connected yet. Pasting the redirect URI (the 127.0.0.1 address) into Dropbox only registers the callback — you still must click Connect Dropbox below and Allow in the browser."}
        </div>
        <ol className="mt-3 list-decimal space-y-1.5 pl-5 text-xs text-muted">
          <li>
            Open{" "}
            <span className="text-text/80">dropbox.com/developers/apps</span> → your app.
          </li>
          <li>
            <span className="text-text/80">Permissions</span>: enable account_info.read, files.content.write,
            files.content.read, files.metadata.read → <span className="text-text/80">Submit</span>.
          </li>
          <li>
            <span className="text-text/80">Settings → OAuth 2 → Redirect URIs</span>: paste the URI below
            (Copy), then Add.
          </li>
          <li>
            Copy <span className="text-text/80">App key</span> and{" "}
            <span className="text-text/80">App secret</span> into the fields below (not the URI).
          </li>
          <li>
            Click <span className="text-text/80">Connect Dropbox</span>, keep this window open, click{" "}
            <span className="text-text/80">Allow</span> in the browser until you see “LEMG Records / Dropbox
            connected”.
          </li>
        </ol>
        <div className="mt-4 grid gap-4">
          <Field label="Dropbox app key" hint="App key from Dropbox Settings tab — never the redirect URI.">
            <input
              className={inputClass()}
              value={config.dropbox_app_key}
              placeholder="e.g. t3fipi…"
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setConfig({ ...config, dropbox_app_key: e.target.value.trim() })}
            />
          </Field>
          <Field
            label="Dropbox app secret"
            hint="App secret from the same Settings tab. Required for most Dropbox apps."
          >
            <input
              className={inputClass()}
              type="password"
              value={config.dropbox_app_secret || ""}
              placeholder="Paste App secret"
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setConfig({ ...config, dropbox_app_secret: e.target.value.trim() })}
            />
          </Field>
          <div>
            <p className="mb-1.5 text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">
              Redirect URI — paste this into Dropbox only (not into App key)
            </p>
            <div className="flex items-center gap-2">
              <p className="flex-1 rounded-lg border border-line bg-panel-2 px-3 py-2 font-mono text-xs text-text">
                {dropboxProbe?.redirect_uri || "http://127.0.0.1:53682/oauth"}
              </p>
              <GhostButton
                size="sm"
                onClick={async () => {
                  const uri = dropboxProbe?.redirect_uri || "http://127.0.0.1:53682/oauth";
                  try {
                    await navigator.clipboard.writeText(uri);
                    setMsg("Redirect URI copied — paste it into Dropbox OAuth Redirect URIs, then click Connect Dropbox here.");
                  } catch {
                    setMsg(`Copy this URI manually: ${uri}`);
                  }
                }}
              >
                Copy
              </GhostButton>
            </div>
          </div>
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
            <PrimaryButton
              disabled={busy || !config.dropbox_app_key.trim()}
              onClick={async () => {
                setBusy(true);
                setMsg(null);
                try {
                  if (!config.dropbox_app_secret?.trim()) {
                    setMsg(
                      "App secret is empty. Paste the App secret from Dropbox (Settings tab), Save is automatic when you Connect.",
                    );
                  }
                  await api.saveConfig(config);
                  const probe = await api.dropboxConnect(
                    config.dropbox_app_key,
                    config.dropbox_app_secret || undefined,
                  );
                  setDropboxProbe(probe);
                  setMsg(probe.connected ? "Dropbox connected." : probe.message);
                } catch (e) {
                  setMsg(String(e));
                  try {
                    setDropboxProbe(await api.testDropbox());
                  } catch {
                    // Keep the original connection error; it is more useful.
                  }
                } finally {
                  setBusy(false);
                }
              }}
            >
              {busy ? "Waiting for browser… click Allow" : "Connect Dropbox"}
            </PrimaryButton>
            <GhostButton
              disabled={busy}
              onClick={async () => {
                setBusy(true);
                setMsg(null);
                try {
                  setDropboxProbe(await api.dropboxDisconnect());
                  setMsg("Dropbox disconnected.");
                } catch (e) {
                  setMsg(`Could not disconnect Dropbox: ${String(e)}`);
                } finally {
                  setBusy(false);
                }
              }}
            >
              Disconnect
            </GhostButton>
            <GhostButton
              disabled={busy}
              onClick={async () => {
                setBusy(true);
                setMsg(null);
                try {
                  setDropboxProbe(await api.testDropbox());
                } catch (e) {
                  setMsg(`Could not test Dropbox: ${String(e)}`);
                } finally {
                  setBusy(false);
                }
              }}
            >
              Test Dropbox
            </GhostButton>
          </div>
          {msg ? (
            <p className={`text-sm ${String(msg).toLowerCase().includes("connected") && !String(msg).toLowerCase().includes("not") ? "text-ok" : "text-warn"}`}>
              {msg}
            </p>
          ) : null}
          {dropboxProbe && !msg ? (
            <p className={`text-sm ${dropboxProbe.connected ? "text-ok" : "text-warn"}`}>
              {dropboxProbe.message}
            </p>
          ) : null}
        </div>
      </section>

      <section className="mt-6 grid gap-5 rounded-2xl border border-white/[0.06] bg-panel/90 p-6">
        <div>
          <h2 className="text-base font-semibold tracking-tight">Processing & naming</h2>
          <p className="mt-1 text-sm text-muted">Local staging, media tools, and output naming.</p>
        </div>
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
            <p className="text-xs font-medium text-muted">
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
                className="rounded-xl bg-panel-2 px-3.5 py-3 text-left text-sm ring-1 ring-inset ring-white/[0.06] hover:bg-white/[0.06]"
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
        <div>
          <p className="mb-1.5 text-xs font-medium text-text/70">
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
                className="rounded-lg bg-panel-2 px-2.5 py-1.5 text-xs text-text/75 ring-1 ring-inset ring-white/[0.05]"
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

function ServerChoice({
  server,
  busy,
  onOpen,
  featured = false,
}: {
  server: NetworkServer;
  busy: boolean;
  onOpen: (server: NetworkServer) => void;
  featured?: boolean;
}) {
  return (
    <button
      type="button"
      disabled={busy}
      onClick={() => onOpen(server)}
      className={`rounded-xl px-3.5 py-3 text-left text-sm ring-1 ring-inset ${
        featured
          ? "bg-gold/[0.055] ring-gold/30 hover:bg-gold/[0.08]"
          : "bg-panel-2 ring-white/[0.06] hover:bg-white/[0.06]"
      }`}
    >
      <p className="font-medium">{server.name}</p>
      <p className="mt-1 text-xs text-muted">{server.url} · open in Finder</p>
    </button>
  );
}
