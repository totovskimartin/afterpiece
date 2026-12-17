use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub resolution: String,
    pub fps: u32,
    pub quality: String,
    pub save_folder: String,
    pub microphone: bool,
}

impl Settings {
    pub fn jpeg_quality(&self) -> u8 {
        match self.quality.as_str() {
            "low" => 52,
            "high" => 90,
            _ => 75,
        }
    }

    pub fn target_size(&self, src_w: u32, src_h: u32) -> (u32, u32) {
        let even = |n: u32| n.max(2) & !1;
        match self.resolution.as_str() {
            "1280x720" => (1280, 720),
            "1600x900" => (1600, 900),
            "1920x1080" => (1920, 1080),
            "2560x1440" => (2560, 1440),
            _ => {
                let (mut w, mut h) = (src_w, src_h);
                const MAX_W: u32 = 1920;
                if w > MAX_W && w > 0 {
                    h = (h as u64 * MAX_W as u64 / w as u64) as u32;
                    w = MAX_W;
                }
                (even(w), even(h))
            }
        }
    }

    pub fn fps_clamped(&self) -> u32 {
        match self.fps {
            60 => 60,
            _ => 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameInfo {
    pub name: String,
    pub process: String,
    pub exe_path: String,
    pub pid: u32,
    pub hwnd: u64,
    pub source: String,
    pub color: String,
    pub icon_png_base64: Option<String>,
    pub is_game: bool,
    #[serde(default)]
    pub steam_app_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hotkeys {
    pub save15: String,
    pub save30: String,
    pub save60: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            save15: "F8".into(),
            save30: "F9".into(),
            save60: "F10".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub platform: String,
    pub capture_backend: String,
    pub wgc_available: bool,
    pub buffer_seconds: f64,
    pub buffer_max_seconds: f64,
    pub fps_actual: f64,
    pub capturing: bool,
    pub microphone_active: bool,
    pub last_error: Option<String>,
    pub game: Option<GameInfo>,
    pub hotkeys: Hotkeys,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub path: String,
    pub game: String,
    pub process: String,
    pub duration_secs: u32,
    pub created_at: String,
    pub resolution: String,
    pub fps: u32,
    pub quality: String,
    pub microphone: bool,
    pub color: String,
    pub icon_png_base64: Option<String>,
    pub bytes: u64,
    #[serde(default)]
    pub thumbnail_path: Option<String>,
    #[serde(default)]
    pub thumbnail_jpeg_base64: Option<String>,
    #[serde(default)]
    pub steam_app_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSaved {
    pub recording: Recording,
    pub requested_secs: u32,
    pub via: String,
}
