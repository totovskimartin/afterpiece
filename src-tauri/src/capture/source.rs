use anyhow::Result;

use crate::models::GameInfo;

use super::frame::Frame;

pub trait FrameSource: Send {
    fn backend_name(&self) -> &'static str;
    fn grab(&mut self, target: Option<&GameInfo>) -> Result<Option<Frame>>;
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
