export type CatalogGame = {
  slug: string;
  name: string;
  color: string;
  steamAppId?: number;
  processes: string[];
};

export const CATALOG: CatalogGame[] = [
  { slug: "cs2", name: "Counter-Strike 2", color: "#f3a11a", steamAppId: 730, processes: ["cs2", "csgo"] },
  { slug: "valorant", name: "VALORANT", color: "#ff4655", processes: ["valorant-win64-shipping", "valorant"] },
  { slug: "lol", name: "League of Legends", color: "#c8aa6e", processes: ["league of legends", "leagueclient"] },
  { slug: "fortnite", name: "Fortnite", color: "#9d4dff", processes: ["fortniteclient-win64-shipping"] },
  { slug: "ow2", name: "Overwatch 2", color: "#f99e1a", steamAppId: 2357570, processes: ["overwatch", "ow2"] },
  { slug: "apex", name: "Apex Legends", color: "#da292a", steamAppId: 1172470, processes: ["r5apex"] },
  { slug: "gtav", name: "Grand Theft Auto V", color: "#6cc24a", steamAppId: 271590, processes: ["gta5", "gtav"] },
  { slug: "elden-ring", name: "Elden Ring", color: "#c9a227", steamAppId: 1245620, processes: ["eldenring"] },
  { slug: "witcher3", name: "The Witcher 3", color: "#d4a017", steamAppId: 292030, processes: ["witcher3"] },
  { slug: "cyberpunk", name: "Cyberpunk 2077", color: "#fcee0a", steamAppId: 1091500, processes: ["cyberpunk2077"] },
  { slug: "dota2", name: "Dota 2", color: "#c23c2a", steamAppId: 570, processes: ["dota2"] },
  { slug: "minecraft", name: "Minecraft", color: "#62b347", processes: ["minecraft", "javaw"] },
  { slug: "rocket-league", name: "Rocket League", color: "#3b9eff", steamAppId: 252950, processes: ["rocketleague"] },
  { slug: "destiny2", name: "Destiny 2", color: "#7ec8ff", steamAppId: 1085660, processes: ["destiny2"] },
  { slug: "wow", name: "World of Warcraft", color: "#f8b700", processes: ["wow", "wowclassic"] },
  { slug: "hearthstone", name: "Hearthstone", color: "#c9a227", processes: ["hearthstone"] },
  { slug: "starfield", name: "Starfield", color: "#6ea8ff", steamAppId: 1716740, processes: ["starfield"] },
  { slug: "helldivers2", name: "Helldivers 2", color: "#ffcc00", steamAppId: 553850, processes: ["helldivers2"] },
  { slug: "palworld", name: "Palworld", color: "#6ad1ff", steamAppId: 1623730, processes: ["palworld-win64-shipping"] },
  { slug: "dbd", name: "Dead by Daylight", color: "#ff3b3b", steamAppId: 381210, processes: ["deadbydaylight-win64-shipping"] },
  { slug: "r6", name: "Rainbow Six Siege", color: "#ffc107", steamAppId: 359550, processes: ["rainbowsix"] },
  { slug: "fc", name: "EA Sports FC", color: "#00c1b6", steamAppId: 2669320, processes: ["fifa", "fc25"] },
  { slug: "cod", name: "Call of Duty", color: "#b4ff39", steamAppId: 1938090, processes: ["cod", "modernwarfare", "warzone"] },
  { slug: "pubg", name: "PUBG", color: "#f2a900", steamAppId: 578080, processes: ["pubg", "tslgame"] },
  { slug: "roblox", name: "Roblox", color: "#e2231a", processes: ["robloxplayerbeta"] },
  { slug: "osu", name: "osu!", color: "#ff66aa", processes: ["osu!"] },
  { slug: "hl2", name: "Half-Life 2", color: "#ff6a00", steamAppId: 220, processes: ["hl2"] },
  { slug: "l4d2", name: "Left 4 Dead 2", color: "#c0392b", steamAppId: 550, processes: ["left4dead2"] },
  { slug: "terraria", name: "Terraria", color: "#5dade2", steamAppId: 105600, processes: ["terraria"] },
  { slug: "stardew", name: "Stardew Valley", color: "#f4d03f", steamAppId: 413150, processes: ["stardew valley"] },
  { slug: "hades", name: "Hades", color: "#e74c3c", steamAppId: 1145360, processes: ["hades"] },
  { slug: "bg3", name: "Baldur's Gate 3", color: "#c9a227", steamAppId: 1086940, processes: ["baldursgate3", "bg3", "bg3_dx11"] },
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
  _name?: string | null,
  _process?: string | null,
  iconPngBase64?: string | null,
) {
  if (iconPngBase64) return `data:image/png;base64,${iconPngBase64}`;
  return null;
}

export function clipThumbSrc(
  _name?: string | null,
  _process?: string | null,
  thumbnailJpegBase64?: string | null,
) {
  if (thumbnailJpegBase64) return `data:image/jpeg;base64,${thumbnailJpegBase64}`;
  return null;
}
