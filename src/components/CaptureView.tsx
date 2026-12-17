import { useEffect, useRef, useState } from "react";
import {
  desktopPreview,
  getStatus,
  listCaptureSources,
  selectCaptureSource,
  startRecording,
  stopRecording,
} from "../api";
import type { AppStatus, CaptureSource, Settings } from "../types";

type Props = {
  status: AppStatus;
  settings: Settings;
  onStatus: (status: AppStatus) => void;
  onError: (message: string) => void;
};

export function CaptureView({ status, settings, onStatus, onError }: Props) {
  const [sources, setSources] = useState<CaptureSource[]>([]);
  const [kind, setKind] = useState<"desktop" | "window">("desktop");
  const [pending, setPending] = useState(false);
  const recording = status.recording;
  const selected = status.captureTarget ?? null;
  const visible = sources.filter((source) => source.kind === kind);
  const shown =
    selected && selected.kind === kind && !visible.some((source) => source.id === selected.id)
      ? [selected, ...visible]
      : visible;

  useEffect(() => {
    let stop = false;
    const load = async () => {
      try {
        const list = await listCaptureSources();
        if (!stop) setSources(list);
      } catch {
        /* keep the last list */
      }
    };
    void load();
    const id = window.setInterval(() => {
      if (!recording) void load();
    }, 3000);
    return () => {
      stop = true;
      window.clearInterval(id);
    };
  }, [recording]);

  const choose = async (source: CaptureSource) => {
    if (recording || pending) return;
    try {
      await selectCaptureSource(source);
      onStatus(await getStatus());
    } catch (err) {
      onError(messageOf(err));
    }
  };

  useEffect(() => {
    if (recording || pending || selected) return;
    const first = sources.find((source) => source.kind === "desktop");
    if (first) void choose(first);
  }, [sources, selected, recording, pending]);

  const toggle = async () => {
    if (pending) return;
    if (!recording && !selected) return;
    setPending(true);
    try {
      if (recording) await stopRecording();
      else await startRecording();
      onStatus(await getStatus());
    } catch (err) {
      onError(messageOf(err));
      onStatus(await getStatus());
    } finally {
      setPending(false);
    }
  };

  const clock = formatClock(status.recordingSecs);
  const buttonLabel = pending && recording ? "Saving…" : recording ? `Stop · ${clock}` : "Record";

  return (
    <section className="page">
      <header className="page-head">
        <div>
          <h1>Capture</h1>
          <p>Record a desktop or a window, then stop when you are done.</p>
        </div>
        <div className="live-pill">
          <span className={recording ? "dot live" : "dot"} />
          {recording ? "Recording" : "Ready"}
        </div>
      </header>

      <div className="segment kind-switch" role="tablist" aria-label="Capture source">
        <button
          type="button"
          role="tab"
          aria-selected={kind === "desktop"}
          className={kind === "desktop" ? "on" : ""}
          onClick={() => setKind("desktop")}
        >
          Desktop
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={kind === "window"}
          className={kind === "window" ? "on" : ""}
          onClick={() => setKind("window")}
        >
          Window
        </button>
      </div>

      {shown.length === 0 ? (
        <p className="notice">
          {kind === "desktop" ? "Looking for desktops…" : "No windows to capture."}
        </p>
      ) : kind === "desktop" ? (
        <DesktopPreviews
          sources={shown}
          selectedId={selected?.id ?? null}
          disabled={recording || pending}
          onChoose={(source) => void choose(source)}
        />
      ) : (
        <ul className="source-list" role="listbox" aria-label="Windows">
          {shown.map((source) => {
            const on = selected?.id === source.id;
            return (
              <li key={source.id}>
                <button
                  type="button"
                  role="option"
                  aria-selected={on}
                  className={on ? "source-row on" : "source-row"}
                  disabled={recording || pending}
                  onClick={() => void choose(source)}
                >
                  <span
                    className={source.iconPngBase64 ? "source-mark has-icon" : "source-mark"}
                    aria-hidden="true"
                  >
                    {source.iconPngBase64 ? (
                      <img
                        className="source-icon"
                        src={`data:image/png;base64,${source.iconPngBase64}`}
                        alt=""
                      />
                    ) : source.kind === "desktop" ? (
                      <IconDesktop />
                    ) : (
                      <IconWindow />
                    )}
                  </span>
                  <span className="source-copy">
                    <strong>{source.name}</strong>
                    <span>{source.detail}</span>
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}

      <div className="record-bar">
        <button
          type="button"
          className={recording ? "record-btn stop" : "record-btn"}
          disabled={pending || (!recording && !selected)}
          onClick={() => void toggle()}
        >
          <span className="rec-dot" aria-hidden="true" />
          {buttonLabel}
        </button>
        <p className="record-note">
          {recording
            ? selected?.name ?? "Recording"
            : selected
              ? `${selected.name} · ${prettyResolution(settings.resolution)} · ${settings.fps} fps`
              : "Select a desktop or window"}
        </p>
      </div>

      {status.lastError ? <p className="error">{status.lastError}</p> : null}
    </section>
  );
}

function DesktopPreviews({
  sources,
  selectedId,
  disabled,
  onChoose,
}: {
  sources: CaptureSource[];
  selectedId: string | null;
  disabled: boolean;
  onChoose: (source: CaptureSource) => void;
}) {
  const [shots, setShots] = useState<Record<string, string>>({});
  const key = sources.map((source) => `${source.id}:${source.originX}:${source.originY}`).join("|");
  const sourcesRef = useRef(sources);
  sourcesRef.current = sources;

  useEffect(() => {
    let stop = false;
    const load = async () => {
      const next: Record<string, string> = {};
      for (const source of sourcesRef.current) {
        try {
          const jpeg = await desktopPreview(source.originX, source.originY);
          if (jpeg) next[source.id] = `data:image/jpeg;base64,${jpeg}`;
        } catch {
          /* keep the last picture */
        }
      }
      if (!stop && Object.keys(next).length > 0) {
        setShots((current) => ({ ...current, ...next }));
      }
    };
    void load();
    const id = window.setInterval(() => void load(), 800);
    return () => {
      stop = true;
      window.clearInterval(id);
    };
  }, [key]);

  return (
    <div className="desktop-stage" role="listbox" aria-label="Desktops">
      {sources.map((source) => {
        const on = selectedId === source.id;
        const shot = shots[source.id];
        return (
          <button
            key={source.id}
            type="button"
            role="option"
            aria-selected={on}
            className={on ? "desktop-card on" : "desktop-card"}
            disabled={disabled}
            onClick={() => onChoose(source)}
          >
            {shot ? <img src={shot} alt="" /> : <span className="desktop-blank" />}
            <span className="desktop-caption">
              <strong>{source.name}</strong>
              <span>{source.detail}</span>
            </span>
          </button>
        );
      })}
    </div>
  );
}

function messageOf(err: unknown) {
  return err instanceof Error ? err.message : String(err);
}

function formatClock(secs: number) {
  const total = Math.max(0, Math.floor(secs));
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${minutes}:${seconds.toString().padStart(2, "0")}`;
}

function prettyResolution(value: string) {
  if (value === "native") return "Native";
  return value.replace("x", "×");
}

function IconDesktop() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
      <rect x="1.5" y="2.5" width="13" height="8.5" rx="1.2" stroke="currentColor" strokeWidth="1.4" />
      <path d="M6 13.2h4M8 11v2.2" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
    </svg>
  );
}

function IconWindow() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
      <rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.2" stroke="currentColor" strokeWidth="1.4" />
      <path d="M2.2 6h11.6" stroke="currentColor" strokeWidth="1.4" />
    </svg>
  );
}
