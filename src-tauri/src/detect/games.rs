use std::path::Path;

pub struct KnownGame {
    pub exe: &'static str,
    pub name: &'static str,
    pub color: &'static str,
    pub slug: &'static str,
    pub steam_app_id: Option<u32>,
}

pub const KNOWN_GAMES: &[KnownGame] = &[
    KnownGame { exe: "cs2", name: "Counter-Strike 2", color: "#f3a11a", slug: "cs2", steam_app_id: Some(730) },
    KnownGame { exe: "csgo", name: "Counter-Strike 2", color: "#f3a11a", slug: "cs2", steam_app_id: Some(730) },
    KnownGame { exe: "valorant-win64-shipping", name: "VALORANT", color: "#ff4655", slug: "valorant", steam_app_id: None },
    KnownGame { exe: "valorant", name: "VALORANT", color: "#ff4655", slug: "valorant", steam_app_id: None },
    KnownGame { exe: "league of legends", name: "League of Legends", color: "#c8aa6e", slug: "lol", steam_app_id: None },
    KnownGame { exe: "leagueclient", name: "League of Legends", color: "#c8aa6e", slug: "lol", steam_app_id: None },
    KnownGame { exe: "fortniteclient-win64-shipping", name: "Fortnite", color: "#9d4dff", slug: "fortnite", steam_app_id: None },
    KnownGame { exe: "overwatch", name: "Overwatch 2", color: "#f99e1a", slug: "ow2", steam_app_id: Some(2357570) },
    KnownGame { exe: "ow2", name: "Overwatch 2", color: "#f99e1a", slug: "ow2", steam_app_id: Some(2357570) },
    KnownGame { exe: "r5apex", name: "Apex Legends", color: "#da292a", slug: "apex", steam_app_id: Some(1172470) },
    KnownGame { exe: "gta5", name: "Grand Theft Auto V", color: "#6cc24a", slug: "gtav", steam_app_id: Some(271590) },
    KnownGame { exe: "gtav", name: "Grand Theft Auto V", color: "#6cc24a", slug: "gtav", steam_app_id: Some(271590) },
    KnownGame { exe: "eldenring", name: "Elden Ring", color: "#c9a227", slug: "elden-ring", steam_app_id: Some(1245620) },
    KnownGame { exe: "witcher3", name: "The Witcher 3", color: "#d4a017", slug: "witcher3", steam_app_id: Some(292030) },
    KnownGame { exe: "cyberpunk2077", name: "Cyberpunk 2077", color: "#fcee0a", slug: "cyberpunk", steam_app_id: Some(1091500) },
    KnownGame { exe: "dota2", name: "Dota 2", color: "#c23c2a", slug: "dota2", steam_app_id: Some(570) },
    KnownGame { exe: "minecraft", name: "Minecraft", color: "#62b347", slug: "minecraft", steam_app_id: None },
    KnownGame { exe: "javaw", name: "Minecraft", color: "#62b347", slug: "minecraft", steam_app_id: None },
    KnownGame { exe: "rocketleague", name: "Rocket League", color: "#3b9eff", slug: "rocket-league", steam_app_id: Some(252950) },
    KnownGame { exe: "destiny2", name: "Destiny 2", color: "#7ec8ff", slug: "destiny2", steam_app_id: Some(1085660) },
    KnownGame { exe: "wow", name: "World of Warcraft", color: "#f8b700", slug: "wow", steam_app_id: None },
    KnownGame { exe: "wowclassic", name: "World of Warcraft", color: "#f8b700", slug: "wow", steam_app_id: None },
    KnownGame { exe: "hearthstone", name: "Hearthstone", color: "#c9a227", slug: "hearthstone", steam_app_id: None },
    KnownGame { exe: "starfield", name: "Starfield", color: "#6ea8ff", slug: "starfield", steam_app_id: Some(1716740) },
    KnownGame { exe: "helldivers2", name: "Helldivers 2", color: "#ffcc00", slug: "helldivers2", steam_app_id: Some(553850) },
    KnownGame { exe: "palworld-win64-shipping", name: "Palworld", color: "#6ad1ff", slug: "palworld", steam_app_id: Some(1623730) },
    KnownGame { exe: "deadbydaylight-win64-shipping", name: "Dead by Daylight", color: "#ff3b3b", slug: "dbd", steam_app_id: Some(381210) },
    KnownGame { exe: "rainbowsix", name: "Rainbow Six Siege", color: "#ffc107", slug: "r6", steam_app_id: Some(359550) },
    KnownGame { exe: "fifa", name: "EA Sports FC", color: "#00c1b6", slug: "fc", steam_app_id: Some(2669320) },
    KnownGame { exe: "fc25", name: "EA Sports FC", color: "#00c1b6", slug: "fc", steam_app_id: Some(2669320) },
    KnownGame { exe: "cod", name: "Call of Duty", color: "#b4ff39", slug: "cod", steam_app_id: Some(1938090) },
    KnownGame { exe: "modernwarfare", name: "Call of Duty", color: "#b4ff39", slug: "cod", steam_app_id: Some(1938090) },
    KnownGame { exe: "warzone", name: "Call of Duty", color: "#b4ff39", slug: "cod", steam_app_id: Some(1938090) },
    KnownGame { exe: "pubg", name: "PUBG", color: "#f2a900", slug: "pubg", steam_app_id: Some(578080) },
    KnownGame { exe: "tslgame", name: "PUBG", color: "#f2a900", slug: "pubg", steam_app_id: Some(578080) },
    KnownGame { exe: "robloxplayerbeta", name: "Roblox", color: "#e2231a", slug: "roblox", steam_app_id: None },
    KnownGame { exe: "osu!", name: "osu!", color: "#ff66aa", slug: "osu", steam_app_id: None },
    KnownGame { exe: "hl2", name: "Half-Life 2", color: "#ff6a00", slug: "hl2", steam_app_id: Some(220) },
    KnownGame { exe: "left4dead2", name: "Left 4 Dead 2", color: "#c0392b", slug: "l4d2", steam_app_id: Some(550) },
    KnownGame { exe: "terraria", name: "Terraria", color: "#5dade2", slug: "terraria", steam_app_id: Some(105600) },
    KnownGame { exe: "stardew valley", name: "Stardew Valley", color: "#f4d03f", slug: "stardew", steam_app_id: Some(413150) },
    KnownGame { exe: "hades", name: "Hades", color: "#e74c3c", slug: "hades", steam_app_id: Some(1145360) },
    KnownGame { exe: "baldursgate3", name: "Baldur's Gate 3", color: "#c9a227", slug: "bg3", steam_app_id: Some(1086940) },
    KnownGame { exe: "bg3", name: "Baldur's Gate 3", color: "#c9a227", slug: "bg3", steam_app_id: Some(1086940) },
    KnownGame { exe: "bg3_dx11", name: "Baldur's Gate 3", color: "#c9a227", slug: "bg3", steam_app_id: Some(1086940) },
];

