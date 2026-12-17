#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone)]
pub struct EncodedFrame {
    pub jpeg: Vec<u8>,
    pub pts_ms: u64,
    pub width: u32,
    pub height: u32,
}
