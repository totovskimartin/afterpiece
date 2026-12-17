import type { Tab } from "../types";

type Props = {
  tab: Tab;
  onTab: (tab: Tab) => void;
  clipCount: number;
};

export function Sidebar({ tab, onTab, clipCount }: Props) {
  return (
    <nav className="sidebar" aria-label="Main">
      <div className="brand">
        <span className="brand-mark" aria-hidden="true" />
        <div>
          <div className="brand-name">Game Capture</div>
          <div className="brand-sub">Instant replay</div>
        </div>
      </div>
      <button
        className={tab === "capture" ? "nav-btn active" : "nav-btn"}
        onClick={() => onTab("capture")}
        aria-current={tab === "capture" ? "page" : undefined}
        aria-label="Capture"
      >
        <IconLive />
        Capture
      </button>
      <button
        className={tab === "recordings" ? "nav-btn active" : "nav-btn"}
        onClick={() => onTab("recordings")}
        aria-current={tab === "recordings" ? "page" : undefined}
        aria-label="Recordings"
      >
        <IconClips />
        Recordings
        {clipCount > 0 ? <span className="nav-count">{clipCount}</span> : null}
      </button>
      <button
        className={tab === "settings" ? "nav-btn active" : "nav-btn"}
        onClick={() => onTab("settings")}
        aria-current={tab === "settings" ? "page" : undefined}
        aria-label="Settings"
      >
        <IconGear />
        Settings
      </button>
      <div className="sidebar-foot">
        <div className="hotkey-legend">
          <span>
            <kbd>F8</kbd> 15s
          </span>
          <span>
            <kbd>F9</kbd> 30s
          </span>
          <span>
            <kbd>F10</kbd> 60s
          </span>
        </div>
      </div>
    </nav>
  );
}

function IconLive() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <circle cx="8" cy="8" r="3" fill="currentColor" />
      <circle cx="8" cy="8" r="6" stroke="currentColor" strokeWidth="1.4" opacity="0.55" />
    </svg>
  );
}

function IconClips() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <rect x="2.5" y="3.5" width="11" height="9" rx="1.5" stroke="currentColor" strokeWidth="1.4" />
      <path d="M6.5 6.2 11 8 6.5 9.8V6.2Z" fill="currentColor" />
    </svg>
  );
}

function IconGear() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
      <path d="M6.4 1.6h3.2l.4 1.6a4.8 4.8 0 0 1 1.2.7l1.6-.5 1.6 2.7-1.2 1.1a4.8 4.8 0 0 1 0 1.6l1.2 1.1-1.6 2.7-1.6-.5a4.8 4.8 0 0 1-1.2.7l-.4 1.6H6.4l-.4-1.6a4.8 4.8 0 0 1-1.2-.7l-1.6.5L1.6 10l1.2-1.1a4.8 4.8 0 0 1 0-1.6L1.6 6.2 3.2 3.5l1.6.5a4.8 4.8 0 0 1 1.2-.7l.4-1.7ZM8 9.5A1.5 1.5 0 1 0 8 6.5a1.5 1.5 0 0 0 0 3Z" />
    </svg>
  );
}
