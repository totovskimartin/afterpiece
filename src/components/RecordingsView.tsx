import { clipThumbSrc } from "../games";
import type { Recording } from "../types";
import { GameIcon } from "./GameIcon";

type Props = {
  recordings: Recording[];
  onPlay: (clip: Recording) => void;
  onOpenFolder: () => void;
};

export function RecordingsView({ recordings, onPlay, onOpenFolder }: Props) {
  const groups = groupByDay(recordings);

  return (
    <section className="panel">
      <header className="panel-head">
        <h1>Recordings</h1>
        <button className="ghost" onClick={onOpenFolder}>
          Open folder
        </button>
      </header>
      {recordings.length === 0 ? (
        <div className="empty">
          No clips yet. Hit <kbd>F8</kbd> in-game to save the last 15 seconds.
        </div>
      ) : (
        groups.map((group) => (
          <div key={group.label} className="day-group">
            <h3>{group.label}</h3>
            <ul className="clip-list">
              {group.items.map((clip) => (
                <li key={clip.id}>
                  <button
                    className="clip"
                    onClick={() => onPlay(clip)}
                    aria-label={`Play ${clip.game} clip, ${clip.durationSecs} seconds`}
                  >
                    <ClipThumb clip={clip} />
                    <div className="clip-body">
                      <strong>{clip.game}</strong>
                      <span>
                        {clip.resolution || "Clip"}
                        {clip.bytes ? ` · ${formatBytes(clip.bytes)}` : ""}
                        {clip.fps ? ` · ${clip.fps} fps` : ""}
                        {clip.microphone ? " · mic" : ""}
                      </span>
                    </div>
                    <time dateTime={clip.createdAt}>{formatTime(clip.createdAt)}</time>
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ))
      )}
    </section>
  );
}

function ClipThumb({ clip }: { clip: Recording }) {
  const src = clipThumbSrc(clip.game, clip.process, clip.thumbnailJpegBase64);
  return (
    <div className="clip-thumb">
      {src ? <img src={src} alt="" /> : <div className="clip-thumb-fallback" />}
      <span className="clip-play" aria-hidden="true">
        <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor">
          <path d="M4 2.6v8.8L12 7 4 2.6Z" />
        </svg>
      </span>
      <span className="clip-game-badge">
        <GameIcon
          name={clip.game}
          process={clip.process}
          color={clip.color}
          iconPngBase64={clip.iconPngBase64}
          size={20}
        />
      </span>
      <span className="clip-dur">{clip.durationSecs}s</span>
    </div>
  );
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
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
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
