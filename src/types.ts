import type { Hotkeys } from "./hotkeys";

export type Quality = "low" | "medium" | "high";

export type { Hotkeys };

export type Settings = {
  resolution: string;
  fps: number;
  quality: Quality | string;
  saveFolder: string;
  microphone: boolean;
  hotkeys: Hotkeys;
  startWithWindows: boolean;
  closeToTray: boolean;
  /** "h264" plays everywhere; "hevc" makes smaller files. */
  codec: "h264" | "hevc" | string;
  /** "game": only the game's sound. "system": everything the PC plays. */
  audioSource: "game" | "system" | string;
  /** Also save the game and the microphone on tracks of their own. */
  separateAudioTracks: boolean;
};

export type GameInfo = {
  name: string;
  process: string;
  exePath: string;
  pid: number;
  hwnd: number;
  source: string;
  color: string;
  iconPngBase64?: string | null;
  isGame: boolean;
  steamAppId?: number | null;
};

export type CaptureSource = {
  id: string;
  kind: "desktop" | "window" | string;
  name: string;
  detail: string;
  hwnd: number;
  originX: number;
  originY: number;
  iconPngBase64?: string | null;
};

export type AppStatus = {
  platform: string;
  captureBackend: string;
  wgcAvailable: boolean;
  bufferSeconds: number;
  bufferMaxSeconds: number;
  fpsActual: number;
  capturing: boolean;
  microphoneActive: boolean;
  lastError?: string | null;
  game?: GameInfo | null;
  hotkeys: Hotkeys;
  recording: boolean;
  recordingSecs: number;
  captureTarget?: CaptureSource | null;
};

export type Recording = {
  id: string;
  path: string;
  game: string;
  process: string;
  durationSecs: number;
  createdAt: string;
  resolution: string;
  fps: number;
  quality: string;
  microphone: boolean;
  color: string;
  iconPngBase64?: string | null;
  bytes: number;
  thumbnailPath?: string | null;
  thumbnailJpegBase64?: string | null;
  steamAppId?: number | null;
};

export type ClipSaved = {
  recording: Recording;
  requestedSecs: number;
  via: string;
};

export type PlaybackInfo = {
  path: string;
  fps: number;
  width: number;
  height: number;
  frameCount: number;
  durationSecs: number;
  hasAudio: boolean;
  sampleRate: number;
  channels: number;
  poster?: string | null;
};

export type PreviewBatch = {
  durationSecs: number;
  frameCount: number;
  start: number;
  frames: string[];
};

export type PlaybackAudio = {
  pcmBase64: string;
  sampleRate: number;
  channels: number;
};

export type Tab = "capture" | "recordings" | "settings";
