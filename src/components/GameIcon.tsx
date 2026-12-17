import type { CSSProperties } from "react";
import { officialIconSrc } from "../games";

type Props = {
  name: string;
  color: string;
  process?: string | null;
  iconPngBase64?: string | null;
  size?: number;
};

export function GameIcon({ name, color, process, iconPngBase64, size = 28 }: Props) {
  const src = officialIconSrc(name, process, iconPngBase64);
  const letter = (name.trim().charAt(0) || "G").toUpperCase();
  const style: CSSProperties = {
    width: size,
    height: size,
    background: color || "#3d7a35",
    fontSize: Math.max(11, Math.round(size * 0.42)),
  };
  if (src) {
    return (
      <img
        className="game-icon"
        style={{ width: size, height: size }}
        src={src}
        alt=""
      />
    );
  }
  return (
    <span className="game-icon game-icon--letter" style={style}>
      {letter}
    </span>
  );
}
