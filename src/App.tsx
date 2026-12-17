import { useCallback, useEffect, useRef, useState } from "react";
import {
  getSettings,
  getStatus,
  listenClipSaved,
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
import type { AppStatus, Recording, Settings, Tab } from "./types";
import "./App.css";

const fallbackStatus = (): AppStatus => ({
  platform: "unknown",
  captureBackend: "synthetic",
  wgcAvailable: false,
  bufferSeconds: 0,
  bufferMaxSeconds: 60,
  fpsActual: 0,
  capturing: false,
  microphoneActive: false,
  hotkeys: { save15: "F8", save30: "F9", save60: "F10" },
});

const fallbackSettings = (): Settings => ({
  resolution: "1920x1080",
  fps: 30,
  quality: "medium",
  saveFolder: "",
  microphone: false,
});

type Toast = {
  message: string;
  action?: { label: string; onClick: () => void };
};

export default function App() {
  const [tab, setTab] = useState<Tab>("capture");
  const [status, setStatus] = useState<AppStatus>(fallbackStatus);
  const [settings, setSettings] = useState<Settings>(fallbackSettings);
  const [recordings, setRecordings] = useState<Recording[]>([]);
  const [busy, setBusy] = useState(false);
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
        message: `Saved ${payload.recording.durationSecs}s · ${payload.recording.game}`,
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
    async (seconds: 15 | 30 | 60) => {
      if (busyRef.current) return;
      busyRef.current = true;
      setBusy(true);
      try {
        const rec = await saveClip(seconds);
        setToast({
          message: `Saved ${rec.durationSecs}s · ${rec.game}`,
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
          setBusy(false);
        }, 500);
      }
    },
    [refreshRecordings],
  );

  useEffect(() => {
    const tauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
    if (tauri) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.repeat || event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.key === "F8") {
        event.preventDefault();
        void onSave(15);
      } else if (event.key === "F9") {
        event.preventDefault();
        void onSave(30);
      } else if (event.key === "F10") {
        event.preventDefault();
        void onSave(60);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onSave]);

  const onSettings = async (next: Settings) => {
    setSettings(next);
    try {
      setSettings(await saveSettings(next));
    } catch (err) {
      setToast({ message: err instanceof Error ? err.message : String(err) });
    }
  };

  const onBrowse = async () => {
    const folder = await pickSaveFolder();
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
      <Sidebar tab={tab} onTab={setTab} clipCount={recordings.length} />
      <main>
        {tab === "capture" ? (
          <CaptureView
            status={status}
            settings={settings}
            busy={busy}
            latest={recordings[0] ?? null}
            onSave={onSave}
            onOpenLatest={() => {
              if (recordings[0]) setPlaying(recordings[0]);
              else setTab("recordings");
            }}
          />
        ) : null}
        {tab === "recordings" ? (
          <RecordingsView
            recordings={recordings}
            onPlay={setPlaying}
            onOpenFolder={() => void onOpenFolder()}
          />
        ) : null}
        {tab === "settings" ? (
          <SettingsView settings={settings} onChange={(s) => void onSettings(s)} onBrowse={() => void onBrowse()} />
        ) : null}
      </main>
      {playing ? <ClipPlayer clip={playing} onClose={() => setPlaying(null)} /> : null}
      {toast ? (
        <div className="toast" role="status">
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
