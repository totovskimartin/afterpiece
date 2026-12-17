import apex from "./assets/games/apex.png";
import bg3 from "./assets/games/bg3.png";
import cod from "./assets/games/cod.png";
import cs2 from "./assets/games/cs2.png";
import cyberpunk from "./assets/games/cyberpunk.png";
import dbd from "./assets/games/dbd.png";
import destiny2 from "./assets/games/destiny2.png";
import dota2 from "./assets/games/dota2.png";
import eldenRing from "./assets/games/elden-ring.png";
import fc from "./assets/games/fc.png";
import fortnite from "./assets/games/fortnite.png";
import gtav from "./assets/games/gtav.png";
import hades from "./assets/games/hades.png";
import hearthstone from "./assets/games/hearthstone.png";
import helldivers2 from "./assets/games/helldivers2.png";
import hl2 from "./assets/games/hl2.png";
import l4d2 from "./assets/games/l4d2.png";
import lol from "./assets/games/lol.png";
import minecraft from "./assets/games/minecraft.png";
import osu from "./assets/games/osu.png";
import ow2 from "./assets/games/ow2.png";
import palworld from "./assets/games/palworld.png";
import pubg from "./assets/games/pubg.png";
import r6 from "./assets/games/r6.png";
import roblox from "./assets/games/roblox.png";
import rocketLeague from "./assets/games/rocket-league.png";
import stardew from "./assets/games/stardew.png";
import starfield from "./assets/games/starfield.png";
import terraria from "./assets/games/terraria.png";
import valorant from "./assets/games/valorant.png";
import witcher3 from "./assets/games/witcher3.png";
import wow from "./assets/games/wow.png";

import apexThumb from "./assets/thumbs/apex.jpg";
import bg3Thumb from "./assets/thumbs/bg3.jpg";
import codThumb from "./assets/thumbs/cod.jpg";
import cs2Thumb from "./assets/thumbs/cs2.jpg";
import cyberpunkThumb from "./assets/thumbs/cyberpunk.jpg";
import dbdThumb from "./assets/thumbs/dbd.jpg";
import destiny2Thumb from "./assets/thumbs/destiny2.jpg";
import dota2Thumb from "./assets/thumbs/dota2.jpg";
import eldenRingThumb from "./assets/thumbs/elden-ring.jpg";
import fcThumb from "./assets/thumbs/fc.jpg";
import fortniteThumb from "./assets/thumbs/fortnite.jpg";
import gtavThumb from "./assets/thumbs/gtav.jpg";
import hadesThumb from "./assets/thumbs/hades.jpg";
import hearthstoneThumb from "./assets/thumbs/hearthstone.jpg";
import helldivers2Thumb from "./assets/thumbs/helldivers2.jpg";
import hl2Thumb from "./assets/thumbs/hl2.jpg";
import l4d2Thumb from "./assets/thumbs/l4d2.jpg";
import lolThumb from "./assets/thumbs/lol.jpg";
import minecraftThumb from "./assets/thumbs/minecraft.jpg";
import osuThumb from "./assets/thumbs/osu.jpg";
import ow2Thumb from "./assets/thumbs/ow2.jpg";
import palworldThumb from "./assets/thumbs/palworld.jpg";
import pubgThumb from "./assets/thumbs/pubg.jpg";
import r6Thumb from "./assets/thumbs/r6.jpg";
import robloxThumb from "./assets/thumbs/roblox.jpg";
import rocketLeagueThumb from "./assets/thumbs/rocket-league.jpg";
import stardewThumb from "./assets/thumbs/stardew.jpg";
import starfieldThumb from "./assets/thumbs/starfield.jpg";
import terrariaThumb from "./assets/thumbs/terraria.jpg";
import valorantThumb from "./assets/thumbs/valorant.jpg";
import witcher3Thumb from "./assets/thumbs/witcher3.jpg";
import wowThumb from "./assets/thumbs/wow.jpg";

export type CatalogGame = {
  slug: string;
  name: string;
  color: string;
  steamAppId?: number;
  processes: string[];
  icon: string;
  thumb: string;
};

