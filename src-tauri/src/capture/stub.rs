use anyhow::Result;

use crate::models::GameInfo;

use super::frame::Frame;
use super::source::FrameSource;

pub struct StubSource {
    tick: u64,
}

impl StubSource {
    pub fn new() -> Self {
        Self { tick: 0 }
    }
}

impl FrameSource for StubSource {
    fn backend_name(&self) -> &'static str {
        "synthetic"
    }

    fn grab(&mut self, _target: Option<&GameInfo>) -> Result<Option<Frame>> {
        self.tick = self.tick.wrapping_add(1);
        let (width, height) = (1280u32, 720u32);
        let mut bgra = vec![0u8; width as usize * height as usize * 4];
        let bar = ((self.tick * 7) % width as u64) as u32;
        for y in 0..height {
            for x in 0..width {
                let i = ((y * width + x) * 4) as usize;
                let sky = 18 + (y / 24) as u8;
                bgra[i] = sky;
                bgra[i + 1] = 22 + (x / 40) as u8;
                bgra[i + 2] = 16;
                bgra[i + 3] = 255;
                if y > height - 80 {
                    bgra[i] = 28;
                    bgra[i + 1] = 34;
                    bgra[i + 2] = 24;
                }
                if x.abs_diff(bar) < 6 {
                    bgra[i] = 80;
                    bgra[i + 1] = 255;
                    bgra[i + 2] = 120;
                }
                if y > 40 && y < 48 && x > 40 && x < 200 {
                    bgra[i] = 40;
                    bgra[i + 1] = 220;
                    bgra[i + 2] = 90;
                }
            }
        }
        Ok(Some(Frame { width, height, bgra }))
    }
}
