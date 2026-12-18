import { useEffect, useState } from "react";
import { CLIP_LENGTHS, defaultHotkeys, eventToAccelerator, formatClipLength, formatHotkey, sameHotkey } from "../hotkeys";
import type { Settings } from "../types";

type Props = {
  settings: Settings;
  clipCount: number;
  onChange: (settings: Settings) => void;
  onBrowse: () => void;
  onOpen: () => void;
};

export function SettingsView({ settings, clipCount, onChange, onBrowse, onOpen }: Props) {
  const [listening, setListening] = useState<null | "save" | "again">(null);
  const [bindError, setBindError] = useState<string | null>(null);
  const set = (patch: Partial<Settings>) => onChange({ ...settings, ...patch });

  useEffect(() => {
    if (!listening) return;
    const onKey = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        setListening(null);
        setBindError(null);
        return;
      }
      const accel = eventToAccelerator(event);
      if (!accel) return;
      const other = (listening === "again" ? settings.hotkeys.save : settings.hotkeys.saveAgain) || "";
      if (sameHotkey(accel, other)) {
        setBindError("That shortcut is already used.");
        setListening(null);
        return;
      }
      setBindError(null);
      setListening(null);
      set({
        hotkeys:
          listening === "again"
            ? { ...settings.hotkeys, saveAgain: accel }
            : { ...settings.hotkeys, save: accel },
      });
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [listening, settings]);

  const libraryName = folderName(settings.saveFolder);

  return (
    <section className="page settings-page">
      <header className="page-head">
        <div>
          <h1>Settings</h1>
          <p>Capture quality, shortcuts, and how Afterpiece stays out of the way.</p>
        </div>
      </header>

      <div className="settings-stack">
        <section className="card">
          <h2>Picture</h2>
          <label className="field">
            <span>Resolution</span>
            <select value={settings.resolution} onChange={(e) => set({ resolution: e.target.value })}>
              <option value="native">Native, up to 4K</option>
              <option value="1280x720">1280 × 720</option>
              <option value="1600x900">1600 × 900</option>
              <option value="1920x1080">1920 × 1080</option>
              <option value="2560x1440">2560 × 1440</option>
            </select>
          </label>
          <div className="field">
            <span id="fps-label">Frame rate</span>
            <div className="segment" role="radiogroup" aria-labelledby="fps-label">
              {[30, 60, 120, 144].map((fps) => (
                <button
                  key={fps}
                  type="button"
                  role="radio"
                  aria-checked={settings.fps === fps}
                  className={settings.fps === fps ? "on" : ""}
                  onClick={() => set({ fps })}
                >
                  {fps}
                </button>
              ))}
            </div>
          </div>
          <div className="field">
            <span id="quality-label">Quality</span>
            <div className="segment" role="radiogroup" aria-labelledby="quality-label">
              {(["low", "medium", "high"] as const).map((quality) => (
                <button
                  key={quality}
                  type="button"
                  role="radio"
                  aria-checked={settings.quality === quality}
                  className={settings.quality === quality ? "on" : ""}
                  onClick={() => set({ quality })}
                >
                  {quality[0].toUpperCase() + quality.slice(1)}
                </button>
              ))}
            </div>
          </div>
          <div className="field">
            <span id="codec-label">Format</span>
            <div className="segment" role="radiogroup" aria-labelledby="codec-label">
              {([
                ["h264", "H.264"],
                ["hevc", "HEVC"],
              ] as const).map(([codec, label]) => (
                <button
                  key={codec}
                  type="button"
                  role="radio"
                  aria-checked={(settings.codec || "h264") === codec}
                  className={(settings.codec || "h264") === codec ? "on" : ""}
                  onClick={() => set({ codec })}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>
          <p className="card-note">
            {settings.codec === "hevc"
              ? "HEVC files are about a third smaller at the same quality. Some sites and older players need H.264."
              : "H.264 plays everywhere. HEVC makes files about a third smaller."}{" "}
            HDR games are converted to normal colour automatically.
          </p>
        </section>

        <section className="card">
          <h2>Sound</h2>
          <SettingToggle
            checked={(settings.audioSource || "game") !== "system"}
            onChange={(checked) => set({ audioSource: checked ? "game" : "system" })}
            title="Game sound only"
            detail="Record only the game you're playing, without Discord, music or the browser."
          />
          <SettingToggle
            checked={settings.microphone}
            onChange={(checked) => set({ microphone: checked })}
            title="Microphone"
            detail="Mix your microphone into the game sound on saved clips."
          />
          <SettingToggle
            checked={!!settings.separateAudioTracks}
            onChange={(checked) => set({ separateAudioTracks: checked })}
            title="Separate audio tracks"
            detail="Also save the game and your microphone on tracks of their own, for editing."
          />
        </section>

        <section className="card">
          <div className="card-head">
            <div>
              <h2>Video library</h2>
              <p>New clips are saved in this folder.</p>
            </div>
            <div className="card-actions">
              <button type="button" className="ghost" onClick={onOpen}>
                Open
              </button>
              <button type="button" className="ghost" onClick={onBrowse}>
                Change
              </button>
            </div>
          </div>
          <div className="library-path" title={settings.saveFolder}>
            <strong>{libraryName}</strong>
            <span>{settings.saveFolder || "No folder selected"}</span>
          </div>
          <p className="card-note">
            {clipCount === 1 ? "1 clip in this library." : `${clipCount} clips in this library.`}
          </p>
        </section>

        <section className="card">
          <div className="card-head">
            <div>
              <h2>Clipping</h2>
              <p>Click a shortcut, then press the new keys. Escape cancels.</p>
            </div>
            <button
              type="button"
              className="ghost"
              onClick={() => {
                setListening(null);
                setBindError(null);
                set({ hotkeys: defaultHotkeys() });
              }}
            >
              Reset
            </button>
          </div>
          <div className="hotkey-grid">
            <div className="hotkey-slot">
              <span>Save the last</span>
              <select
                className="hotkey-length"
                aria-label="Clip length"
                value={settings.hotkeys.seconds}
                onChange={(event) =>
                  set({ hotkeys: { ...settings.hotkeys, seconds: Number(event.target.value) } })
                }
              >
                {CLIP_LENGTHS.map((seconds) => (
                  <option key={seconds} value={seconds}>
                    {formatClipLength(seconds, "long")}
                  </option>
                ))}
              </select>
              <HotkeyButton
                value={settings.hotkeys.save}
                listening={listening === "save"}
                onListen={() => {
                  setBindError(null);
                  setListening("save");
                }}
              />
            </div>
            <div className="hotkey-slot">
              <span>And the last</span>
              <select
                className="hotkey-length"
                aria-label="Second clip length"
                value={settings.hotkeys.againSeconds || 60}
                onChange={(event) =>
                  set({ hotkeys: { ...settings.hotkeys, againSeconds: Number(event.target.value) } })
                }
              >
                {CLIP_LENGTHS.map((seconds) => (
                  <option key={seconds} value={seconds}>
                    {formatClipLength(seconds, "long")}
                  </option>
                ))}
              </select>
              <HotkeyButton
                value={settings.hotkeys.saveAgain || "alt+KeyD"}
                listening={listening === "again"}
                onListen={() => {
                  setBindError(null);
                  setListening("again");
                }}
              />
            </div>
          </div>
          {bindError ? <p className="hotkey-error">{bindError}</p> : null}
        </section>

        <section className="card">
          <h2>App</h2>
          <SettingToggle
            checked={settings.startWithWindows}
            onChange={(checked) => set({ startWithWindows: checked })}
            title="Start with Windows"
            detail="Open Afterpiece when you sign in, and keep it in the tray."
          />
          <SettingToggle
            checked={settings.closeToTray}
            onChange={(checked) => set({ closeToTray: checked })}
            title="Close to the tray"
            detail="Closing the window keeps capture running. Quit from the tray icon."
          />
        </section>
      </div>
    </section>
  );
}

function SettingToggle({
  checked,
  onChange,
  title,
  detail,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  title: string;
  detail: string;
}) {
  return (
    <label className="setting-row">
      <span>
        <strong>{title}</strong>
        <em>{detail}</em>
      </span>
      <span className="switch-wrap">
        <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} />
        <span className="switch" aria-hidden="true" />
      </span>
    </label>
  );
}

function folderName(path: string) {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || "Video library";
}

function HotkeyButton({
  value,
  listening,
  onListen,
}: {
  value: string;
  listening: boolean;
  onListen: () => void;
}) {
  const parts = formatHotkey(value);
  return (
      <button
        type="button"
        className={listening ? "hotkey-bind listening" : "hotkey-bind"}
        onClick={onListen}
        aria-label={listening ? "Press a new shortcut" : "Change shortcut"}
      >
        {listening ? (
          "Press a combination"
        ) : (
          <span className="hotkey-keys">
            {parts.map((part) => (
              <kbd key={part}>{part}</kbd>
            ))}
          </span>
        )}
      </button>
  );
}