export const CATALOG: CatalogGame[] = [
  { slug: "cs2", name: "Counter-Strike 2", color: "#f3a11a", steamAppId: 730, processes: ["cs2", "csgo"], icon: cs2, thumb: cs2Thumb },
  { slug: "valorant", name: "VALORANT", color: "#ff4655", processes: ["valorant-win64-shipping", "valorant"], icon: valorant, thumb: valorantThumb },
  { slug: "lol", name: "League of Legends", color: "#c8aa6e", processes: ["league of legends", "leagueclient"], icon: lol, thumb: lolThumb },
  { slug: "fortnite", name: "Fortnite", color: "#9d4dff", processes: ["fortniteclient-win64-shipping"], icon: fortnite, thumb: fortniteThumb },
  { slug: "ow2", name: "Overwatch 2", color: "#f99e1a", steamAppId: 2357570, processes: ["overwatch", "ow2"], icon: ow2, thumb: ow2Thumb },
  { slug: "apex", name: "Apex Legends", color: "#da292a", steamAppId: 1172470, processes: ["r5apex"], icon: apex, thumb: apexThumb },
  { slug: "gtav", name: "Grand Theft Auto V", color: "#6cc24a", steamAppId: 271590, processes: ["gta5", "gtav"], icon: gtav, thumb: gtavThumb },
  { slug: "elden-ring", name: "Elden Ring", color: "#c9a227", steamAppId: 1245620, processes: ["eldenring"], icon: eldenRing, thumb: eldenRingThumb },
  { slug: "witcher3", name: "The Witcher 3", color: "#d4a017", steamAppId: 292030, processes: ["witcher3"], icon: witcher3, thumb: witcher3Thumb },
  { slug: "cyberpunk", name: "Cyberpunk 2077", color: "#fcee0a", steamAppId: 1091500, processes: ["cyberpunk2077"], icon: cyberpunk, thumb: cyberpunkThumb },
  { slug: "dota2", name: "Dota 2", color: "#c23c2a", steamAppId: 570, processes: ["dota2"], icon: dota2, thumb: dota2Thumb },
  { slug: "minecraft", name: "Minecraft", color: "#62b347", processes: ["minecraft", "javaw"], icon: minecraft, thumb: minecraftThumb },
  { slug: "rocket-league", name: "Rocket League", color: "#3b9eff", steamAppId: 252950, processes: ["rocketleague"], icon: rocketLeague, thumb: rocketLeagueThumb },
  { slug: "destiny2", name: "Destiny 2", color: "#7ec8ff", steamAppId: 1085660, processes: ["destiny2"], icon: destiny2, thumb: destiny2Thumb },
  { slug: "wow", name: "World of Warcraft", color: "#f8b700", processes: ["wow", "wowclassic"], icon: wow, thumb: wowThumb },
  { slug: "hearthstone", name: "Hearthstone", color: "#c9a227", processes: ["hearthstone"], icon: hearthstone, thumb: hearthstoneThumb },
  { slug: "starfield", name: "Starfield", color: "#6ea8ff", steamAppId: 1716740, processes: ["starfield"], icon: starfield, thumb: starfieldThumb },
  { slug: "helldivers2", name: "Helldivers 2", color: "#ffcc00", steamAppId: 553850, processes: ["helldivers2"], icon: helldivers2, thumb: helldivers2Thumb },
  { slug: "palworld", name: "Palworld", color: "#6ad1ff", steamAppId: 1623730, processes: ["palworld-win64-shipping"], icon: palworld, thumb: palworldThumb },
  { slug: "dbd", name: "Dead by Daylight", color: "#ff3b3b", steamAppId: 381210, processes: ["deadbydaylight-win64-shipping"], icon: dbd, thumb: dbdThumb },
  { slug: "r6", name: "Rainbow Six Siege", color: "#ffc107", steamAppId: 359550, processes: ["rainbowsix"], icon: r6, thumb: r6Thumb },
  { slug: "fc", name: "EA Sports FC", color: "#00c1b6", steamAppId: 2669320, processes: ["fifa", "fc25"], icon: fc, thumb: fcThumb },
  { slug: "cod", name: "Call of Duty", color: "#b4ff39", steamAppId: 1938090, processes: ["cod", "modernwarfare", "warzone"], icon: cod, thumb: codThumb },
  { slug: "pubg", name: "PUBG", color: "#f2a900", steamAppId: 578080, processes: ["pubg", "tslgame"], icon: pubg, thumb: pubgThumb },
  { slug: "roblox", name: "Roblox", color: "#e2231a", processes: ["robloxplayerbeta"], icon: roblox, thumb: robloxThumb },
  { slug: "osu", name: "osu!", color: "#ff66aa", processes: ["osu!"], icon: osu, thumb: osuThumb },
  { slug: "hl2", name: "Half-Life 2", color: "#ff6a00", steamAppId: 220, processes: ["hl2"], icon: hl2, thumb: hl2Thumb },
  { slug: "l4d2", name: "Left 4 Dead 2", color: "#c0392b", steamAppId: 550, processes: ["left4dead2"], icon: l4d2, thumb: l4d2Thumb },
  { slug: "terraria", name: "Terraria", color: "#5dade2", steamAppId: 105600, processes: ["terraria"], icon: terraria, thumb: terrariaThumb },
  { slug: "stardew", name: "Stardew Valley", color: "#f4d03f", steamAppId: 413150, processes: ["stardew valley"], icon: stardew, thumb: stardewThumb },
  { slug: "hades", name: "Hades", color: "#e74c3c", steamAppId: 1145360, processes: ["hades"], icon: hades, thumb: hadesThumb },
  { slug: "bg3", name: "Baldur's Gate 3", color: "#c9a227", steamAppId: 1086940, processes: ["baldursgate3", "bg3", "bg3_dx11"], icon: bg3, thumb: bg3Thumb },
];

function processStem(process?: string | null) {
  if (!process) return "";
  const leaf = process.replaceAll("\\", "/").split("/").pop() ?? process;
  return leaf.replace(/\.exe$/i, "").toLowerCase();
}

export function resolveGame(name?: string | null, process?: string | null): CatalogGame | null {
  const stem = processStem(process);
  if (stem) {
    const byProc = CATALOG.find((game) => game.processes.includes(stem));
    if (byProc) return byProc;
  }
  const n = (name ?? "").trim().toLowerCase();
  if (!n) return null;
  return (
    CATALOG.find(
      (game) => game.name.toLowerCase() === n || n.includes(game.name.toLowerCase()),
    ) ?? null
  );
}

export function officialIconSrc(
  name?: string | null,
  process?: string | null,
  iconPngBase64?: string | null,
) {
  const game = resolveGame(name, process);
  if (game) return game.icon;
  if (iconPngBase64) return `data:image/png;base64,${iconPngBase64}`;
  return null;
}

export function clipThumbSrc(
  name?: string | null,
  process?: string | null,
  thumbnailJpegBase64?: string | null,
) {
  if (thumbnailJpegBase64) return `data:image/jpeg;base64,${thumbnailJpegBase64}`;
  return resolveGame(name, process)?.thumb ?? null;
}
