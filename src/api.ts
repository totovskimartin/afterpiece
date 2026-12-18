import { clipThumbSrc } from "./games";
import { defaultHotkeys } from "./hotkeys";
import type {
  AppStatus,
  CaptureSource,
  ClipSaved,
  PlaybackAudio,
  PlaybackInfo,
  PreviewBatch,
  Recording,
  Settings,
} from "./types";

const isTauri = () =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const defaultSettings = (): Settings => ({
  resolution: "1920x1080",
  fps: 60,
  quality: "medium",
  saveFolder: "Videos/Afterpiece",
  microphone: false,
  hotkeys: defaultHotkeys(),
  startWithWindows: true,
  closeToTray: true,
  codec: "h264",
  audioSource: "game",
  separateAudioTracks: false,
});

function defaultStatus(): AppStatus {
  return {
    platform: "browser",
    captureBackend: "synthetic",
    wgcAvailable: false,
    bufferSeconds: 12.4,
    bufferMaxSeconds: 120,
    fpsActual: 30,
    capturing: true,
    microphoneActive: false,
    lastError: null,
    game: {
      name: "Counter-Strike 2",
      process: "cs2.exe",
      exePath: "C:/Steam/steamapps/common/Counter-Strike Global Offensive/cs2.exe",
      pid: 4242,
      hwnd: 0,
      source: "steam",
      color: "#f3a11a",
      isGame: true,
      steamAppId: 730,
    },
    hotkeys: defaultHotkeys(),
    recording: false,
    recordingSecs: 0,
    captureTarget: null,
  };
}

let clipSeq = 0;

const mock = {
  settings: defaultSettings(),
  status: defaultStatus(),
  recordings: seedRecordings(),
  recordingStarted: 0,
  sources: [
    {
      id: "desktop:0,0",
      kind: "desktop",
      name: "Desktop",
      detail: "1920×1080 · Primary",
      hwnd: 0,
      originX: 0,
      originY: 0,
    },
    {
      id: "window:1",
      kind: "window",
      name: "Counter-Strike 2",
      detail: "cs2.exe",
      hwnd: 1,
      originX: 0,
      originY: 0,
    },
  ] as CaptureSource[],
};

function seedRecordings(): Recording[] {
  const now = Date.now();
  const mk = (
    id: string,
    game: string,
    color: string,
    secs: number,
    agoMs: number,
    process: string,
  ): Recording => ({
    id,
    path: `Videos/Afterpiece/${id}.avi`,
    game,
    process,
    durationSecs: secs,
    createdAt: new Date(now - agoMs).toISOString(),
    resolution: "1920x1080",
    fps: 30,
    quality: "medium",
    microphone: false,
    color,
    bytes: secs * 2_400_000,
  });
  return [
    mk("cs2-1", "Counter-Strike 2", "#f3a11a", 15, 8 * 60_000, "cs2.exe"),
    mk("cs2-2", "Counter-Strike 2", "#f3a11a", 30, 22 * 60_000, "cs2.exe"),
    mk("fn-1", "Fortnite", "#9d4dff", 15, 55 * 60_000, "FortniteClient-Win64-Shipping.exe"),
    mk("val-1", "VALORANT", "#ff4655", 60, 26 * 60 * 60_000, "VALORANT-Win64-Shipping.exe"),
    mk("lol-1", "League of Legends", "#c8aa6e", 30, 27 * 60 * 60_000, "League of Legends.exe"),
    mk("er-1", "Elden Ring", "#c9a227", 15, 28 * 60 * 60_000, "eldenring.exe"),
    mk("mc-1", "Minecraft", "#62b347", 30, 50 * 60 * 60_000, "javaw.exe"),
    mk("wow-1", "World of Warcraft", "#f8b700", 60, 52 * 60 * 60_000, "Wow.exe"),
  ];
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  return tauriInvoke<T>(cmd, args);
}

export async function getStatus(): Promise<AppStatus> {
  if (!isTauri()) {
    mock.status.bufferSeconds = Math.min(60, mock.status.bufferSeconds + 0.4);
    mock.status.fpsActual = mock.settings.fps;
    mock.status.microphoneActive = mock.settings.microphone;
    mock.status.hotkeys = mock.settings.hotkeys;
    if (mock.status.recording && mock.recordingStarted) {
      mock.status.recordingSecs = Math.max(0, Math.floor((Date.now() - mock.recordingStarted) / 1000));
    }
    return structuredClone(mock.status);
  }
  return invoke<AppStatus>("get_status");
}

export async function getSettings(): Promise<Settings> {
  if (!isTauri()) return structuredClone(mock.settings);
  return invoke<Settings>("get_settings");
}

export async function saveSettings(settings: Settings): Promise<Settings> {
  if (!isTauri()) {
    mock.settings = { ...settings, hotkeys: { ...settings.hotkeys } };
    mock.status.microphoneActive = settings.microphone;
    mock.status.hotkeys = { ...settings.hotkeys };
    return structuredClone(mock.settings);
  }
  return invoke<Settings>("save_settings", { settings });
}

export async function listRecordings(): Promise<Recording[]> {
  if (!isTauri()) return structuredClone(mock.recordings);
  return invoke<Recording[]>("list_recordings");
}

export async function deleteRecordings(paths: string[]): Promise<number> {
  if (!isTauri()) {
    const chosen = new Set(paths);
    const before = mock.recordings.length;
    mock.recordings = mock.recordings.filter((clip) => !chosen.has(clip.path));
    return before - mock.recordings.length;
  }
  return invoke<number>("delete_recordings", { paths });
}

