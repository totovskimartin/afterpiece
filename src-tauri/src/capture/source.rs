use anyhow::Result;

use crate::models::GameInfo;

use super::encoder;
use super::frame::{EncodedFrame, Frame};
use super::video::VideoOptions;

pub trait FrameSource: Send {
    fn backend_name(&self) -> &'static str;
    fn grab(&mut self, target: Option<&GameInfo>) -> Result<Option<Frame>>;

    /// Called between frames: take in whatever has arrived meanwhile, so the
    /// newest picture is ready when the next frame is due.
    fn idle(&mut self) {}

    /// Something about the capture the user should know (a game that only
    /// gives a black picture, say), or `None` when all is well.
    fn notice(&self) -> Option<String> {
        None
    }

    /// The next frame, encoded. `pts_ms` is the time now on the app clock;
    /// a source that knows when its frame was drawn uses that instead.
    fn grab_compressed(
        &mut self,
        target: Option<&GameInfo>,
        options: &VideoOptions,
        pts_ms: u64,
    ) -> Result<Option<EncodedFrame>> {
        let Some(frame) = self.grab(target)? else {
            return Ok(None);
        };
        encoder::encode_frame(&frame, frame.width, frame.height, options.jpeg_quality, pts_ms).map(Some)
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
