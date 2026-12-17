use anyhow::Result;

use crate::models::GameInfo;

use super::encoder;
use super::frame::{EncodedFrame, Frame};

pub trait FrameSource: Send {
    fn backend_name(&self) -> &'static str;
    fn grab(&mut self, target: Option<&GameInfo>) -> Result<Option<Frame>>;

    fn grab_compressed(
        &mut self,
        target: Option<&GameInfo>,
        _fps: u32,
        jpeg_quality: u8,
        _bitrate: u32,
        _max_w: u32,
        _max_h: u32,
        pts_ms: u64,
    ) -> Result<Option<EncodedFrame>> {
        let Some(frame) = self.grab(target)? else {
            return Ok(None);
        };
        encoder::encode_frame(&frame, frame.width, frame.height, jpeg_quality, pts_ms).map(Some)
    }
}

pub fn create_source() -> Box<dyn FrameSource> {
    #[cfg(windows)]
    {
        match super::dxgi::DxgiSource::open() {
            Ok(src) => return Box::new(src),
            Err(err) => {
                eprintln!("DXGI capture unavailable ({err}); using synthetic frames");
            }
        }
    }
    Box::new(super::stub::StubSource::new())
}