pub const EXCLUDED_PROCESSES: &[&str] = &[
    "explorer",
    "searchhost",
    "shellexperiencehost",
    "applicationframehost",
    "textinputhost",
    "dwm",
    "taskmgr",
    "systemsettings",
    "startmenuexperiencehost",
    "lockapp",
    "runtimebroker",
    "sihost",
    "chrome",
    "msedge",
    "firefox",
    "brave",
    "opera",
    "discord",
    "slack",
    "teams",
    "outlook",
    "spotify",
    "code",
    "cursor",
    "devenv",
    "windowsterminal",
    "powershell",
    "cmd",
    "notepad",
    "steam",
    "steamwebhelper",
    "gameoverlayui",
    "steamerrorreporter",
    "epicgameslauncher",
    "epicwebhelper",
    "origin",
    "eadesktop",
    "battle.net",
    "agent",
    "game-capture",
    "game_capture",
];

pub const GAME_WINDOW_CLASSES: &[&str] = &[
    "UnityWndClass",
    "UnrealWindow",
    "SDL_app",
    "GLFW30",
    "RiotWindowClass",
    "RCLIENT",
    "TankWindowClass",
    "CryENGINE",
];

pub fn lookup_known(exe_stem: &str) -> Option<&'static KnownGame> {
    let key = exe_stem.to_lowercase();
    KNOWN_GAMES.iter().find(|g| g.exe == key)
}

pub fn resolve(name: &str, process: &str) -> Option<&'static KnownGame> {
    let stem = Path::new(process)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if let Some(hit) = lookup_known(&stem) {
        return Some(hit);
    }
    let n = name.trim().to_lowercase();
    if n.is_empty() {
        return None;
    }
    KNOWN_GAMES
        .iter()
        .find(|g| g.name.eq_ignore_ascii_case(name) || n.contains(&g.name.to_lowercase()))
}

pub fn is_excluded(exe_stem: &str) -> bool {
    let key = exe_stem.to_lowercase();
    EXCLUDED_PROCESSES.iter().any(|p| key == *p || key.starts_with(p))
}

pub fn steam_folder_name(path: &str) -> Option<String> {
    let lower = path.replace('/', "\\").to_lowercase();
    let marker = "steamapps\\common\\";
    let idx = lower.find(marker)?;
    let rest = &path[idx + marker.len()..];
    let folder = rest.split(['\\', '/']).next().unwrap_or(rest).trim();
    if folder.is_empty() {
        None
    } else {
        Some(folder.to_string())
    }
}

pub fn store_source(path: &str) -> Option<&'static str> {
    let lower = path.replace('/', "\\").to_lowercase();
    if lower.contains("steamapps\\common\\") {
        Some("steam")
    } else if lower.contains("\\epic games\\") || lower.contains("\\epicgames\\") {
        Some("epic")
    } else if lower.contains("\\xboxgames\\") {
        Some("xbox")
    } else if lower.contains("\\riot games\\") {
        Some("riot")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_and_known_heuristics() {
        assert_eq!(
            steam_folder_name(
                r"C:\Program Files (x86)\Steam\steamapps\common\Elden Ring\eldenring.exe"
            )
            .as_deref(),
            Some("Elden Ring")
        );
        assert_eq!(store_source(r"D:\Epic Games\Fortnite\Fortnite.exe"), Some("epic"));
        assert!(lookup_known("cs2").is_some());
        assert_eq!(resolve("VALORANT", "VALORANT-Win64-Shipping.exe").unwrap().slug, "valorant");
        assert_eq!(resolve("Elden Ring", "eldenring.exe").unwrap().steam_app_id, Some(1245620));
        assert!(is_excluded("chrome"));
        assert!(!is_excluded("cs2"));
        assert!(GAME_WINDOW_CLASSES.contains(&"UnrealWindow"));
    }
}
