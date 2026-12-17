import { useCallback, useEffect, useRef, useState } from "react";
import { closePlayback, openPlayback, playbackAudio, playbackFrames } from "../api";
import { clipThumbSrc } from "../games";
import type { PlaybackInfo, Recording } from "../types";
import { GameIcon } from "./GameIcon";

type Props = {
  clip: Recording;
  onClose: () => void;
};

export function ClipPlayer({ clip, onClose }: Props) {
  const [info, setInfo] = useState<PlaybackInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [frame, setFrame] = useState(0);
  const [src, setSrc] = useState<string | null>(
    clipThumbSrc(clip.game, clip.process, clip.thumbnailJpegBase64),
  );
  const frames = useRef(new Map<number, string>());
  const infoRef = useRef<PlaybackInfo | null>(null);
  const playingRef = useRef(true);
  const frameRef = useRef(0);
  const originRef = useRef(0);
  const audioCtx = useRef<AudioContext | null>(null);
  const audioBuf = useRef<AudioBuffer | null>(null);
  const audioSrc = useRef<AudioBufferSourceNode | null>(null);

  const showFrame = useCallback((index: number) => {
    frameRef.current = index;
    setFrame(index);
    const url = frames.current.get(index);
    if (url) setSrc(url);
  }, []);

  const loadRange = useCallback(async (start: number, count: number) => {
    const batch = await playbackFrames(start, count);
    batch.forEach((b64, i) => {
      frames.current.set(start + i, `data:image/jpeg;base64,${b64}`);
    });
  }, []);

  useEffect(() => {
    let cancelled = false;
    playingRef.current = true;
    void (async () => {
      try {
        const meta = await openPlayback(clip.path, clip);
        if (cancelled) return;
        infoRef.current = meta;
        setInfo(meta);
        if (meta.poster) setSrc(meta.poster);
        await loadRange(0, Math.min(48, meta.frameCount));
        if (cancelled) return;
        const first = frames.current.get(0);
        if (first) setSrc(first);
        if (meta.hasAudio) {
          const packed = await playbackAudio();
          if (packed && !cancelled) {
            audioCtx.current ??= new AudioContext();
            audioBuf.current = decodePcm(
              audioCtx.current,
              packed.pcmBase64,
              packed.sampleRate,
              packed.channels,
            );
          }
        }
      } catch (err) {
        if (!cancelled) setError(err instanceof Error ? err.message : String(err));
      }
    })();
    return () => {
      cancelled = true;
      stopAudio(audioSrc, audioCtx);
      void closePlayback();
    };
  }, [clip.path, clip, loadRange]);

  useEffect(() => {
    playingRef.current = playing;
    const meta = infoRef.current;
    if (!meta || !playing) {
      stopAudio(audioSrc, audioCtx);
      return;
    }
    startAudio(audioCtx, audioBuf, audioSrc, frameRef.current / Math.max(1, meta.fps));
    let raf = 0;
    originRef.current = performance.now() - (frameRef.current / Math.max(1, meta.fps)) * 1000;
    const tick = (now: number) => {
      if (!playingRef.current) return;
      const idx = Math.min(
        meta.frameCount - 1,
        Math.max(0, Math.floor(((now - originRef.current) / 1000) * meta.fps)),
      );
      showFrame(idx);
      if (idx % 16 === 0) {
        void loadRange(idx, 40);
      }
      if (idx >= meta.frameCount - 1) {
        setPlaying(false);
        return;
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [playing, info, loadRange, showFrame]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      } else if (event.key === " " || event.key === "k") {
        event.preventDefault();
        setPlaying((p) => !p);
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        seek(frameRef.current + Math.max(1, Math.round((infoRef.current?.fps ?? 30) * 2)));
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        seek(frameRef.current - Math.max(1, Math.round((infoRef.current?.fps ?? 30) * 2)));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const seek = (index: number) => {
    const meta = infoRef.current;
    if (!meta) return;
    const next = Math.max(0, Math.min(meta.frameCount - 1, index));
    showFrame(next);
    originRef.current = performance.now() - (next / Math.max(1, meta.fps)) * 1000;
    void loadRange(next, 40);
    if (playingRef.current) {
      stopAudio(audioSrc, audioCtx);
      startAudio(audioCtx, audioBuf, audioSrc, next / Math.max(1, meta.fps));
    }
  };

  const duration = info?.durationSecs ?? clip.durationSecs;
  const fps = info?.fps ?? clip.fps ?? 30;
  const current = frame / Math.max(1, fps);

  return (
    <div className="player-overlay" role="dialog" aria-modal="true" aria-label="Clip player">
      <button type="button" className="player-backdrop" aria-label="Close player" onClick={onClose} />
      <div className="player">
        <header className="player-head">
          <GameIcon
            name={clip.game}
            process={clip.process}
            color={clip.color}
            iconPngBase64={clip.iconPngBase64}
            size={28}
          />
          <div className="player-title">
            <strong>{clip.game}</strong>
            <span>
              {clip.resolution || (info ? `${info.width}×${info.height}` : "")}
              {clip.fps ? ` · ${clip.fps} fps` : ""}
              {clip.microphone ? " · mic" : ""}
            </span>
          </div>
          <button type="button" className="ghost" onClick={onClose}>
            Close
          </button>
        </header>
        <div className="player-stage">
          {src ? <img src={src} alt="" /> : <div className="clip-thumb-fallback" />}
          {error ? <p className="player-error">{error}</p> : null}
          {!playing && !error ? (
            <button type="button" className="player-big-play" onClick={() => setPlaying(true)} aria-label="Play">
              <svg width="28" height="28" viewBox="0 0 14 14" fill="currentColor">
                <path d="M4 2.6v8.8L12 7 4 2.6Z" />
              </svg>
            </button>
          ) : null}
        </div>
        <div className="player-bar">
          <button
            type="button"
            className="player-toggle"
            onClick={() => setPlaying((p) => !p)}
            aria-label={playing ? "Pause" : "Play"}
          >
            {playing ? "Pause" : "Play"}
          </button>
          <span className="player-time">{formatClock(current)}</span>
          <input
            className="player-scrub"
            type="range"
            min={0}
            max={Math.max(0, (info?.frameCount ?? 1) - 1)}
            value={frame}
            onChange={(e) => seek(Number(e.target.value))}
            aria-label="Seek"
          />
          <span className="player-time">{formatClock(duration)}</span>
        </div>
      </div>
    </div>
  );
}

function formatClock(seconds: number) {
  const s = Math.max(0, seconds);
  const m = Math.floor(s / 60);
  const r = Math.floor(s % 60);
  return `${m}:${r.toString().padStart(2, "0")}`;
}

function decodePcm(ctx: AudioContext, b64: string, sampleRate: number, channels: number) {
  const raw = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  const view = new DataView(raw.buffer, raw.byteOffset, raw.byteLength);
  const samples = new Int16Array(Math.floor(raw.byteLength / 2));
  for (let i = 0; i < samples.length; i++) {
    samples[i] = view.getInt16(i * 2, true);
  }
  const ch = Math.max(1, channels);
  const frames = Math.floor(samples.length / ch);
  const buffer = ctx.createBuffer(ch, frames, sampleRate);
  for (let c = 0; c < ch; c++) {
    const lane = buffer.getChannelData(c);
    for (let i = 0; i < frames; i++) {
      lane[i] = samples[i * ch + c] / 32768;
    }
  }
  return buffer;
}

function startAudio(
  ctxRef: { current: AudioContext | null },
  bufRef: { current: AudioBuffer | null },
  srcRef: { current: AudioBufferSourceNode | null },
  offset: number,
) {
  const buffer = bufRef.current;
  if (!buffer) return;
  stopAudio(srcRef, ctxRef);
  const ctx = ctxRef.current ?? new AudioContext();
  ctxRef.current = ctx;
  void ctx.resume();
  const src = ctx.createBufferSource();
  src.buffer = buffer;
  src.connect(ctx.destination);
  src.start(0, Math.min(Math.max(0, offset), buffer.duration));
  srcRef.current = src;
}

function stopAudio(
  srcRef: { current: AudioBufferSourceNode | null },
  ctxRef: { current: AudioContext | null },
) {
  try {
    srcRef.current?.stop();
  } catch {
    /* already stopped */
  }
  srcRef.current?.disconnect();
  srcRef.current = null;
  void ctxRef.current?.suspend();
}
