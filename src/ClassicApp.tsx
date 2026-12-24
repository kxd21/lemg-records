import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  api,
  type Classification,
  type DetectedVolume,
  type DuplicateWarning,
  type HomeState,
  type IngestDetail,
} from "./lib/api";
import { CompleteScreen, ProcessScreen } from "./screens/Process";
import { HomeScreen, MediaDetectedScreen } from "./screens/Home";
import { ReviewScreen } from "./screens/Review";
import { SettingsScreen } from "./screens/Settings";
import { AnalysisScreen, ShowInfoScreen } from "./screens/ShowInfo";
import { ShowHealthScreen } from "./screens/ShowHealth";
import { CommandCenterScreen } from "./screens/CommandCenter";
import type { ShowHealth } from "./lib/api";

type View =
  | "home"
  | "detect"
  | "show"
  | "analyze"
  | "review"
  | "pipeline"
  | "complete"
  | "show-health"
  | "command-center"
  | "settings";

function viewForStatus(status: string, detail?: IngestDetail | null): View {
  if (status === "Needs Review" || status === "ShowInfoEntered") return "review";
  if (status === "Analyzing") return "analyze";
  if (status === "Delivered") {
    // Never show Complete when nothing actually ran (false Delivered / zero tasks).
    const n = detail?.recordings.length ?? 0;
    const done =
      n > 0 &&
      detail!.recordings.every(
        (r) => r.nas.status === "Delivered" && r.dropbox.status === "Delivered",
      );
    if (!done) {
      const anyTask = detail?.recordings.some(
        (r) => r.transcode.id != null || r.verify.id != null || r.nas.id != null || r.dropbox.id != null,
      );
      return anyTask ? "pipeline" : "review";
    }
    return "complete";
  }
  if (
    [
      "Queued",
      "Transcoding",
      "Verifying",
      "Delivering",
      "Waiting for NAS",
      "Waiting for Dropbox",
      "Waiting for source",
      "Paused",
      "Failed",
    ].includes(status)
  ) {
    return "pipeline";
  }
  return "home";
}

function messageFrom(error: unknown): string {
  return String(error).replace(/^Error:\s*/, "");
}

