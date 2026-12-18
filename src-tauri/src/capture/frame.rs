#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone)]
pub struct EncodedFrame {
    pub jpeg: Vec<u8>,
    /// One encoded picture (H.264 or HEVC), Annex-B. Empty for JPEG clips.
    pub h264: Vec<u8>,
    /// `h264` holds HEVC rather than H.264.
    pub hevc: bool,
    pub keyframe: bool,
    pub pts_ms: u64,
    pub width: u32,
    pub height: u32,
}
