export type Hotkeys = {
  save: string;
  seconds: number;
  saveAgain: string;
  againSeconds: number;
};

export const CLIP_LENGTHS = [15, 30, 60, 120] as const;

export const defaultHotkeys = (): Hotkeys => ({
  save: "F8",
  seconds: 15,
  saveAgain: "alt+KeyD",
  againSeconds: 60,
});

export function formatClipLength(seconds: number, style: "short" | "long" = "short") {
  if (seconds === 60) return "1 min";
  if (seconds > 60 && seconds % 60 === 0) {
    return `${seconds / 60} min`;
  }
  if (style === "long") return seconds === 1 ? "1 second" : `${seconds} seconds`;
  return `${seconds}s`;
}

const MOD_ALIAS: Record<string, string> = {
  ctrl: "ctrl",
  control: "ctrl",
  shift: "shift",
  alt: "alt",
  option: "alt",
  super: "super",
  meta: "super",
  cmd: "super",
  command: "super",
};

const MOD_LABEL: Record<string, string> = {
  ctrl: "Ctrl",
  shift: "Shift",
  alt: "Alt",
  super: "Win",
};

const KEY_LABEL: Record<string, string> = {
  Space: "Space",
  Enter: "Enter",
  Tab: "Tab",
  Backspace: "Backspace",
  Delete: "Del",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Minus: "-",
  Equal: "=",
  Backquote: "`",
};

export function normalizeHotkey(accel: string) {
  const parts = accel
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean);
  if (parts.length === 0) return "";
  const key = parts[parts.length - 1].toLowerCase();
  const mods = new Set<string>();
  for (const part of parts.slice(0, -1)) {
    const mod = MOD_ALIAS[part.toLowerCase()];
    if (mod) mods.add(mod);
  }
  const ordered = ["shift", "ctrl", "alt", "super"].filter((mod) => mods.has(mod));
  return [...ordered, key].join("+");
}

export function sameHotkey(a: string, b: string) {
  return normalizeHotkey(a) === normalizeHotkey(b);
}

export function formatHotkey(accel: string) {
  const parts = accel
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean);
  if (parts.length === 0) return [];
  const key = parts[parts.length - 1];
  const mods = parts
    .slice(0, -1)
    .map((part) => MOD_ALIAS[part.toLowerCase()])
    .filter((part): part is string => Boolean(part));
  const ordered = ["shift", "ctrl", "alt", "super"].filter((mod) => mods.includes(mod));
  const keyLabel = KEY_LABEL[key] ?? (key.startsWith("Key") && key.length === 4 ? key.slice(3) : null) ?? (key.startsWith("Digit") ? key.slice(5) : null) ?? (key.startsWith("Numpad") ? `Num ${key.slice(6)}` : key);
  return [...ordered.map((mod) => MOD_LABEL[mod] ?? mod), keyLabel];
}

export function eventToAccelerator(event: KeyboardEvent) {
  if (event.repeat) return null;
  if (event.key === "Escape" || event.code === "Escape") return null;
  if (["Control", "Shift", "Alt", "Meta"].includes(event.key)) return null;
  if (!event.code || event.code === "Unidentified") return null;
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("ctrl");
  if (event.shiftKey) parts.push("shift");
  if (event.altKey) parts.push("alt");
  if (event.metaKey) parts.push("super");
  parts.push(event.code);
  return parts.join("+");
}
