import { useCallback, useEffect, useRef, useState } from "react";
import {
  getSettings,
  getStatus,
  listenClipSaved,
  deleteRecordings,
  listRecordings,
  openSaveFolder,
  pickSaveFolder,
  saveClip,
  saveSettings,
} from "./api";
import { CaptureView } from "./components/CaptureView";
import { ClipPlayer } from "./components/ClipPlayer";
import { RecordingsView } from "./components/RecordingsView";
import { SettingsView } from "./components/SettingsView";
import { Sidebar } from "./components/Sidebar";
import { defaultHotkeys, eventToAccelerator, formatClipLength, sameHotkey } from "./hotkeys";
import type { AppStatus, Recording, Settings, Tab } from "./types";
import "./App.css";

const fallbackStatus = (): AppStatus => ({
  platform: "unknown",
  captureBackend: "synthetic",
  wgcAvailable: false,
  bufferSeconds: 0,
  bufferMaxSeconds: 120,
  fpsActual: 0,
  capturing: false,
  microphoneActive: false,
  hotkeys: defaultHotkeys(),
  recording: false,
  recordingSecs: 0,
  captureTarget: null,
});

const fallbackSettings = (): Settings => ({
  resolution: "1920x1080",
  fps: 60,
  quality: "medium",
  saveFolder: "",
  microphone: false,
  hotkeys: defaultHotkeys(),
  startWithWindows: true,
  closeToTray: true,
  codec: "h264",
  audioSource: "game",
  separateAudioTracks: false,
});

type Toast = {
  message: string;
  action?: { label: string; onClick: () => void };
};

export default function App() {
  const [tab, setTab] = useState<Tab>("recordings");
  const [status, setStatus] = useState<AppStatus>(fallbackStatus);
  const [settings, setSettings] = useState<Settings>(fallbackSettings);
  const [recordings, setRecordings] = useState<Recording[]>([]);
  const [toast, setToast] = useState<Toast | null>(null);
  const [playing, setPlaying] = useState<Recording | null>(null);
  const busyRef = useRef(false);

  const refreshRecordings = useCallback(async () => {
    try {
      setRecordings(await listRecordings());
    } catch {
      /* empty library is fine */
    }
  }, []);

  useEffect(() => {
    void getSettings().then(setSettings);
    void refreshRecordings();
    const poll = window.setInterval(() => {
      void getStatus().then(setStatus);
    }, 400);
    void getStatus().then(setStatus);
    return () => window.clearInterval(poll);
  }, [refreshRecordings]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listenClipSaved((payload) => {
      setToast({
        message: `Saved ${formatClipLength(payload.recording.durationSecs)} · ${payload.recording.game}`,
        action: {
          label: "Play",
          onClick: () => {
            setTab("recordings");
            setPlaying(payload.recording);
          },
        },
      });
      void refreshRecordings();
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, [refreshRecordings]);

  useEffect(() => {
    if (!toast) return;
    const t = window.setTimeout(() => setToast(null), 3600);
    return () => window.clearTimeout(t);
  }, [toast]);

  const onSave = useCallback(
    async (seconds: number) => {
      if (busyRef.current) return;
      busyRef.current = true;
      try {
        const rec = await saveClip(seconds);
        setToast({
          message: `Saved ${formatClipLength(rec.durationSecs)} · ${rec.game}`,
          action: {
            label: "Play",
            onClick: () => {
              setTab("recordings");
              setPlaying(rec);
            },
          },
        });
        await refreshRecordings();
      } catch (err) {
        setToast({ message: err instanceof Error ? err.message : String(err) });
      } finally {
        window.setTimeout(() => {
          busyRef.current = false;
        }, 500);
      }
    },
    [refreshRecordings],
  );

  useEffect(() => {
    const tauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
    if (tauri) return;
    const onKey = (event: KeyboardEvent) => {
      const accel = eventToAccelerator(event);
      if (!accel) return;
      const hit = sameHotkey(accel, settings.hotkeys.save)
        ? settings.hotkeys.seconds
        : sameHotkey(accel, settings.hotkeys.saveAgain)
          ? settings.hotkeys.againSeconds
          : null;
      if (hit === null) return;
      event.preventDefault();
      void onSave(hit);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onSave, settings.hotkeys]);

  const onSettings = async (next: Settings) => {
    const previous = settings;
    setSettings(next);
    try {
      const saved = await saveSettings(next);
      setSettings(saved);
      setStatus((current) => ({ ...current, hotkeys: saved.hotkeys }));
      if (saved.saveFolder !== previous.saveFolder) await refreshRecordings();
    } catch (err) {
      setSettings(previous);
      setToast({ message: err instanceof Error ? err.message : String(err) });
    }
  };

  const onDelete = async (paths: string[]) => {
    try {
      const count = await deleteRecordings(paths);
      if (playing && paths.includes(playing.path)) setPlaying(null);
      setToast({
        message: count === 1 ? "Moved 1 clip to the Recycle Bin" : `Moved ${count} clips to the Recycle Bin`,
      });
    } catch (err) {
      setToast({ message: err instanceof Error ? err.message : String(err) });
      throw err;
    } finally {
      await refreshRecordings();
    }
  };

  const onBrowse = async () => {
    const folder = await pickSaveFolder(settings.saveFolder);
    if (folder) await onSettings({ ...settings, saveFolder: folder });
  };

  const onOpenFolder = async () => {
    const opened = await openSaveFolder();
    if (!opened) {
      setToast({ message: "On Windows this opens the save folder in Explorer." });
    }
  };

  return (
    <div className="shell">
      <Sidebar
        tab={tab}
        onTab={setTab}
        clipCount={recordings.length}
      />
      <main>
        {tab === "capture" ? (
          <CaptureView
            status={status}
            settings={settings}
            onStatus={setStatus}
            onError={(message) => setToast({ message })}
          />
        ) : null}
        {tab === "recordings" ? (
          <RecordingsView
            recordings={recordings}
            onPlay={setPlaying}
            onOpenFolder={() => void onOpenFolder()}
            onDelete={onDelete}
            hotkeys={settings.hotkeys}
          />
        ) : null}
        {tab === "settings" ? (
          <SettingsView
            settings={settings}
            clipCount={recordings.length}
            onChange={(s) => void onSettings(s)}
            onBrowse={() => void onBrowse()}
            onOpen={() => void onOpenFolder()}
          />
        ) : null}
      </main>
      {playing ? (
        <ClipPlayer
          clip={playing}
          onClose={() => setPlaying(null)}
          onTrimmed={(clip) => {
            setPlaying(null);
            setTab("recordings");
            void refreshRecordings();
            setToast({ message: `Saved ${formatClipLength(clip.durationSecs)} · ${clip.game}` });
          }}
        />
      ) : null}
      {toast ? (
        <div className="toast" role="status">
          <span className="toast-mark" aria-hidden="true" />
          <span>{toast.message}</span>
          {toast.action ? (
            <button type="button" className="toast-action" onClick={toast.action.onClick}>
              {toast.action.label}
            </button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
