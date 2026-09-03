import { useEffect, useState } from "react";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { PrimaryButton, GhostButton } from "./ui";

type UpdateState =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "available"; version: string; notes: string }
  | { kind: "downloading"; percent: number }
  | { kind: "ready"; version: string }
  | { kind: "error"; message: string }
  | { kind: "current" };

export function UpdateBanner({ compact = false }: { compact?: boolean }) {
  const [state, setState] = useState<UpdateState>({ kind: "idle" });

  async function checkForUpdate() {
    setState({ kind: "checking" });
    try {
      const update = await check();
      if (!update) {
        setState({ kind: "current" });
        return;
      }
      setState({
        kind: "available",
        version: update.version,
        notes: update.body || "",
      });
    } catch (e) {
      const msg = String(e);
      // 404 / no release yet — make that obvious instead of silent
      if (msg.includes("404") || msg.toLowerCase().includes("not found")) {
        setState({
          kind: "error",
          message: "No update feed published yet. Run publish-update.sh to release one.",
        });
      } else {
        setState({ kind: "error", message: msg });
      }
    }
  }

  async function downloadAndInstall() {
    setState({ kind: "downloading", percent: 0 });
    try {
      const update = await check();
      if (!update) {
        setState({ kind: "current" });
        return;
      }
      let downloaded = 0;
      let total = 0;
      await update.downloadAndInstall((event) => {
        if (event.event === "Started") {
          total = (event.data as { contentLength?: number }).contentLength || 0;
        } else if (event.event === "Progress") {
          downloaded += (event.data as { chunkLength?: number }).chunkLength || 0;
          const pct = total > 0 ? Math.round((downloaded / total) * 100) : 0;
          setState({ kind: "downloading", percent: pct });
        } else if (event.event === "Finished") {
          setState({ kind: "ready", version: update.version });
        }
      });
      setState({ kind: "ready", version: update.version });
    } catch (e) {
      setState({ kind: "error", message: String(e) });
    }
  }

  useEffect(() => {
    const timer = setTimeout(() => checkForUpdate(), 1500);
    return () => clearTimeout(timer);
  }, []);

  if (state.kind === "idle") return null;

  if (state.kind === "checking") {
    if (compact) return null;
    return (
      <div className="rounded-xl bg-panel px-4 py-2.5 text-sm text-muted ring-1 ring-inset ring-white/[0.06]">
        Checking for updates…
      </div>
    );
  }

  if (state.kind === "current") {
    if (compact) return null;
    return (
      <div className="flex items-center justify-between rounded-xl bg-panel px-4 py-2.5 text-sm ring-1 ring-inset ring-white/[0.06]">
        <span className="text-muted">You're on the latest version.</span>
        <GhostButton size="sm" onClick={checkForUpdate}>
          Check again
        </GhostButton>
      </div>
    );
  }

  if (state.kind === "error") {
    return (
      <div className="flex items-center justify-between gap-3 rounded-xl bg-panel px-4 py-2.5 text-sm ring-1 ring-inset ring-white/[0.06]">
        <span className="text-muted">{state.message}</span>
        <GhostButton size="sm" onClick={checkForUpdate}>
          Retry
        </GhostButton>
      </div>
    );
  }

  if (state.kind === "available") {
    return (
      <div className="flex items-center justify-between gap-3 rounded-xl bg-gold/10 px-4 py-3 text-sm ring-1 ring-inset ring-gold/20">
        <div>
          <span className="font-medium text-gold">Update available: v{state.version}</span>
          {state.notes ? <p className="mt-0.5 text-xs text-muted">{state.notes}</p> : null}
        </div>
        <PrimaryButton size="sm" onClick={downloadAndInstall}>
          Install update
        </PrimaryButton>
      </div>
    );
  }

  if (state.kind === "downloading") {
    return (
      <div className="rounded-xl bg-gold/10 px-4 py-3 text-sm ring-1 ring-inset ring-gold/20">
        <div className="flex items-center justify-between">
          <span className="font-medium text-gold">Downloading update…</span>
          <span className="text-muted">{state.percent}%</span>
        </div>
        <div className="mt-2 h-1 w-full overflow-hidden rounded-full bg-white/10">
          <div className="h-full bg-gold transition-all" style={{ width: `${state.percent}%` }} />
        </div>
      </div>
    );
  }

  if (state.kind === "ready") {
    return (
      <div className="flex items-center justify-between gap-3 rounded-xl bg-ok/10 px-4 py-3 text-sm ring-1 ring-inset ring-ok/20">
        <span className="font-medium text-ok">v{state.version} installed. Restart to apply.</span>
        <PrimaryButton size="sm" onClick={() => relaunch()}>
          Restart now
        </PrimaryButton>
      </div>
    );
  }

  return null;
}
