import { useEffect, useState } from "react";
import type { Settings } from "../types";

type Props = {
  settings: Settings;
  onChange: (settings: Settings) => void;
  onBrowse: () => void;
};

export function SettingsView({ settings, onChange, onBrowse }: Props) {
  const [folder, setFolder] = useState(settings.saveFolder);
  const set = (patch: Partial<Settings>) => onChange({ ...settings, ...patch });

  useEffect(() => {
    setFolder(settings.saveFolder);
  }, [settings.saveFolder]);

  const commitFolder = () => {
    const next = folder.trim();
    if (next && next !== settings.saveFolder) {
      set({ saveFolder: next });
    }
  };

  return (
    <section className="panel">
      <header className="panel-head">
        <h1>Settings</h1>
      </header>

      <label className="field">
        <span>Resolution</span>
        <select
          value={settings.resolution}
          onChange={(e) => set({ resolution: e.target.value })}
        >
          <option value="native">Native (capped 1080p)</option>
          <option value="1280x720">1280 × 720</option>
          <option value="1600x900">1600 × 900</option>
          <option value="1920x1080">1920 × 1080</option>
          <option value="2560x1440">2560 × 1440</option>
        </select>
      </label>

      <label className="field">
        <span>FPS</span>
        <select
          value={String(settings.fps)}
          onChange={(e) => set({ fps: Number(e.target.value) })}
        >
          <option value="30">30</option>
          <option value="60">60</option>
        </select>
      </label>

      <label className="field">
        <span>Quality</span>
        <select
          value={settings.quality}
          onChange={(e) => set({ quality: e.target.value })}
        >
          <option value="low">Low</option>
          <option value="medium">Medium</option>
          <option value="high">High</option>
        </select>
      </label>

      <div className="field">
        <label htmlFor="save-folder">Save folder</label>
        <div className="folder-row">
          <input
            id="save-folder"
            value={folder}
            onChange={(e) => setFolder(e.target.value)}
            onBlur={commitFolder}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.currentTarget.blur();
              }
            }}
          />
          <button type="button" className="ghost" onClick={onBrowse}>
            Browse
          </button>
        </div>
      </div>

      <label className="toggle">
        <input
          type="checkbox"
          checked={settings.microphone}
          onChange={(e) => set({ microphone: e.target.checked })}
        />
        <span className="switch" aria-hidden="true" />
        <span>
          Microphone audio
          <em>Mixes the default input into saved clips. Game audio needs WASAPI loopback on Windows.</em>
        </span>
      </label>
    </section>
  );
}
