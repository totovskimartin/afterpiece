import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { previewFrames, showInFolder } from "../api";
import { clipThumbSrc } from "../games";
import { formatClipLength, formatHotkey, type Hotkeys } from "../hotkeys";
import type { Recording } from "../types";
import { GameIcon } from "./GameIcon";

type Props = {
  recordings: Recording[];
  onPlay: (clip: Recording) => void;
  onOpenFolder: () => void;
  onDelete: (paths: string[]) => Promise<void>;
  hotkeys: Hotkeys;
};

export function RecordingsView({ recordings, onPlay, onOpenFolder, onDelete, hotkeys }: Props) {
  const groups = groupByDay(recordings);
  const [hoverId, setHoverId] = useState<string | null>(null);
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [pendingDelete, setPendingDelete] = useState<Recording | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; clip: Recording } | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const confirmRef = useRef<HTMLDivElement>(null);
  const hoverTimer = useRef<number | null>(null);
  const known = new Set(recordings.map((clip) => clip.path));
  const chosen = new Set([...selected].filter((path) => known.has(path)));
  const allSelected = recordings.length > 0 && chosen.size === recordings.length;

  const armHover = (id: string) => {
    if (selecting) return;
    if (hoverTimer.current !== null) window.clearTimeout(hoverTimer.current);
    hoverTimer.current = window.setTimeout(() => setHoverId(id), 120);
  };

  const clearHover = () => {
    if (hoverTimer.current !== null) window.clearTimeout(hoverTimer.current);
    hoverTimer.current = null;
    setHoverId(null);
  };

  const cancelSelect = () => {
    setSelecting(false);
    setSelected(new Set());
  };

  const toggle = (path: string) => {
    setSelected((current) => {
      const next = new Set([...current].filter((item) => known.has(item)));
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const remove = async (paths: string[], leaveSelect = false) => {
    if (paths.length === 0 || busy) return;
    clearHover();
    setBusy(true);
    try {
      await onDelete(paths);
      const gone = new Set(paths);
      setSelected((current) => new Set([...current].filter((path) => !gone.has(path))));
      if (leaveSelect) setSelecting(false);
    } catch {
      // The app already shows the error.
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    if (recordings.length === 0 && selecting) cancelSelect();
  }, [recordings.length, selecting]);

  useEffect(() => {
    if (!pendingDelete) return;
    confirmRef.current?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setPendingDelete(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [pendingDelete]);

  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") close();
    };
    const onPointer = (event: PointerEvent) => {
      if (menuRef.current?.contains(event.target as Node)) return;
      close();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onPointer, true);
    window.addEventListener("scroll", close, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onPointer, true);
      window.removeEventListener("scroll", close, true);
    };
  }, [menu]);

  useEffect(() => {
    if (!selecting) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") cancelSelect();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selecting]);

  return (
    <section className="page recordings-page">
      <header className="page-head">
        <div>
          <h1>Recordings</h1>
          <p>
            {recordings.length === 0
              ? "Your saved clips show up here."
              : selecting
                ? chosen.size === 0
                  ? "Select clips to delete."
                  : `${chosen.size} selected`
                : clipSummary(recordings.length)}
          </p>
        </div>
        <div className="page-actions">
          {selecting ? (
            <>
              <button type="button" className="ghost with-icon" onClick={() => setSelected(allSelected ? new Set() : new Set(recordings.map((clip) => clip.path)))}>
                {allSelected ? <IconClear /> : <IconSelectAll />}
                {allSelected ? "Clear" : "Select all"}
              </button>
              <button
                type="button"
                className="ghost danger with-icon"
                disabled={chosen.size === 0 || busy}
                onClick={() => void remove([...chosen], true)}
              >
                <IconTrash />
                Delete{chosen.size > 0 ? ` ${chosen.size}` : ""}
              </button>
              <button type="button" className="ghost" onClick={cancelSelect}>
                Cancel
              </button>
            </>
          ) : (
            <>
              {recordings.length > 0 ? (
                <button type="button" className="ghost with-icon" onClick={() => setSelecting(true)}>
                  <IconSelect />
                  Select
                </button>
              ) : null}
              <button type="button" className="ghost with-icon" onClick={onOpenFolder}>
                <IconFolder />
                Open folder
              </button>
            </>
          )}
        </div>
      </header>
      {recordings.length === 0 ? (
        <div className="empty-state">
          <h2>Nothing saved yet</h2>
          <p>While you play, press a shortcut to keep the last few moments.</p>
          <div className="empty-keys">
            <KeyHint keys={hotkeys.save} label={formatClipLength(hotkeys.seconds, "long")} />
            <KeyHint keys={hotkeys.saveAgain} label={formatClipLength(hotkeys.againSeconds, "long")} />
          </div>
        </div>
      ) : (
        groups.map((group) => (
          <div key={group.label} className="day-group">
            <h3>{group.label}</h3>
            <ul className="clip-list">
              {group.items.map((clip) => {
                const isSelected = chosen.has(clip.path);
                return (
                  <li
                    key={clip.id}
                    className={["clip-card", selecting ? "picking" : "", isSelected ? "selected" : ""].filter(Boolean).join(" ")}
                    onContextMenu={(event) => {
                      event.preventDefault();
                      setMenu({ x: event.clientX, y: event.clientY, clip });
                    }}
                  >
                    <button
                      className="clip"
                      onClick={() => {
                        clearHover();
                        if (selecting) toggle(clip.path);
                        else onPlay(clip);
                      }}
                      onPointerEnter={() => armHover(clip.id)}
                      onPointerLeave={clearHover}
                      aria-pressed={selecting ? isSelected : undefined}
                      aria-label={
                        selecting
                          ? `${isSelected ? "Deselect" : "Select"} ${clip.game}`
                          : `Play ${clip.game}, ${formatClipLength(clip.durationSecs, "long")}`
                      }
                    >
                      <ClipThumb clip={clip} active={!selecting && hoverId === clip.id} />
                      <div className="clip-body">
                        <strong>{clip.game}</strong>
                        <span>
                          {formatTime(clip.createdAt)}
                          {clip.bytes ? ` · ${formatBytes(clip.bytes)}` : ""}
                        </span>
                      </div>
                    </button>
                    {selecting ? (
                      <span className={isSelected ? "clip-check on" : "clip-check"} aria-hidden="true">
                        {isSelected ? <IconCheck /> : null}
                      </span>
                    ) : null}
                    <button
                      type="button"
                      className="clip-trash"
                      aria-label={`Delete ${clip.game}`}
                      disabled={busy}
                      onClick={() => {
                        clearHover();
                        setPendingDelete(clip);
                      }}
                    >
                      <IconTrash />
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        ))
      )}
      {menu ? (
        <div
          className="clip-menu"
          role="menu"
          ref={menuRef}
          style={{
            left: Math.max(8, Math.min(menu.x, window.innerWidth - 188)),
            top: Math.max(8, Math.min(menu.y, window.innerHeight - 52)),
          }}
        >
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              const path = menu.clip.path;
              setMenu(null);
              void showInFolder(path);
            }}
          >
            <IconFolder />
            Open in folder
          </button>
        </div>
      ) : null}
      {pendingDelete ? (
        <div
          className="confirm-overlay"
          role="dialog"
          aria-modal="true"
          aria-labelledby="delete-clip-title"
          tabIndex={-1}
          ref={confirmRef}
        >
          <button type="button" className="player-backdrop" aria-label="Cancel delete" onClick={() => setPendingDelete(null)} />
          <div className="confirm">
            <h2 id="delete-clip-title">Delete this clip?</h2>
            <p>
              {pendingDelete.game} · {formatClipLength(pendingDelete.durationSecs, "long")} moves to the Recycle Bin.
            </p>
            <div className="confirm-actions">
              <button type="button" className="ghost" onClick={() => setPendingDelete(null)}>
                Cancel
              </button>
              <button
                type="button"
                className="ghost danger with-icon"
                disabled={busy}
                onClick={() => {
                  const path = pendingDelete.path;
                  setPendingDelete(null);
                  void remove([path]);
                }}
              >
                <IconTrash />
                Delete
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </section>
  );
}

function IconFolder() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
      <path
        d="M1.6 3.6c0-.8.6-1.4 1.4-1.4h2.2l1.2 1.4h4.6c.8 0 1.4.6 1.4 1.4v5.4c0 .8-.6 1.4-1.4 1.4H3c-.8 0-1.4-.6-1.4-1.4V3.6Z"
        stroke="currentColor"
        strokeWidth="1.4"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function IconSelect() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
      <rect x="1.8" y="1.8" width="10.4" height="10.4" rx="2.2" stroke="currentColor" strokeWidth="1.4" />
      <path d="M4.1 7.1 6 9l3.9-4.2" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function IconSelectAll() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
      <rect x="3.2" y="3.2" width="9" height="9" rx="1.8" stroke="currentColor" strokeWidth="1.4" />
      <path d="M1.8 9.2V3.2A1.4 1.4 0 0 1 3.2 1.8h6" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
      <path d="M5.4 8.1 6.8 9.5 10 6.2" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function IconClear() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
      <rect x="1.8" y="1.8" width="10.4" height="10.4" rx="2.2" stroke="currentColor" strokeWidth="1.4" />
      <path d="M4.4 7h5.2" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
    </svg>
  );
}

function IconTrash() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true">
      <path d="M2.5 3.5h9" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
      <path d="M5.2 3.4V2.4h3.6v1" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
      <path d="M3.4 3.6 4 11.2h6l.6-7.6" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" />
      <path d="M5.6 5.6v3.8M8.4 5.6v3.8" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
    </svg>
  );
}

function IconCheck() {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
      <path d="M2.2 6.2 4.8 8.8 9.8 3.2" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function KeyHint({ keys, label }: { keys: string; label: string }) {
  return (
    <div className="key-hint">
      <kbd>{formatHotkey(keys).join(" + ")}</kbd>
      <span>{label}</span>
    </div>
  );
}

type ThumbPreview = {
  frameCount: number;
  frames: Array<string | undefined>;
  filled: number;
  pending: Promise<void> | null;
  failed: boolean;
};

const thumbPreviews = new Map<string, ThumbPreview>();
const thumbPreviewOrder: string[] = [];

function thumbPreview(path: string): ThumbPreview {
  let entry = thumbPreviews.get(path);
  if (!entry) {
    entry = { frameCount: 0, frames: [], filled: 0, pending: null, failed: false };
    thumbPreviews.set(path, entry);
  }
  const existing = thumbPreviewOrder.indexOf(path);
  if (existing >= 0) thumbPreviewOrder.splice(existing, 1);
  thumbPreviewOrder.push(path);
  while (thumbPreviewOrder.length > 4) {
    const oldest = thumbPreviewOrder.shift();
    if (oldest && oldest !== path) thumbPreviews.delete(oldest);
  }
  return entry;
}

function useThumbPreview(path: string, durationSecs: number, active: boolean) {
  const [src, setSrc] = useState<string | null>(null);

  useEffect(() => {
    if (!active) {
      setSrc(null);
      return;
    }
    let stopped = false;
    const entry = thumbPreview(path);
    const started = performance.now();

    const fill = () => {
      if (stopped || entry.pending || entry.failed) return;
      if (entry.frameCount > 0 && entry.filled >= entry.frameCount) return;
      const from = entry.filled;
      entry.pending = previewFrames(path, from, 4)
        .then((batch) => {
          if (entry.frameCount === 0) {
            entry.frameCount = batch.frameCount;
            entry.frames = new Array(batch.frameCount);
          }
          if (batch.frames.length === 0 && entry.filled < entry.frameCount) {
            entry.failed = true;
            return;
          }
          batch.frames.forEach((b64, i) => {
            const index = batch.start + i;
            entry.frames[index] = b64
              ? `data:image/jpeg;base64,${b64}`
              : entry.frames[index - 1];
          });
          entry.filled = Math.max(entry.filled, batch.start + batch.frames.length);
        })
        .catch(() => {
          entry.failed = true;
        })
        .finally(() => {
          entry.pending = null;
          if (!stopped && !entry.failed && entry.frameCount > 0 && entry.filled < entry.frameCount) {
            fill();
          }
        });
    };

    fill();
    let raf = 0;
    const tick = () => {
      if (stopped) return;
      const count = entry.frameCount;
      if (count > 0) {
        const duration = Math.max(0.25, durationSecs);
        const elapsed = ((performance.now() - started) / 1000) % duration;
        const index = Math.min(count - 1, Math.floor((elapsed / duration) * count));
        let show = index;
        while (show > 0 && !entry.frames[show]) show -= 1;
        const url = entry.frames[show];
        if (url) setSrc((prev) => (prev === url ? prev : url));
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => {
      stopped = true;
      cancelAnimationFrame(raf);
      setSrc(null);
    };
  }, [active, path, durationSecs]);

  return src;
}

function ClipThumb({ clip, active }: { clip: Recording; active: boolean }) {
  const poster = clipThumbSrc(clip.game, clip.process, clip.thumbnailJpegBase64);
  const video = clip.path.toLowerCase().endsWith(".mp4");
  const live = useThumbPreview(clip.path, clip.durationSecs, active && !video);
  const shown = live ?? poster;
  const [videoReady, setVideoReady] = useState(false);
  const [hovering, setHovering] = useState(active);
  if (hovering !== active) {
    setHovering(active);
    setVideoReady(false);
  }

  return (
    <div className={live || (video && active && videoReady) ? "clip-thumb previewing" : "clip-thumb"}>
      {shown ? <img src={shown} alt="" draggable={false} /> : <div className="clip-thumb-fallback" />}
      {video && active ? (
        <video
          src={convertFileSrc(clip.path)}
          muted
          autoPlay
          loop
          playsInline
          onLoadedData={() => setVideoReady(true)}
          className={videoReady ? "ready" : ""}
        />
      ) : null}
      <span className="clip-play" aria-hidden="true">
        <svg width="18" height="18" viewBox="0 0 14 14" fill="currentColor">
          <path d="M4 2.6v8.8L12 7 4 2.6Z" />
        </svg>
      </span>
      <span className="clip-game-badge">
        <GameIcon
          name={clip.game}
          process={clip.process}
          color={clip.color}
          iconPngBase64={clip.iconPngBase64}
          size={18}
        />
      </span>
      <span className="clip-dur">{formatClipLength(clip.durationSecs)}</span>
    </div>
  );
}

function clipSummary(count: number) {
  return count === 1 ? "1 clip" : `${count} clips`;
}

function groupByDay(recordings: Recording[]) {
  const map = new Map<string, Recording[]>();
  for (const rec of recordings) {
    const label = dayLabel(rec.createdAt);
    const list = map.get(label) ?? [];
    list.push(rec);
    map.set(label, list);
  }
  return [...map.entries()].map(([label, items]) => ({ label, items }));
}

function dayLabel(iso: string) {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "Unknown";
  const today = new Date();
  const yday = new Date();
  yday.setDate(today.getDate() - 1);
  if (sameDay(date, today)) return "Today";
  if (sameDay(date, yday)) return "Yesterday";
  return date.toLocaleDateString(undefined, {
    weekday: "short",
    month: "short",
    day: "numeric",
  });
}

function sameDay(a: Date, b: Date) {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

function formatTime(iso: string) {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
}

function formatBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