export default function ClassicApp({ onLeave, startAt = "home" }: { onLeave: () => void; startAt?: View }) {
  const [view, setView] = useState<View>(startAt);
  const [home, setHome] = useState<HomeState | null>(null);
  const [volume, setVolume] = useState<DetectedVolume | null>(null);
  const [inspecting, setInspecting] = useState(false);
  const [detail, setDetail] = useState<IngestDetail | null>(null);
  const [types, setTypes] = useState<Classification[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [duplicate, setDuplicate] = useState<DuplicateWarning | null>(null);
  const [selectedPrefixes, setSelectedPrefixes] = useState<string[]>([]);
  const [showHealth, setShowHealth] = useState<ShowHealth | null>(null);
  const [homeError, setHomeError] = useState<string | null>(null);

  const refreshHome = useCallback(async () => {
    try {
      const h = await api.home();
      setHome(h);
      setHomeError(null);
      return h;
    } catch (e) {
      setHomeError(`Could not refresh system status: ${messageFrom(e)}`);
      throw e;
    }
  }, []);

  const refreshIngest = useCallback(async (id: number, opts?: { open?: boolean }) => {
    const d = await api.ingest(id);
    setDetail(d);
    // Only jump to Process/Review when the user opens an ingest, or when we
    // are already on that ingest's flow. Never yank the user off Home.
    setView((current) => {
      if (opts?.open) return viewForStatus(d.ingest.status, d);
      const onIngestFlow = ["pipeline", "review", "complete", "analyze"].includes(current);
      if (!onIngestFlow) return current;
      return viewForStatus(d.ingest.status, d);
    });
    return d;
  }, []);

  const goHome = useCallback(() => {
    setError(null);
    setView("home");
    refreshHome().catch(() => undefined);
  }, [refreshHome]);

  useEffect(() => {
    refreshHome().catch(() => undefined);
    api.classifications().then(setTypes).catch((e) => {
      setError(`Could not load recording types: ${messageFrom(e)}`);
    });
    const timer = setInterval(() => {
      if (view === "home" || view === "detect") refreshHome().catch(() => undefined);
    }, 2500);
    return () => clearInterval(timer);
  }, [refreshHome, view]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen<number>("ingest-updated", (ev) => {
      if (detail && ev.payload === detail.ingest.id) {
        // Update progress data only — do not force navigation.
        refreshIngest(detail.ingest.id).catch(() => undefined);
      }
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, [detail, refreshIngest]);

  useEffect(() => {
    if (!detail) return;
    if (!["pipeline", "review", "complete"].includes(view)) return;
    const t = setInterval(() => {
      refreshIngest(detail.ingest.id).catch(() => undefined);
    }, 1500);
    return () => clearInterval(t);
  }, [detail, view, refreshIngest]);

  async function selectVolume(v: DetectedVolume) {
    setError(null);
    setVolume(v);
    setView("detect");
    setInspecting(true);
    try {
      const full = await api.inspectVolume(v.mount_path);
      setVolume(full);
      setDuplicate(full.duplicate ?? null);
    } catch (e) {
      setError(`Could not inspect this volume: ${messageFrom(e)}`);
    } finally {
      setInspecting(false);
    }
  }

  if (view === "command-center" && home) {
    return (
      <CommandCenterScreen
        home={home}
        onBack={goHome}
        onOpenIngest={(id) => {
          refreshIngest(id, { open: true }).catch((e) => {
            setHomeError(`Could not open this ingest: ${messageFrom(e)}`);
            setView("home");
          });
        }}
      />
    );
  }

  if (view === "settings") {
    return <SettingsScreen onBack={startAt === "settings" ? onLeave : goHome} />;
  }

  if (view === "detect" && volume) {
    return (
      <MediaDetectedScreen
        volume={volume}
        inspecting={inspecting}
        error={error}
        onBack={goHome}
        onStart={(prefixes) => {
          setSelectedPrefixes(prefixes);
          setView("show");
        }}
      />
    );
  }

  if (view === "show" && volume) {
    return (
      <ShowInfoScreen
        volume={volume}
        duplicate={duplicate}
        selectedSessions={(volume.sessions || []).filter((session) => selectedPrefixes.includes(session.id))}
        error={error}
        busy={busy}
        onBack={() => setView("detect")}
        onSubmit={async (payload) => {
          setBusy(true);
          setError(null);
          setView("analyze");
          try {
            const d = await api.submitShow({
              mount_path: volume.mount_path,
              selected_prefixes: selectedPrefixes,
              existing_show_id: payload.existing_show_id ?? null,
              name: payload.name,
              start_date: payload.start_date,
              end_date: payload.end_date,
              show_date: payload.start_date,
              client: payload.client,
              venue: payload.venue,
              location: payload.location,
              technician: payload.technician,
              notes: payload.notes,
              acknowledge_duplicate: payload.acknowledge_duplicate,
            });
            setDetail(d);
            setView("review");
          } catch (e) {
            const msg = String(e);
            if (msg.includes("DUPLICATE:")) {
              try {
                const json = msg.slice(msg.indexOf("DUPLICATE:") + 10);
                setDuplicate(JSON.parse(json));
              } catch {
                setDuplicate(volume.duplicate ?? null);
              }
              setError("This media appears to have already been ingested. Confirm re-ingest to continue.");
              setView("show");
            } else {
              setError(msg);
              setView("show");
            }
          } finally {
            setBusy(false);
          }
        }}
      />
    );
  }

  if (view === "analyze") {
    return <AnalysisScreen count={volume?.media_file_count} />;
  }

  if (view === "review" && detail) {
    return (
      <ReviewScreen
        detail={detail}
        types={types}
        error={error}
        busy={busy}
        onChangeType={async (id, classification, remember) => {
          setError(null);
          try {
            await api.updateClassification(id, classification, remember);
            setTypes(await api.classifications());
            await refreshIngest(detail.ingest.id);
            return true;
          } catch (e) {
            setError(`Could not update this recording: ${messageFrom(e)}`);
            return false;
          }
        }}
        onPreview={async (rec) => {
          setError(null);
          try {
            return await api.preview(rec.source_file_id, detail.ingest.id);
          } catch (e) {
            setError(`Could not create a preview: ${messageFrom(e)}`);
            return [];
          }
        }}
        onConfirm={async () => {
          setBusy(true);
          setError(null);
          try {
            const d = await api.confirmReview(detail.ingest.id, false);
            setDetail(d);
            setView("pipeline");
          } catch (e) {
            const msg = String(e);
            if (msg.includes("REFUSE:")) {
              setError(msg.replace(/^.*?REFUSE:/, ""));
            } else if (msg.includes("SPACE:")) {
              const ok = window.confirm(`${msg.replace(/^.*?SPACE:/, "")}\n\nContinue anyway?`);
              if (ok) {
                try {
                  const d = await api.confirmReview(detail.ingest.id, true);
                  setDetail(d);
                  setView("pipeline");
                } catch (overrideError) {
                  setError(`Could not start processing: ${messageFrom(overrideError)}`);
                }
              } else {
                setError(msg.replace(/^.*?SPACE:/, ""));
              }
            } else {
              setError(msg);
            }
          } finally {
            setBusy(false);
          }
        }}
      />
    );
  }

  if ((view === "pipeline" || view === "complete") && detail) {
    const actuallyDone =
      detail.recordings.length > 0 &&
      detail.recordings.every((r) => r.nas.status === "Delivered" && r.dropbox.status === "Delivered");
    if (view === "complete" || (detail.ingest.status === "Delivered" && actuallyDone)) {
      return <CompleteScreen detail={detail} onHome={goHome} />;
    }
    return (
      <ProcessScreen
        detail={detail}
        error={error}
        onPause={() => {
          setError(null);
          api.pause(detail.ingest.id)
            .then(() => refreshIngest(detail.ingest.id))
            .catch((e) => setError(`Could not pause this ingest: ${messageFrom(e)}`));
        }}
        onResume={() => {
          setError(null);
          api.resume(detail.ingest.id)
            .then(() => refreshIngest(detail.ingest.id))
            .catch((e) => setError(`Could not resume this ingest: ${messageFrom(e)}`));
        }}
        onRetry={(id) => {
          setError(null);
          api.retry(id)
            .then(() => refreshIngest(detail.ingest.id))
            .catch((e) => setError(`Could not retry this task: ${messageFrom(e)}`));
        }}
        onCancel={(id) => {
          setError(null);
          api.cancel(id)
            .then(() => refreshIngest(detail.ingest.id))
            .catch((e) => setError(`Could not cancel this recording: ${messageFrom(e)}`));
        }}
        onHome={goHome}
      />
    );
  }

  if (view === "show-health" && showHealth) {
    return <ShowHealthScreen health={showHealth} onBack={goHome} />;
  }

  if (!home) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-4 px-6 text-center">
        <p className={homeError ? "text-bad" : "text-muted"} role={homeError ? "alert" : undefined}>
          {homeError || "Starting LEMG Records…"}
        </p>
        {homeError ? (
          <button
            type="button"
            className="rounded-lg border border-line px-4 py-2 text-sm text-text hover:bg-panel-2"
            onClick={() => refreshHome().catch(() => undefined)}
          >
            Try again
          </button>
        ) : null}
        <button type="button" className="text-sm text-muted hover:text-text" onClick={onLeave}>
          ← Drop a show
        </button>
      </div>
    );
  }

  return (
    <HomeScreen
      home={home}
      onSelectVolume={selectVolume}
      onOpenIngest={(id) => {
        setHomeError(null);
        refreshIngest(id, { open: true }).catch((e) => {
          setHomeError(`Could not open this ingest: ${messageFrom(e)}`);
        });
      }}
      onOpenShow={async (id) => {
        try {
          const h = await api.showHealth(id);
          setShowHealth(h);
          setView("show-health");
        } catch (e) {
          setHomeError(`Could not open show health: ${messageFrom(e)}`);
        }
      }}
      onSettings={() => setView("settings")}
      onLeave={onLeave}
      onCommandCenter={() => setView("command-center")}
      onClearRecents={() => refreshHome()}
      error={homeError}
    />
  );
}
