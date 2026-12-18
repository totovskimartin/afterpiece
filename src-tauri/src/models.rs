use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub resolution: String,
    pub fps: u32,
    pub quality: String,
    pub save_folder: String,
    pub microphone: bool,
    #[serde(default)]
    pub hotkeys: Hotkeys,
    #[serde(default = "default_true")]
    pub start_with_windows: bool,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    /// "h264" (plays everywhere) or "hevc" (smaller files).
    #[serde(default = "default_codec")]
    pub codec: String,
    /// "game": only the locked game's sound. "system": everything playing.
    #[serde(default = "default_audio_source")]
    pub audio_source: String,
    /// Also store the game and the microphone on tracks of their own.
    #[serde(default)]
    pub separate_audio_tracks: bool,
}

fn default_true() -> bool {
    true
}

fn default_codec() -> String {
    "h264".into()
}

fn default_audio_source() -> String {
    "game".into()
}

impl Settings {
    pub fn jpeg_quality(&self) -> u8 {
        match self.quality.as_str() {
            "low" => 52,
            "high" => 90,
            _ => 75,
        }
    }

    pub fn quality_level(&self) -> u8 {
        match self.quality.as_str() {
            "low" => 0,
            "high" => 2,
            _ => 1,
        }
    }

    /// Bitrate for re-encoding a trimmed 1080p clip at this quality.
    pub fn video_bitrate(&self) -> u32 {
        self.video_options().bitrate(1920, 1080)
    }

    /// The largest picture to record. Captures are scaled down to fit, never
    /// up; "native" keeps the game's own size, up to 4K.
    pub fn target_size(&self) -> (u32, u32) {
        match self.resolution.as_str() {
            "1280x720" => (1280, 720),
            "1600x900" => (1600, 900),
            "1920x1080" => (1920, 1080),
            "2560x1440" => (2560, 1440),
            _ => (3840, 2160),
        }
    }

    pub fn fps_clamped(&self) -> u32 {
        match self.fps {
            30 => 30,
            120 => 120,
            144 => 144,
            _ => 60,
        }
    }

    pub fn video_options(&self) -> crate::capture::video::VideoOptions {
        let (max_w, max_h) = self.target_size();
        crate::capture::video::VideoOptions {
            fps: self.fps_clamped(),
            quality: self.quality_level(),
            codec: crate::capture::video::Codec::from_setting(&self.codec),
            max_w,
            max_h,
            jpeg_quality: self.jpeg_quality(),
        }
    }

    pub fn game_audio_only(&self) -> bool {
        self.audio_source != "system"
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "HotkeysFile", into = "HotkeysFile")]
pub struct Hotkeys {
    pub save: String,
    pub seconds: u32,
    pub save_again: String,
    pub again_seconds: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HotkeysFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    save: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seconds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    save15: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    save30: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    save60: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    save_again: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    again_seconds: Option<u32>,
}

pub fn clip_seconds(seconds: u32) -> u32 {
    match seconds {
        30 => 30,
        60 => 60,
        120 => 120,
        _ => 15,
    }
}

impl From<HotkeysFile> for Hotkeys {
    fn from(file: HotkeysFile) -> Self {
        let save = file
            .save
            .filter(|value| !value.trim().is_empty())
            .or(file.save15.filter(|value| !value.trim().is_empty()))
            .unwrap_or_else(|| "F8".into());
        let seconds = clip_seconds(file.seconds.unwrap_or(15));
        let again_seconds = clip_seconds(file.again_seconds.unwrap_or(if seconds == 15 { 60 } else { 15 }));
        let save_again = file
            .save_again
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                if save.eq_ignore_ascii_case("alt+KeyD") {
                    "alt+KeyA".into()
                } else {
                    "alt+KeyD".into()
                }
            });
        Self {
            save,
            seconds,
            save_again,
            again_seconds,
        }
    }
}

impl From<Hotkeys> for HotkeysFile {
    fn from(hotkeys: Hotkeys) -> Self {
        Self {
            save: Some(hotkeys.save),
            seconds: Some(clip_seconds(hotkeys.seconds)),
            save15: None,
            save30: None,
            save60: None,
            save_again: Some(hotkeys.save_again),
            again_seconds: Some(clip_seconds(hotkeys.again_seconds)),
        }
    }
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            save: "F8".into(),
            seconds: 15,
            save_again: "alt+KeyD".into(),
            again_seconds: 60,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSource {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub detail: String,
    pub hwnd: u64,
    pub origin_x: i32,
    pub origin_y: i32,
    #[serde(default)]
    pub icon_png_base64: Option<String>,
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
    #[serde(default)]
    pub recording: bool,
    #[serde(default)]
    pub recording_secs: u32,
    #[serde(default)]
    pub capture_target: Option<CaptureSource>,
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
    /// `Some(0)` means the sibling `.jpg` is the clip's first frame.
    #[serde(default)]
    pub thumbnail_frame: Option<u32>,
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
