import { clipThumbSrc } from "./games";
import type { AppStatus, ClipSaved, PlaybackAudio, PlaybackInfo, Recording, Settings } from "./types";

const isTauri = () =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const defaultSettings = (): Settings => ({
  resolution: "1920x1080",
  fps: 30,
  quality: "medium",
  saveFolder: "Videos/Game Capture",
  microphone: false,
});

function defaultStatus(): AppStatus {
  return {
    platform: "browser",
    captureBackend: "synthetic",
    wgcAvailable: false,
    bufferSeconds: 12.4,
    bufferMaxSeconds: 60,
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
    hotkeys: { save15: "F8", save30: "F9", save60: "F10" },
  };
}

let clipSeq = 0;

const mock = {
  settings: defaultSettings(),
  status: defaultStatus(),
  recordings: seedRecordings(),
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
    path: `Videos/Game Capture/${id}.avi`,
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
    mock.settings = { ...settings };
    mock.status.microphoneActive = settings.microphone;
    return structuredClone(mock.settings);
  }
  return invoke<Settings>("save_settings", { settings });
}

export async function listRecordings(): Promise<Recording[]> {
  if (!isTauri()) return structuredClone(mock.recordings);
  return invoke<Recording[]>("list_recordings");
}

export async function saveClip(seconds: number): Promise<Recording> {
  if (!isTauri()) {
    const game = mock.status.game;
    clipSeq += 1;
    const id = `clip-${Date.now()}-${clipSeq}`;
    const rec: Recording = {
      id,
      path: `Videos/Game Capture/${id}.avi`,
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

export async function pickSaveFolder(): Promise<string | null> {
  if (!isTauri()) return mock.settings.saveFolder;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({ directory: true, multiple: false });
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

export async function closePlayback(): Promise<void> {
  if (!isTauri()) return;
  await invoke("close_playback");
}

export async function openPath(path: string): Promise<boolean> {
  if (!isTauri()) return false;
  await invoke("open_path", { path });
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
