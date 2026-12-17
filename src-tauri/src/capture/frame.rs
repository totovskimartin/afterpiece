#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone)]
pub struct EncodedFrame {
    pub jpeg: Vec<u8>,
    /// One encoded picture, Annex-B or length-prefixed. Empty for JPEG clips.
    pub h264: Vec<u8>,
    pub keyframe: bool,
    pub pts_ms: u64,
    pub width: u32,
    pub height: u32,
}
