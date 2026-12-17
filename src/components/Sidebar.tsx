import type { ReactNode } from "react";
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
        <span className="brand-mark" aria-hidden="true">
          <svg viewBox="0 0 1024 1024">
            <rect width="1024" height="1024" rx="260" fill="#c6f54a" />
            <path
              d="M560 250 A270 270 0 0 0 560 774"
              fill="none"
              stroke="#142006"
              strokeWidth="100"
              strokeLinecap="round"
            />
            <path d="M500 340 L790 512 L500 684 Z" fill="#142006" />
          </svg>
        </span>
        <div className="brand-name">Afterpiece</div>
      </div>
      <div className="nav-list">
        <NavButton tab="recordings" current={tab} onTab={onTab} label="Recordings" count={clipCount}>
          <IconClips />
        </NavButton>
        <NavButton tab="capture" current={tab} onTab={onTab} label="Capture">
          <IconLive />
        </NavButton>
      </div>
      <div className="sidebar-foot">
        <NavButton tab="settings" current={tab} onTab={onTab} label="Settings">
          <IconGear />
        </NavButton>
      </div>
    </nav>
  );
}

function NavButton({
  tab,
  current,
  onTab,
  label,
  count,
  children,
}: {
  tab: Tab;
  current: Tab;
  onTab: (tab: Tab) => void;
  label: string;
  count?: number;
  children: ReactNode;
}) {
  const active = current === tab;
  return (
    <button
      className={active ? "nav-btn active" : "nav-btn"}
      onClick={() => onTab(tab)}
      aria-current={active ? "page" : undefined}
    >
      {children}
      <span>{label}</span>
      {count && count > 0 ? <span className="nav-count">{count}</span> : null}
    </button>
  );
}

function IconLive() {
  return (
    <svg width="22" height="22" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <circle cx="8" cy="8" r="2.4" fill="currentColor" />
      <circle cx="8" cy="8" r="6" stroke="currentColor" strokeWidth="1.4" />
    </svg>
  );
}

function IconClips() {
  return (
    <svg width="22" height="22" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <rect x="2.2" y="3.2" width="11.6" height="9.6" rx="1.6" stroke="currentColor" strokeWidth="1.4" />
      <path d="M6.6 6.2 10.8 8 6.6 9.8V6.2Z" fill="currentColor" />
    </svg>
  );
}

function IconGear() {
  return (
    <svg width="22" height="22" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
      <path d="M6.6 1.4h2.8l.35 1.5a4.2 4.2 0 0 1 1.15.66l1.45-.55 1.4 2.4-1.1 1.05c.08.4.08.8 0 1.18l1.1 1.05-1.4 2.4-1.45-.55a4.2 4.2 0 0 1-1.15.66l-.35 1.5H6.6l-.35-1.5a4.2 4.2 0 0 1-1.15-.66l-1.45.55-1.4-2.4 1.1-1.05a4.4 4.4 0 0 1 0-1.18L2.25 5.4l1.4-2.4 1.45.55a4.2 4.2 0 0 1 1.15-.66l.35-1.5ZM8 9.7A1.7 1.7 0 1 0 8 6.3a1.7 1.7 0 0 0 0 3.4Z" />
    </svg>
  );
}
