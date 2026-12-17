export type Quality = "low" | "medium" | "high";

export type Settings = {
  resolution: string;
  fps: number;
  quality: Quality | string;
  saveFolder: string;
  microphone: boolean;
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
  hotkeys: {
    save15: string;
    save30: string;
    save60: string;
  };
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

export type PlaybackAudio = {
  pcmBase64: string;
  sampleRate: number;
  channels: number;
};

export type Tab = "capture" | "recordings" | "settings";
