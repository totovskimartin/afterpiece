//! How clips are encoded: frame rate, picture size, codec and bitrate, and the
//! clock every frame and audio sample is timed against.

/// Video codec for saved clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /// Plays everywhere.
    H264,
    /// About the same picture at roughly 65% of the size; needs a GPU that
    /// encodes it and a player that decodes it.
    Hevc,
}

impl Codec {
    pub fn from_setting(value: &str) -> Self {
        match value {
            "hevc" => Codec::Hevc,
            _ => Codec::H264,
        }
    }
}

/// Everything the capture source needs to know to encode a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoOptions {
    pub fps: u32,
    /// 0 = low, 1 = medium, 2 = high.
    pub quality: u8,
    pub codec: Codec,
    /// The largest picture to encode; bigger captures are scaled down to fit.
    pub max_w: u32,
    pub max_h: u32,
    /// For the JPEG fallback used when there is no hardware encoder.
    pub jpeg_quality: u8,
}

/// Highest bitrate any clip gets. The replay buffer lives in memory, so this
/// also bounds it: two minutes at 100 Mbit/s is 1.5 GB.
pub const MAX_BITRATE: u32 = 100_000_000;
const MIN_BITRATE: u32 = 4_000_000;

impl VideoOptions {
    /// Bitrate for a picture of this size at this frame rate. It follows the
    /// number of pixels per second, so 1440p and 4K get the bits they need
    /// instead of one fixed rate. Frames above 60 per second differ less from
    /// each other, so they cost less than proportionally more.
    pub fn bitrate(&self, width: u32, height: u32) -> u32 {
        let bits_per_pixel = match self.quality {
            0 => 0.08,
            1 => 0.14,
            _ => 0.22,
        };
        let fps = self.fps.max(1) as f64;
        let motion = 60.0 * (fps / 60.0).powf(0.75);
        let mut rate = bits_per_pixel * width as f64 * height as f64 * motion;
        if self.codec == Codec::Hevc {
            rate *= 0.65;
        }
        (rate as u32).clamp(MIN_BITRATE, MAX_BITRATE)
    }
}

/// One clock for video frames and audio, in milliseconds since the app
/// started. On Windows it is the performance counter, the same clock Windows
/// stamps captured frames with, so a frame's own time can be used directly.
pub mod clock {
    use std::sync::OnceLock;
    use std::time::Instant;

    struct Origin {
        at: Instant,
        /// The performance counter at `at`, in 100 ns units.
        #[cfg(windows)]
        qpc_100ns: i64,
    }

    fn origin() -> &'static Origin {
        static ORIGIN: OnceLock<Origin> = OnceLock::new();
        ORIGIN.get_or_init(|| Origin {
            at: Instant::now(),
            #[cfg(windows)]
            qpc_100ns: qpc_100ns(),
        })
    }

    pub fn now_ms() -> u64 {
        origin().at.elapsed().as_millis() as u64
    }

    #[cfg(windows)]
    fn frequency() -> i64 {
        static FREQ: OnceLock<i64> = OnceLock::new();
        *FREQ.get_or_init(|| {
            let mut freq = 0i64;
            unsafe {
                let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut freq);
            }
            freq.max(1)
        })
    }

    /// The performance counter now, in 100 ns units.
    #[cfg(windows)]
    pub fn qpc_100ns() -> i64 {
        let mut now = 0i64;
        unsafe {
            let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&mut now);
        }
        ticks_to_100ns(now)
    }

    /// Raw performance counter ticks (as in DXGI frame info) to 100 ns units.
    #[cfg(windows)]
    pub fn ticks_to_100ns(ticks: i64) -> i64 {
        (ticks as i128 * 10_000_000 / frequency() as i128) as i64
    }

    /// A time Windows stamped (100 ns units of the performance counter) on
    /// this clock. Times from before the app started count as its start; times
    /// that are not plausible (zero, or in the future) give `None`.
    #[cfg(windows)]
    pub fn ms_from_100ns(time: i64) -> Option<u64> {
        if time <= 0 {
            return None;
        }
        let now = qpc_100ns();
        if time > now + 10_000 {
            return None;
        }
        Some(((time - origin().qpc_100ns).max(0) / 10_000) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(fps: u32, quality: u8, codec: Codec) -> VideoOptions {
        VideoOptions {
            fps,
            quality,
            codec,
            max_w: 3840,
            max_h: 2160,
            jpeg_quality: 75,
        }
    }

    #[test]
    fn bitrate_follows_picture_size_and_frame_rate() {
        let high = options(60, 2, Codec::H264);
        let hd = high.bitrate(1920, 1080);
        assert!((25_000_000..30_000_000).contains(&hd), "1080p60 high = {hd}");
        assert!(high.bitrate(2560, 1440) > hd * 3 / 2);
        assert_eq!(high.bitrate(3840, 2160), MAX_BITRATE.min(high.bitrate(3840, 2160)));
        let fast = options(144, 2, Codec::H264).bitrate(1920, 1080);
        assert!(fast > hd && fast < hd * 2, "144 fps = {fast}");
        let hevc = options(60, 2, Codec::Hevc).bitrate(1920, 1080);
        assert!(hevc < hd);
        assert!(options(30, 0, Codec::H264).bitrate(640, 360) >= MIN_BITRATE);
    }

    #[cfg(windows)]
    #[test]
    fn windows_frame_times_land_on_the_app_clock() {
        let now = clock::now_ms();
        let stamped = clock::ms_from_100ns(clock::qpc_100ns()).unwrap();
        assert!(stamped.abs_diff(now) <= 2, "{stamped} vs {now}");
        assert_eq!(clock::ms_from_100ns(0), None);
        assert_eq!(clock::ms_from_100ns(clock::qpc_100ns() + 50_000_000), None);
    }
}
