import { useEffect, useState } from "react";
import { listenClipSaved } from "../api";
import { formatClipLength } from "../hotkeys";
import type { ClipSaved } from "../types";
import "./Overlay.css";

export function Overlay() {
  const [notice, setNotice] = useState<ClipSaved | null>(null);
  const [token, setToken] = useState(0);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listenClipSaved((payload) => {
      setNotice(payload);
      setToken((current) => current + 1);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, []);

  if (!notice) return null;
  const seconds = notice.recording.durationSecs;
  return (
    <div className="game-notice" key={token} role="status">
      <span className="game-notice-mark" aria-hidden="true" />
      <span className="game-notice-copy">
        <strong>Clip saved</strong>
        <em>
          {formatClipLength(seconds)} · {notice.recording.game}
        </em>
      </span>
    </div>
  );
}
