import { GameIcon } from "./GameIcon";
import type { AppStatus, Recording, Settings } from "../types";

type Props = {
  status: AppStatus;
  settings: Settings;
  busy: boolean;
  latest: Recording | null;
  onSave: (seconds: 15 | 30 | 60) => void;
  onOpenLatest: () => void;
};

export function CaptureView({ status, settings, busy, latest, onSave, onOpenLatest }: Props) {
  const game = status.game;
  const fill = Math.min(1, status.bufferSeconds / Math.max(1, status.bufferMaxSeconds));
  const windows = status.platform === "windows";

  return (
    <section className="panel">
      <header className="panel-head">
        <h1>Capture</h1>
        <div className="live-pill">
          <span className={status.capturing ? "dot live" : "dot"} />
          {status.capturing ? "Buffer live" : "Idle"}
        </div>
      </header>

      <div className="game-card">
        <GameIcon
          name={game?.name ?? "Desktop"}
          process={game?.process}
          color={game?.color ?? "#3d7a35"}
          iconPngBase64={game?.iconPngBase64}
          size={52}
        />
        <div className="game-card-body">
          <div className="eyebrow">
            {game?.isGame ? "Now playing" : "Foreground"}
            {game?.source ? ` · ${labelSource(game.source)}` : ""}
          </div>
          <h2>{game?.name ?? "No game detected"}</h2>
          <p className="muted">
            <span className="process">{game?.process ?? "Waiting for a game window"}</span>
            {settings.resolution ? ` · ${settings.resolution}` : ""}
            {` · ${settings.fps} fps`}
            {` · ${settings.quality}`}
            {status.microphoneActive ? " · mic" : ""}
          </p>
        </div>
        <div className="backend-chip" title="Capture backend">
          {status.captureBackend.toUpperCase()}
        </div>
      </div>

      <div className="buffer-card">
        <div className="buffer-meta">
          <span>Replay buffer</span>
          <strong>
            {status.bufferSeconds.toFixed(1)}s
            <em> / {status.bufferMaxSeconds.toFixed(0)}s</em>
          </strong>
        </div>
        <div
          className="meter"
          role="progressbar"
          aria-label="Replay buffer"
          aria-valuemin={0}
          aria-valuemax={status.bufferMaxSeconds}
          aria-valuenow={Number(status.bufferSeconds.toFixed(1))}
        >
          <div className="meter-fill" style={{ width: `${fill * 100}%` }} />
        </div>
        <div className="buffer-meta sub">
          <span>{status.fpsActual.toFixed(0)} fps actual</span>
          <span>{windows ? "DXGI desktop duplication" : "Synthetic encode path"}</span>
        </div>
      </div>

      <div className="save-row">
        {([15, 30, 60] as const).map((secs) => {
          const key =
            secs === 15 ? status.hotkeys.save15 : secs === 30 ? status.hotkeys.save30 : status.hotkeys.save60;
          return (
            <button
              key={secs}
              className="save-btn"
              disabled={busy || status.bufferSeconds < 0.4}
              onClick={() => onSave(secs)}
              aria-label={`Save last ${secs} seconds (${key})`}
            >
              <span className="save-hint">Save last</span>
              <span className="save-len">{secs}s</span>
              <span className="save-key">{key}</span>
            </button>
          );
        })}
      </div>

      {latest ? (
        <button type="button" className="last-clip" onClick={onOpenLatest}>
          <GameIcon
            name={latest.game}
            process={latest.process}
            color={latest.color}
            iconPngBase64={latest.iconPngBase64}
            size={28}
          />
          <div className="last-clip-body">
            <span className="eyebrow">Last clip</span>
            <strong>{latest.game}</strong>
            <span>
              {latest.durationSecs}s
              {latest.resolution ? ` · ${latest.resolution}` : ""}
            </span>
          </div>
          <span className="last-clip-go">Play</span>
        </button>
      ) : null}

      {!windows ? (
        <p className="notice">
          This preview is filling a fake buffer so you can try save and settings. The Windows app
          captures with DXGI / Graphics Capture.
        </p>
      ) : null}

      {status.lastError ? <p className="error">{status.lastError}</p> : null}
    </section>
  );
}

function labelSource(source: string) {
  switch (source) {
    case "steam":
      return "Steam";
    case "epic":
      return "Epic";
    case "xbox":
      return "Xbox";
    case "riot":
      return "Riot";
    case "known":
      return "Known game";
    case "class":
      return "Engine window";
    default:
      return source;
  }
}