export async function desktopPreview(originX: number, originY: number): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke<string>("desktop_preview", { originX, originY });
}

export async function listCaptureSources(): Promise<CaptureSource[]> {
  if (!isTauri()) return structuredClone(mock.sources);
  return invoke<CaptureSource[]>("list_capture_sources");
}

export async function selectCaptureSource(source: CaptureSource): Promise<void> {
  if (!isTauri()) {
    mock.status.captureTarget = { ...source };
    return;
  }
  await invoke("select_capture_source", { source });
}

export async function startRecording(): Promise<void> {
  if (!isTauri()) {
    if (!mock.status.captureTarget) throw new Error("Choose a desktop or a window");
    mock.status.recording = true;
    mock.recordingStarted = Date.now();
    mock.status.recordingSecs = 0;
    return;
  }
  await invoke("start_recording");
}

export async function stopRecording(): Promise<Recording> {
  if (!isTauri()) {
    const secs = Math.max(1, mock.status.recordingSecs || 1);
    mock.status.recording = false;
    mock.status.recordingSecs = 0;
    mock.recordingStarted = 0;
    const source = mock.status.captureTarget;
    clipSeq += 1;
    const id = `clip-${Date.now()}-${clipSeq}`;
    const rec: Recording = {
      id,
      path: `Videos/Afterpiece/${id}.avi`,
      game: source?.name ?? "Desktop",
      process: source?.detail ?? "",
      durationSecs: secs,
      createdAt: new Date().toISOString(),
      resolution: mock.settings.resolution,
      fps: mock.settings.fps,
      quality: mock.settings.quality,
      microphone: mock.settings.microphone,
      color: "#7d8b9c",
      bytes: secs * 2_200_000,
    };
    mock.recordings.unshift(rec);
    return rec;
  }
  return invoke<Recording>("stop_recording");
}

export async function saveClip(seconds: number): Promise<Recording> {
  if (!isTauri()) {
    const game = mock.status.game;
    clipSeq += 1;
    const id = `clip-${Date.now()}-${clipSeq}`;
    const rec: Recording = {
      id,
      path: `Videos/Afterpiece/${id}.avi`,
      game: game?.name ?? "Desktop",
      process: game?.process ?? "",
      durationSecs: seconds,
      createdAt: new Date().toISOString(),
      resolution: mock.settings.resolution,
      fps: mock.settings.fps,
      quality: mock.settings.quality,
      microphone: mock.settings.microphone,
      color: game?.color ?? "#7cff6b",
      bytes: seconds * 2_200_000,
    };
    mock.recordings.unshift(rec);
    return rec;
  }
  return invoke<Recording>("save_clip", { seconds });
}

export async function pickSaveFolder(current?: string): Promise<string | null> {
  if (!isTauri()) return mock.settings.saveFolder;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Choose video library",
    defaultPath: current || undefined,
  });
  if (typeof selected === "string") return selected;
  return null;
}

export async function openPlayback(path: string, clip?: Recording): Promise<PlaybackInfo> {
  if (!isTauri()) {
    const fps = clip?.fps || 30;
    const duration = Math.max(1, clip?.durationSecs || 15);
    return {
      path,
      fps,
      width: 1920,
      height: 1080,
      frameCount: duration * fps,
      durationSecs: duration,
      hasAudio: Boolean(clip?.microphone),
      sampleRate: 44100,
      channels: 1,
      poster: clipThumbSrc(clip?.game, clip?.process, clip?.thumbnailJpegBase64),
    };
  }
  return invoke<PlaybackInfo>("open_playback", { path });
}

export async function playbackFrames(start: number, count: number): Promise<string[]> {
  if (!isTauri()) return [];
  return invoke<string[]>("playback_frames", { start, count });
}

export async function playbackAudio(): Promise<PlaybackAudio | null> {
  if (!isTauri()) return null;
  return invoke<PlaybackAudio | null>("playback_audio");
}

export async function previewFrames(
  path: string,
  start: number,
  count: number,
): Promise<PreviewBatch> {
  if (!isTauri()) {
    return { durationSecs: 0, frameCount: 0, start, frames: [] };
  }
  return invoke<PreviewBatch>("preview_frames", { path, start, count });
}

export async function clipFrames(path: string, count: number, durationMs: number): Promise<string[]> {
  if (!isTauri()) return [];
  return invoke<string[]>("clip_frames", { path, count, durationMs });
}

export async function trimClip(path: string, startMs: number, endMs: number): Promise<Recording> {
  if (!isTauri()) {
    return {
      ...mock.recordings[0],
      id: `trim-${Date.now()}`,
      path,
      durationSecs: Math.max(1, Math.round((endMs - startMs) / 1000)),
      createdAt: new Date().toISOString(),
    };
  }
  return invoke<Recording>("trim_clip", { path, startMs, endMs });
}

export async function closePlayback(): Promise<void> {
  if (!isTauri()) return;
  await invoke("close_playback");
}

export async function openPath(path: string): Promise<boolean> {
  if (!isTauri()) return false;
  await invoke("open_path", { path });
  return true;
}

export async function showInFolder(path: string): Promise<boolean> {
  if (!isTauri()) return false;
  await invoke("show_in_folder", { path });
  return true;
}

export async function openSaveFolder(): Promise<boolean> {
  if (!isTauri()) return false;
  await invoke("open_save_folder");
  return true;
}

export async function listenClipSaved(
  handler: (payload: ClipSaved) => void,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;
  const { listen } = await import("@tauri-apps/api/event");
  const un = await listen<ClipSaved>("clip-saved", (event) => handler(event.payload));
  return () => {
    un();
  };
}
