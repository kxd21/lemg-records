import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import ClassicApp from "../ClassicApp";
import { GhostButton, PrimaryButton, ProgressBar } from "../components/ui";
import { desk, plain, type Drive, type Job, type Me, type ScanState } from "./desk";
import { HomeScreen } from "./HomeScreen";
import { PlanScreen } from "./PlanScreen";
import { UploadScreen } from "./UploadScreen";

type View = { at: "home" } | { at: "looking" } | { at: "plan" } | { at: "job"; id: string } | { at: "classic"; settings: boolean };

export default function ShowApp() {
  const [view, setView] = useState<View>({ at: "home" });
  const [me, setMe] = useState<Me | null>(null);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [drives, setDrives] = useState<Drive[]>([]);
  const [over, setOver] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const at = useRef(view.at);
  at.current = view.at;

  const refreshMe = useCallback(() => desk.me().then(setMe).catch((e) => setError(plain(e))), []);
  const refreshJobs = useCallback(() => desk.jobs().then(setJobs).catch((e) => setError(plain(e))), []);

  useEffect(() => {
    refreshMe();
  }, [refreshMe]);

  const offline = !!me?.offline;
  useEffect(() => {
    if (!offline) return;
    const t = setInterval(refreshMe, 10000);
    return () => clearInterval(t);
  }, [offline, refreshMe]);

  const busy = jobs.some((j) => j.state === "uploading" || j.state === "checking");
  useEffect(() => {
    if (view.at === "classic") return;
    const look = () => {
      refreshJobs();
      if (at.current === "home") desk.drives().then(setDrives).catch(() => undefined);
    };
    look();
    const t = setInterval(look, busy ? 1000 : 3000);
    return () => clearInterval(t);
  }, [view.at, busy, refreshJobs]);

  const take = useCallback(async (paths: string[]) => {
    if (paths.length === 0) return;
    setError(null);
    setView({ at: "looking" });
    try {
      const found = await desk.scan(paths);
      if (found.videos === 0) {
        setError(
          found.unreadable.length > 0
            ? "Your Mac didn't let the app look inside. Open System Settings, then Privacy & Security, then Files and Folders, turn on LEMG Records, and drop it again."
            : "There are no video recordings in what you dropped.",
        );
        setView({ at: "home" });
      } else {
        setView({ at: "plan" });
      }
    } catch (e) {
      const why = plain(e);
      if (why !== "stopped") setError(why);
      setView({ at: "home" });
    }
  }, []);

  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (at.current !== "home") return;
        if (payload.type === "enter" || payload.type === "over") setOver(true);
        else setOver(false);
        if (payload.type === "drop") void take(payload.paths);
      })
      .then((f) => (gone ? f() : (stop = f)));
    return () => {
      gone = true;
      stop?.();
    };
  }, [take]);

  const home = () => {
    setView({ at: "home" });
    refreshJobs();
  };

  if (view.at === "classic") {
    return (
      <ClassicApp
        startAt={view.settings ? "settings" : "home"}
        onLeave={() => {
          home();
          refreshMe();
        }}
      />
    );
  }
  if (view.at === "looking") return <Looking />;
  if (view.at === "plan") {
    return (
      <PlanScreen
        me={me}
        onMe={setMe}
        onCancel={home}
        onStarted={(id) => {
          refreshJobs();
          setView({ at: "job", id });
        }}
      />
    );
  }
  const job = view.at === "job" ? jobs.find((j) => j.id === view.id) : undefined;
  if (view.at === "job" && job) {
    return <UploadScreen job={job} me={me} onMe={setMe} onHome={home} refresh={refreshJobs} />;
  }
  return (
    <HomeScreen
      me={me}
      onMe={setMe}
      jobs={jobs}
      drives={drives}
      over={over}
      error={error}
      onDrive={(d) => take([d.path])}
      onOpen={(id) => {
        setError(null);
        setView({ at: "job", id });
      }}
      onForget={(id) =>
        desk
          .forget(id)
          .then(refreshJobs)
          .catch((e) => setError(plain(e)))
      }
      onClassic={(settings) => setView({ at: "classic", settings })}
    />
  );
}

function Looking() {
  const [s, setS] = useState<ScanState | null>(null);
  const [stopping, setStopping] = useState(false);
  useEffect(() => {
    const t = setInterval(() => desk.scanState().then(setS).catch(() => undefined), 400);
    return () => clearInterval(t);
  }, []);
  return (
    <div className="mx-auto flex h-full max-w-md flex-col items-center justify-center gap-5 px-6 text-center">
      <h1 className="text-xl font-semibold tracking-tight">Looking through the show</h1>
      <div className="w-full">
        <ProgressBar value={s && s.total > 0 ? (s.done / s.total) * 100 : 4} />
      </div>
      <p className="text-sm text-muted" role="status">
        {s?.doing || "Finding recordings"}
        {s && s.total > 0 ? `, ${s.done} of ${s.total}` : s?.done ? `, ${s.done} so far` : ""}
      </p>
      <p className="text-xs text-muted">I only read the drive. Nothing on it changes.</p>
      <GhostButton
        disabled={stopping}
        onClick={() => {
          setStopping(true);
          void desk.scanStop();
        }}
      >
        {stopping ? "Stopping…" : "Cancel"}
      </GhostButton>
    </div>
  );
}

/** The one thing a coworker does before their first show. */
export function ConnectDropbox({ me, onMe, onSettings, again }: { me: Me; onMe: (m: Me) => void; onSettings?: () => void; again?: boolean }) {
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!me.app_ready) {
    return (
      <div className="rounded-2xl border border-warn/25 bg-warn/[0.06] p-5">
        <p className="font-semibold">This copy isn't linked to LEMG's Dropbox app yet</p>
        <p className="mt-1.5 text-sm text-text/70">
          One person does this once for everybody, by adding the Dropbox app key in Settings. If that isn't you, ask whoever sent you the app.
        </p>
        {onSettings ? (
          <div className="mt-4">
            <GhostButton onClick={onSettings}>Open Settings</GhostButton>
          </div>
        ) : null}
      </div>
    );
  }
  return (
    <div className="rounded-2xl border border-gold/25 bg-gold/[0.06] p-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="min-w-0 flex-1 basis-72">
          <p className="font-semibold">{waiting ? "Finish in your browser" : again ? "Connect Dropbox again" : "Connect Dropbox"}</p>
          <p className="mt-1.5 text-sm text-text/70">
            {waiting
              ? "Sign in with your LEMG account and press Allow. This page moves on by itself."
              : again
                ? "Do this after a permission or sign-in problem is fixed. Your uploads carry on from where they were."
                : "Your browser opens Dropbox. Sign in with your LEMG account and press Allow. You do this once on each Mac."}
          </p>
        </div>
        {waiting ? (
          <GhostButton onClick={() => void desk.connectStop()}>Cancel</GhostButton>
        ) : (
          <PrimaryButton
            onClick={async () => {
              setWaiting(true);
              setError(null);
              try {
                onMe(await desk.connect());
              } catch (e) {
                setError(plain(e));
              } finally {
                setWaiting(false);
              }
            }}
          >
            Connect Dropbox
          </PrimaryButton>
        )}
      </div>
      {error || me.problem ? (
        <p className="mt-3 text-sm text-warn" role="alert">
          {error || me.problem}
        </p>
      ) : null}
    </div>
  );
}
