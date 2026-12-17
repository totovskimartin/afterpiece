import { convertFileSrc } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { clipFrames, closePlayback, openPlayback, playbackAudio, playbackFrames, trimClip } from "../api";
import { clipThumbSrc } from "../games";
import type { PlaybackInfo, Recording } from "../types";
import { GameIcon } from "./GameIcon";

type Props = {
  clip: Recording;
  onClose: () => void;
  onTrimmed?: (clip: Recording) => void;
};

export function ClipPlayer({ clip, onClose, onTrimmed }: Props) {
  if (clip.path.toLowerCase().endsWith(".mp4")) {
    return <VideoClip key={clip.path} clip={clip} onClose={onClose} onTrimmed={onTrimmed} />;
  }
  return <FrameClip clip={clip} onClose={onClose} />;
}

function VideoClip({ clip, onClose, onTrimmed }: Props) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const [playing, setPlaying] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const clockRef = useRef<HTMLSpanElement>(null);
  const scrubRef = useRef<HTMLInputElement>(null);
  const playheadRef = useRef<HTMLSpanElement>(null);
  const scrubbing = useRef(false);
  const volume = usePlayerVolume();
  const listedDuration = Math.max(0, clip.durationSecs);
  const [span, setSpan] = useState(listedDuration);
  const [editing, setEditing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [inSec, setInSec] = useState(0);
  const [outSec, setOutSec] = useState(listedDuration);
  const playheadSec = useRef(0);
  const editingRef = useRef(false);
  const inRef = useRef(0);
  const outRef = useRef(listedDuration);
  const spanRef = useRef(Math.max(listedDuration, 0.1));
  const dragRef = useRef(false);
  const savingRef = useRef(false);
  const releasingRef = useRef(false);
  const filmReleaseRef = useRef<() => void>(() => {});
  const touchedRef = useRef(false);
  const onCloseRef = useRef(onClose);
  editingRef.current = editing;
  inRef.current = inSec;
  outRef.current = outSec;
  spanRef.current = Math.max(span, 0.1);
  savingRef.current = saving;
  onCloseRef.current = onClose;

  const paint = (seconds: number) => {
    playheadSec.current = seconds;
    const length = spanRef.current;
    if (clockRef.current) clockRef.current.textContent = formatClock(seconds, editingRef.current);
    const playhead = playheadRef.current;
    if (playhead && length > 0) {
      const width = playhead.parentElement?.clientWidth ?? 0;
      if (editingRef.current && width > 0) {
        const inset = 8;
        const innerStart = (inRef.current / length) * width + inset;
        const innerEnd = (outRef.current / length) * width - inset;
        const x = Math.min(Math.max((seconds / length) * width, innerStart), Math.max(innerStart, innerEnd));
        playhead.style.left = `${x}px`;
      } else {
        playhead.style.left = `${Math.min(100, Math.max(0, (seconds / length) * 100))}%`;
      }
    }
    const scrub = scrubRef.current;
    if (!scrub || scrubbing.current || length <= 0) return;
    scrub.value = String(Math.min(1000, Math.max(0, (seconds / length) * 1000)));
  };

  const seekSeconds = (seconds: number) => {
    const video = videoRef.current;
    if (!video) return;
    const start = editingRef.current ? inRef.current : 0;
    const end = editingRef.current ? outRef.current : spanRef.current;
    const next = Math.min(end, Math.max(start, seconds));
    video.currentTime = next;
    paint(next);
  };

  const applySelection = (start: number, end: number, edge: "in" | "out" | "both") => {
    const [inn, out] = placeSelection(start, end, spanRef.current, edge);
    setInSec(inn);
    setOutSec(out);
    inRef.current = inn;
    outRef.current = out;
    const video = videoRef.current;
    if (!video) return;
    if (video.currentTime < inn) {
      video.currentTime = inn;
      paint(inn);
    } else if (video.currentTime > out) {
      video.currentTime = out;
      paint(out);
    }
  };
  const moveSelection = (nextStart: number) => {
    touchedRef.current = true;
    const duration = Math.max(0, outRef.current - inRef.current);
    const length = spanRef.current;
    const start = Math.max(0, Math.min(nextStart, Math.max(0, length - duration)));
    const end = Math.min(length, start + duration);
    const delta = start - inRef.current;
    inRef.current = start;
    outRef.current = end;
    setInSec(start);
    setOutSec(end);
    const video = videoRef.current;
    if (!video || delta === 0) return;
    const next = Math.min(end, Math.max(start, video.currentTime + delta));
    video.currentTime = next;
    paint(next);
  };

  const selectionRef = useRef(applySelection);
  selectionRef.current = applySelection;
  const seekRef = useRef(seekSeconds);
  seekRef.current = seekSeconds;

  useEffect(() => {
    const video = videoRef.current;
    if (video) video.volume = volume.level;
  }, [volume.level]);

  useEffect(() => {
    if (!editing) return;
    let handle = 0;
    const tick = () => {
      const video = videoRef.current;
      if (video) {
        const end = outRef.current;
        const start = inRef.current;
        if (
          !dragRef.current &&
          !video.seeking &&
          !video.paused &&
          end > start &&
          video.currentTime >= end - 0.02
        ) {
          video.currentTime = end;
          video.pause();
          setPlaying(false);
        }
        paint(video.currentTime);
      }
      handle = requestAnimationFrame(tick);
    };
    handle = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(handle);
  }, [editing]);

  const toggle = () => {
    const video = videoRef.current;
    if (!video || savingRef.current) return;
    if (video.paused || video.ended) {
      if (!editingRef.current && video.ended) return;
      if (editingRef.current) {
        const start = inRef.current;
        const end = outRef.current;
        if (video.currentTime < start || video.currentTime >= end - 0.05) video.currentTime = start;
      }
      void video.play();
      setPlaying(true);
    } else {
      video.pause();
      setPlaying(false);
    }
  };
  const toggleRef = useRef(toggle);
  toggleRef.current = toggle;

  const beginEdit = () => {
    const length = spanRef.current;
    touchedRef.current = false;
    applySelection(0, length, "both");
    setError(null);
    setEditing(true);
    const video = videoRef.current;
    if (!video) return;
    video.pause();
    setPlaying(false);
    if (video.ended || video.currentTime >= length - 0.05) {
      video.currentTime = 0;
      paint(0);
    }
  };

  const saveTrim = async () => {
    const start = inRef.current;
    const end = outRef.current;
    if (end - start < MIN_SELECTION) {
      setError("Keep at least half a second.");
      return;
    }
    const video = videoRef.current;
    const resumeAt = video?.currentTime ?? start;
    setSaving(true);
    setError(null);
    filmReleaseRef.current();
    if (video) {
      releasingRef.current = true;
      video.pause();
      video.removeAttribute("src");
      video.load();
      await new Promise((resolve) => window.setTimeout(resolve, 80));
    }
    try {
      const next = await trimClip(clip.path, Math.round(start * 1000), Math.round(end * 1000));
      onTrimmed?.(next);
    } catch (err) {
      setError(failureMessage(err));
      if (video) {
        const restore = () => {
          releasingRef.current = false;
          video.currentTime = Math.min(resumeAt, Number.isFinite(video.duration) ? video.duration : resumeAt);
          video.removeEventListener("loadedmetadata", restore);
        };
        video.addEventListener("loadedmetadata", restore);
        video.src = convertFileSrc(clip.path);
      }
    } finally {
      setSaving(false);
    }
  };

  useEffect(() => {
    dialogRef.current?.focus();
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      if (savingRef.current) {
        event.preventDefault();
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        if (editingRef.current) {
          setEditing(false);
          return;
        }
        onCloseRef.current();
        return;
      }
      if (editingRef.current && (event.key === "i" || event.key === "I")) {
        event.preventDefault();
        touchedRef.current = true;
        selectionRef.current(videoRef.current?.currentTime ?? inRef.current, outRef.current, "in");
        return;
      }
      if (editingRef.current && (event.key === "o" || event.key === "O")) {
        event.preventDefault();
        touchedRef.current = true;
        selectionRef.current(inRef.current, videoRef.current?.currentTime ?? outRef.current, "out");
        return;
      }
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        event.preventDefault();
        const step = event.shiftKey ? 1 : 0.1;
        const direction = event.key === "ArrowLeft" ? -1 : 1;
        seekRef.current((videoRef.current?.currentTime ?? 0) + direction * step);
        return;
      }
      if (event.key === " " || event.key === "k") {
        if (editingRef.current) {
          event.preventDefault();
          return;
        }
        if (!event.repeat) {
          event.preventDefault();
          toggleRef.current();
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const selection = Math.max(0, outSec - inSec);
  const tooShort = selection < MIN_SELECTION;
  const film = useFilmstrip(
    editing ? clip.path : "",
    span,
    clipThumbSrc(clip.game, clip.process, clip.thumbnailJpegBase64),
  );
  filmReleaseRef.current = film.release;
  const close = () => {
    if (savingRef.current) return;
    onClose();
  };

  return (
    <div
      className="player-overlay"
      role="dialog"
      aria-modal="true"
      aria-label="Clip player"
      aria-busy={saving}
      tabIndex={-1}
      ref={dialogRef}
    >
      <button type="button" className="player-backdrop" aria-label="Close player" onClick={close} />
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
              {clip.resolution}
              {clip.fps ? ` · ${clip.fps} fps` : ""}
              {clip.microphone ? " · mic" : ""}
            </span>
          </div>
          <button type="button" className="icon-btn" onClick={close} aria-label="Close" disabled={saving}>
            <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
              <path d="M3 3l8 8M11 3 3 11" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
            </svg>
          </button>
        </header>
        <div className="player-stage">
          <video
            ref={videoRef}
            src={convertFileSrc(clip.path)}
            autoPlay
            onPlay={() => setPlaying(true)}
            onPause={() => setPlaying(false)}
            onLoadedMetadata={(event) => {
              const next = event.currentTarget.duration;
              if (!Number.isFinite(next) || next <= 0) return;
              spanRef.current = next;
              setSpan(next);
              if (!touchedRef.current) {
                inRef.current = 0;
                outRef.current = next;
                setInSec(0);
                setOutSec(next);
              } else {
                applySelection(inRef.current, outRef.current, "both");
              }
            }}
            onTimeUpdate={(event) => {
              if (!editingRef.current) paint(event.currentTarget.currentTime);
            }}
            onClick={() => {
              if (editingRef.current) return;
              toggle();
            }}
            onError={() => {
              if (savingRef.current || releasingRef.current) return;
              setError("This clip could not be played.");
            }}
          />
          {error ? <p className="player-error">{error}</p> : null}
          {saving ? (
            <div className="player-saving" role="status">
              <span className="player-spinner" aria-hidden="true" />
              <span>Saving trim</span>
            </div>
          ) : null}
          {!playing && !error && !saving ? (
            <button type="button" className="player-big-play" onClick={toggle} aria-label="Play">
              <svg width="28" height="28" viewBox="0 0 14 14" fill="currentColor">
                <path d="M4 2.6v8.8L12 7 4 2.6Z" />
              </svg>
            </button>
          ) : null}
        </div>
        {editing ? (
          <FilmDock
            frames={film.frames}
            span={span}
            start={inSec}
            end={outSec}
            selection={selection}
            playheadRef={playheadRef}
            disabled={saving || tooShort}
            saving={saving}
            playing={playing}
            onToggle={toggle}
            onDrag={(active) => {
              dragRef.current = active;
              if (!active) return;
              const video = videoRef.current;
              if (!video || video.paused) return;
              video.pause();
              setPlaying(false);
            }}
            onStart={(seconds) => {
              touchedRef.current = true;
              applySelection(seconds, outRef.current, "in");
            }}
            onEnd={(seconds) => {
              touchedRef.current = true;
              applySelection(inRef.current, seconds, "out");
            }}
            onRange={moveSelection}
            onSeek={seekSeconds}
            onCancel={() => setEditing(false)}
            onTrim={() => void saveTrim()}
          />
        ) : (
          <div className="player-bar">
            <button type="button" className="player-toggle" onClick={toggle} aria-label={playing ? "Pause" : "Play"}>
              {playing ? (
                <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
                  <path d="M3.2 2h2.4v10H3.2V2Zm5.2 0h2.4v10H8.4V2Z" />
                </svg>
              ) : (
                <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
                  <path d="M3.5 2.2v9.6L12 7 3.5 2.2Z" />
                </svg>
              )}
            </button>
            <span className="player-time" ref={clockRef}>
              0:00
            </span>
            <input
              ref={scrubRef}
              className="player-scrub"
              type="range"
              min={0}
              max={1000}
              defaultValue={0}
              onPointerDown={(event) => {
                scrubbing.current = true;
                event.currentTarget.setPointerCapture(event.pointerId);
              }}
              onPointerUp={() => {
                scrubbing.current = false;
              }}
              onPointerCancel={() => {
                scrubbing.current = false;
              }}
              onLostPointerCapture={() => {
                scrubbing.current = false;
              }}
              onChange={(event) => seekSeconds((Number(event.target.value) / 1000) * spanRef.current)}
              aria-label="Seek"
            />
            <span className="player-time">{formatClock(span || listedDuration)}</span>
            <button
              type="button"
              className="player-toggle"
              onClick={beginEdit}
              aria-label="Edit clip"
              disabled={saving}
            >
              <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
                <path d="M2 4.5h10M2 9.5h10" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
                <circle cx="5" cy="4.5" r="1.5" fill="currentColor" />
                <circle cx="9" cy="9.5" r="1.5" fill="currentColor" />
              </svg>
            </button>
            <VolumeControl volume={volume} />
          </div>
        )}
      </div>
    </div>
  );
}

const FILM_FRAMES = 10;

function useFilmstrip(path: string, span: number, fallback: string | null) {
  const [frames, setFrames] = useState<(string | null)[]>(() => Array(FILM_FRAMES).fill(fallback));
  const release = useCallback(() => {}, []);

  useEffect(() => {
    setFrames(Array(FILM_FRAMES).fill(fallback));
    if (!path || span <= 0) return;
    let cancelled = false;
    void clipFrames(path, FILM_FRAMES, Math.round(span * 1000))
      .then((shots) => {
        if (cancelled || shots.length === 0) return;
        setFrames(
          Array.from({ length: FILM_FRAMES }, (_, index) => {
            const shot = shots[Math.min(index, shots.length - 1)];
            return shot ? `data:image/jpeg;base64,${shot}` : fallback;
          }),
        );
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [path, span, fallback]);

  return { frames, release };
}

function FilmDock({
  frames,
  span,
  start,
  end,
  selection,
  playheadRef,
  disabled,
  saving,
  playing,
  onToggle,
  onDrag,
  onStart,
  onEnd,
  onRange,
  onSeek,
  onCancel,
  onTrim,
}: {
  frames: (string | null)[];
  span: number;
  start: number;
  end: number;
  selection: number;
  playheadRef: RefObject<HTMLSpanElement | null>;
  disabled: boolean;
  saving: boolean;
  playing: boolean;
  onToggle: () => void;
  onDrag: (active: boolean) => void;
  onStart: (seconds: number) => void;
  onEnd: (seconds: number) => void;
  onRange: (start: number) => void;
  onSeek: (seconds: number) => void;
  onCancel: () => void;
  onTrim: () => void;
}) {
  const rail = useRef<HTMLDivElement>(null);
  const drag = useRef<null | "start" | "end" | "range" | "play">(null);
  const grab = useRef(0);
  const startRef = useRef(start);
  const endRef = useRef(end);
  const spanRef = useRef(span);
  startRef.current = start;
  endRef.current = end;
  spanRef.current = span;
  const secondsAt = (clientX: number) => {
    const box = rail.current?.getBoundingClientRect();
    const length = spanRef.current;
    if (!box || box.width <= 0 || length <= 0) return 0;
    return Math.min(1, Math.max(0, (clientX - box.left) / box.width)) * length;
  };
  const playheadDistance = (clientX: number) => {
    const head = playheadRef.current?.getBoundingClientRect();
    if (!head || head.height <= 0) return Number.POSITIVE_INFINITY;
    return Math.abs(clientX - (head.left + head.width / 2));
  };
  const finish = () => {
    if (!drag.current) return;
    drag.current = null;
    if (rail.current) rail.current.style.cursor = "";
    onDrag(false);
  };
  const apply = (clientX: number) => {
    const at = secondsAt(clientX);
    if (drag.current === "start") onStart(at);
    else if (drag.current === "end") onEnd(at);
    else if (drag.current === "range") onRange(at - grab.current);
    else if (drag.current === "play") onSeek(at);
  };
  const length = span > 0 ? span : 1;
  const left = (start / length) * 100;
  const width = (Math.max(0, end - start) / length) * 100;
  return (
    <div className="film-dock">
      <div className="film-play-col">
        <button type="button" className="film-play" onClick={onToggle} aria-label={playing ? "Pause" : "Play"} disabled={saving}>
          {playing ? (
            <svg width="18" height="18" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
              <path d="M3.2 2h2.4v10H3.2V2Zm5.2 0h2.4v10H8.4V2Z" />
            </svg>
          ) : (
            <svg width="18" height="18" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
              <path d="M3.5 2.2v9.6L12 7 3.5 2.2Z" />
            </svg>
          )}
        </button>
        <span className="film-length">{formatClock(selection, true)}</span>
      </div>
      <div
        className="film-strip"
        ref={rail}
        aria-label="Trim selection"
        onPointerDown={(event) => {
          if (saving) return;
          const box = rail.current?.getBoundingClientRect();
          if (!box || box.width <= 0) return;
          const startX = box.left + (startRef.current / length) * box.width;
          const endX = box.left + (endRef.current / length) * box.width;
          const startDist = Math.abs(event.clientX - startX);
          const endDist = Math.abs(event.clientX - endX);
          const at = secondsAt(event.clientX);
          const lineDist = playheadDistance(event.clientX);
          const edgeDist = Math.min(startDist, endDist);
          const onEdge = edgeDist <= 18;
          if (lineDist <= 8 && !(onEdge && lineDist >= edgeDist)) drag.current = "play";
          else if (onEdge) drag.current = startDist <= endDist ? "start" : "end";
          else if (at >= startRef.current && at <= endRef.current) {
            drag.current = "range";
            grab.current = at - startRef.current;
          } else drag.current = "play";
          event.currentTarget.style.cursor = drag.current === "range" ? "grabbing" : "ew-resize";
          onDrag(true);
          event.currentTarget.setPointerCapture(event.pointerId);
          apply(event.clientX);
        }}
        onPointerMove={(event) => {
          if (drag.current) {
            apply(event.clientX);
            return;
          }
          event.currentTarget.style.cursor = playheadDistance(event.clientX) <= 8 ? "ew-resize" : "";
        }}
        onPointerUp={finish}
        onPointerCancel={finish}
        onLostPointerCapture={finish}
      >
        <div className="film-frames">
          {frames.map((frame, index) =>
            frame ? (
              <img key={index} src={frame} alt="" draggable={false} />
            ) : (
              <span key={index} className="film-empty" />
            ),
          )}
        </div>
        <span className="film-shade" style={{ left: 0, width: `${left}%` }} />
        <span className="film-shade" style={{ left: `${left + width}%`, right: 0 }} />
        <span className="film-window" style={{ left: `${left}%`, width: `${width}%` }}>
          <span className="film-grip" />
          <span className="film-grip end" />
        </span>
        <span className="film-playhead" ref={playheadRef} />
      </div>
      <div className="film-actions">
        <button type="button" className="film-trim" onClick={onTrim} disabled={disabled}>
          {saving ? "Saving…" : "Trim"}
        </button>
        <button type="button" className="film-cancel" onClick={onCancel} disabled={saving}>
          Cancel
        </button>
      </div>
    </div>
  );
}

function FrameClip({ clip, onClose }: Props) {
  const [info, setInfo] = useState<PlaybackInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [frame, setFrame] = useState(0);
  const [src, setSrc] = useState<string | null>(
    clipThumbSrc(clip.game, clip.process, clip.thumbnailJpegBase64),
  );
  const dialogRef = useRef<HTMLDivElement>(null);
  const frames = useRef(new Map<number, string>());
  const infoRef = useRef<PlaybackInfo | null>(null);
  const playingRef = useRef(true);
  const frameRef = useRef(-1);
  const originRef = useRef(0);
  const audioCtx = useRef<AudioContext | null>(null);
  const audioBuf = useRef<AudioBuffer | null>(null);
  const audioSrc = useRef<AudioBufferSourceNode | null>(null);
  const audioGain = useRef<GainNode | null>(null);
  const volume = usePlayerVolume();
  const levelRef = useRef(volume.level);
  levelRef.current = volume.level;
  const sessionRef = useRef(0);
  const loadingRef = useRef(false);
  const srcRef = useRef<string | null>(null);
  const clockRef = useRef<HTMLSpanElement>(null);
  const onCloseRef = useRef(onClose);
  const seekRef = useRef<(index: number) => void>(() => {});
  const durationRef = useRef(clip.durationSecs);
  onCloseRef.current = onClose;
  durationRef.current = clip.durationSecs;

  const paintClock = (seconds: number) => {
    const node = clockRef.current;
    if (node) node.textContent = formatClock(seconds);
  };

  const showFrame = useCallback((index: number) => {
    if (frameRef.current !== index) {
      frameRef.current = index;
      setFrame(index);
    }
    const url = frames.current.get(index);
    if (url && srcRef.current !== url) {
      srcRef.current = url;
      setSrc(url);
    }
  }, []);

  const ensureAhead = useCallback(
    (index: number) => {
      if (loadingRef.current) return;
      const meta = infoRef.current;
      if (!meta || meta.frameCount <= 0) return;
      const from = Math.max(0, index);
      const end = Math.min(meta.frameCount, from + 12);
      let missing = -1;
      for (let i = from; i < end; i++) {
        if (!frames.current.has(i)) {
          missing = i;
          break;
        }
      }
      if (missing < 0) return;
      const count = Math.min(8, meta.frameCount - missing);
      const token = sessionRef.current;
      loadingRef.current = true;
      void playbackFrames(missing, count)
        .then((batch) => {
          if (token !== sessionRef.current || batch.length === 0) return;
          batch.forEach((b64, i) => {
            frames.current.set(missing + i, `data:image/jpeg;base64,${b64}`);
          });
          const shown = frameRef.current < 0 ? missing : frameRef.current;
          showFrame(shown);
        })
        .finally(() => {
          if (token === sessionRef.current) loadingRef.current = false;
        });
    },
    [showFrame],
  );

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
        ensureAhead(0);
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
      sessionRef.current += 1;
      loadingRef.current = false;
      stopAudio(audioSrc, audioCtx);
      void closePlayback();
    };
  }, [clip.path, clip, ensureAhead]);

  useEffect(() => {
    playingRef.current = playing;
    const meta = infoRef.current;
    if (!meta || !playing) {
      stopAudio(audioSrc, audioCtx);
      return;
    }
    const step = secondsPerFrame(meta, clip.durationSecs);
    const startFrame = Math.max(0, frameRef.current);
    if (meta.frameCount > 1 && startFrame >= meta.frameCount - 1) {
      setPlaying(false);
      return;
    }
    startAudio(audioCtx, audioBuf, audioSrc, audioGain, levelRef.current, startFrame * step);
    let raf = 0;
    originRef.current = performance.now() - startFrame * step * 1000;
    const tick = (now: number) => {
      if (!playingRef.current) return;
      const elapsed = Math.max(0, (now - originRef.current) / 1000);
      const idx = Math.min(meta.frameCount - 1, Math.max(0, Math.floor(elapsed / step)));
      paintClock(elapsed);
      if (idx !== frameRef.current || !frames.current.has(idx)) {
        showFrame(idx);
        ensureAhead(idx);
      }
      if (idx >= meta.frameCount - 1) {
        setPlaying(false);
        return;
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [playing, info, ensureAhead, showFrame, clip.durationSecs]);

  const seek = (index: number) => {
    const meta = infoRef.current;
    if (!meta) return;
    const next = Math.max(0, Math.min(meta.frameCount - 1, index));
    showFrame(next);
    const step = secondsPerFrame(meta, durationRef.current);
    originRef.current = performance.now() - next * step * 1000;
    paintClock(next * step);
    ensureAhead(next);
    if (playingRef.current) {
      stopAudio(audioSrc, audioCtx);
      startAudio(audioCtx, audioBuf, audioSrc, audioGain, levelRef.current, next * step);
    }
  };
  seekRef.current = seek;

  useEffect(() => {
    if (audioGain.current) audioGain.current.gain.value = volume.level;
  }, [volume.level]);

  useEffect(() => {
    dialogRef.current?.focus();
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      onCloseRef.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") return;
      if (event.key === " " || event.key === "k") {
        event.preventDefault();
        setPlaying((p) => !p);
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        seekRef.current(frameRef.current + framesForSeconds(infoRef.current, 2, durationRef.current));
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        seekRef.current(frameRef.current - framesForSeconds(infoRef.current, 2, durationRef.current));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const duration =
    clip.durationSecs > 0 ? clip.durationSecs : (info?.durationSecs ?? 0);
  const step = info ? secondsPerFrame(info, duration) : 1 / Math.max(1, clip.fps || 30);
  const current = frame * step;

  return (
    <div
      className="player-overlay"
      role="dialog"
      aria-modal="true"
      aria-label="Clip player"
      tabIndex={-1}
      ref={dialogRef}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          onClose();
        }
      }}
    >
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
          <button type="button" className="icon-btn" onClick={onClose} aria-label="Close">
            <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
              <path d="M3 3l8 8M11 3 3 11" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
            </svg>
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
            {playing ? (
              <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
                <path d="M3.2 2h2.4v10H3.2V2Zm5.2 0h2.4v10H8.4V2Z" />
              </svg>
            ) : (
              <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
                <path d="M3.5 2.2v9.6L12 7 3.5 2.2Z" />
              </svg>
            )}
          </button>
          <span className="player-time" ref={clockRef}>
            {formatClock(current)}
          </span>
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
          <VolumeControl volume={volume} />
        </div>
      </div>
    </div>
  );
}

function usePlayerVolume() {
  const [volume, setVolume] = useState(() => readVolume());
  const [muted, setMuted] = useState(false);
  const audible = useRef(volume || 1);

  useEffect(() => {
    localStorage.setItem(VOLUME_KEY, String(volume));
  }, [volume]);

  const setLevel = (next: number) => {
    const level = Math.min(1, Math.max(0, next));
    if (level > 0) audible.current = level;
    setVolume(level);
    setMuted(level === 0);
  };

  const toggleMuted = () => {
    if (muted || volume === 0) {
      setMuted(false);
      setVolume(audible.current || 1);
    } else {
      audible.current = volume;
      setMuted(true);
    }
  };

  return { volume, muted, level: muted ? 0 : volume, setLevel, toggleMuted };
}

function VolumeControl({ volume }: { volume: ReturnType<typeof usePlayerVolume> }) {
  const shown = Math.round(volume.level * 100);
  return (
    <div className="player-volume">
      <button
        type="button"
        className="player-toggle"
        onClick={volume.toggleMuted}
        aria-label={volume.level === 0 ? "Unmute" : "Mute"}
      >
        <VolumeIcon level={volume.level} />
      </button>
      <input
        className="player-volume-slider"
        type="range"
        min={0}
        max={100}
        value={shown}
        aria-label="Volume"
        onChange={(event) => volume.setLevel(Number(event.target.value) / 100)}
      />
    </div>
  );
}

function VolumeIcon({ level }: { level: number }) {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M2.2 6.2h2.2L8 3.4v9.2L4.4 9.8H2.2V6.2Z" fill="currentColor" />
      {level === 0 ? (
        <path d="M10.2 6.2 13.8 9.8M13.8 6.2 10.2 9.8" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
      ) : (
        <path
          d={level < 0.5 ? "M10.2 6.4a2.6 2.6 0 0 1 0 3.2" : "M10.2 5.2a4.2 4.2 0 0 1 0 5.6M12.4 3.6a6.4 6.4 0 0 1 0 8.8"}
          stroke="currentColor"
          strokeWidth="1.4"
          strokeLinecap="round"
        />
      )}
    </svg>
  );
}

const VOLUME_KEY = "afterpiece-player-volume";

function readVolume() {
  const saved = Number(localStorage.getItem(VOLUME_KEY));
  if (!Number.isFinite(saved)) return 1;
  return Math.min(1, Math.max(0, saved));
}

function secondsPerFrame(
  meta: { durationSecs: number; frameCount: number; fps: number },
  wallSeconds: number,
) {
  const span = wallSeconds > 0 ? wallSeconds : meta.durationSecs;
  if (meta.frameCount > 0 && span > 0) return span / meta.frameCount;
  return 1 / Math.max(1, meta.fps);
}

function framesForSeconds(
  meta: { durationSecs: number; frameCount: number; fps: number } | null,
  seconds: number,
  wallSeconds: number,
) {
  if (!meta) return 1;
  const step = secondsPerFrame(meta, wallSeconds);
  return Math.max(1, Math.round(seconds / step));
}

const MIN_SELECTION = 0.4;

function placeSelection(start: number, end: number, span: number, edge: "in" | "out" | "both") {
  const safe = Math.max(0, span);
  if (edge === "both") {
    const out = Math.min(safe, Math.max(0, end));
    const inn = Math.min(Math.max(0, start), out);
    return [inn, out] as const;
  }
  if (edge === "in") {
    const out = Math.min(safe, Math.max(0, end));
    const cap = safe < MIN_SELECTION ? 0 : Math.max(0, out - MIN_SELECTION);
    return [Math.min(Math.max(0, start), cap), out] as const;
  }
  const inn = Math.min(safe, Math.max(0, start));
  const floor = safe < MIN_SELECTION ? safe : Math.min(safe, inn + MIN_SELECTION);
  return [inn, Math.max(Math.min(safe, end), floor)] as const;
}

function failureMessage(err: unknown) {
  if (typeof err === "string" && err.trim()) return err.trim();
  if (err instanceof Error && err.message.trim()) return err.message.trim();
  return "The clip could not be saved.";
}

function formatClock(seconds: number, precise = false) {
  const s = Math.max(0, seconds);
  const m = Math.floor(s / 60);
  const rem = precise ? (Math.round((s % 60) * 10) / 10).toFixed(1) : Math.floor(s % 60).toString();
  return `${m}:${rem.padStart(precise ? 4 : 2, "0")}`;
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
  gainRef: { current: GainNode | null },
  level: number,
  offset: number,
) {
  const buffer = bufRef.current;
  if (!buffer) return;
  stopAudio(srcRef, ctxRef);
  const ctx = ctxRef.current ?? new AudioContext();
  ctxRef.current = ctx;
  void ctx.resume();
  if (!gainRef.current || gainRef.current.context !== ctx) {
    const gain = ctx.createGain();
    gain.connect(ctx.destination);
    gainRef.current = gain;
  }
  gainRef.current.gain.value = level;
  const src = ctx.createBufferSource();
  src.buffer = buffer;
  src.connect(gainRef.current);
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
