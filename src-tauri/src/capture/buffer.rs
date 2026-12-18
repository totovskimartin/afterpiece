use std::collections::VecDeque;
use std::sync::Arc;

use super::frame::EncodedFrame;

const MAX_SECONDS: u64 = 120;

#[derive(Clone, Default)]
pub struct ReplayBuffer {
    frames: VecDeque<Arc<EncodedFrame>>,
}

impl ReplayBuffer {
    pub fn push(&mut self, frame: EncodedFrame) -> Arc<EncodedFrame> {
        // A clip has one picture size. When capture switches size (game window
        // to monitor, or a resolution change), start over from the new size.
        if self
            .frames
            .back()
            .is_some_and(|last| last.width != frame.width || last.height != frame.height)
        {
            self.frames.clear();
        }
        let frame = Arc::new(frame);
        self.frames.push_back(Arc::clone(&frame));
        self.trim();
        frame
    }

    pub fn trim(&mut self) {
        let Some(last) = self.frames.back() else {
            return;
        };
        let cutoff = last.pts_ms.saturating_sub(MAX_SECONDS * 1000);
        while self
            .frames
            .front()
            .is_some_and(|frame| frame.pts_ms < cutoff)
        {
            self.frames.pop_front();
        }
    }

    pub fn duration_ms(&self) -> u64 {
        match (self.frames.front(), self.frames.back()) {
            (Some(first), Some(last)) if last.pts_ms >= first.pts_ms => {
                last.pts_ms - first.pts_ms + 1
            }
            _ => 0,
        }
    }

    pub fn duration_secs(&self) -> f64 {
        self.duration_ms() as f64 / 1000.0
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn snapshot_last(&self, seconds: u32) -> Vec<Arc<EncodedFrame>> {
        let Some(last) = self.frames.back() else {
            return Vec::new();
        };
        let window_ms = seconds.max(1) as u64 * 1000;
        let cutoff = last.pts_ms.saturating_sub(window_ms);
        let mut frames: Vec<_> = self
            .frames
            .iter()
            .filter(|frame| frame.pts_ms >= cutoff)
            .cloned()
            .collect();
        // An H.264 clip has to start on a keyframe, so include the one just
        // before the window when the cutoff lands mid-GOP.
        if frames.first().is_some_and(|frame| !frame.h264.is_empty() && !frame.keyframe) {
            let start = frames[0].pts_ms;
            if let Some(key_at) = self.frames.iter().rposition(|frame| {
                frame.pts_ms < start && frame.keyframe && !frame.h264.is_empty()
            }) {
                let lead: Vec<_> = self
                    .frames
                    .iter()
                    .skip(key_at)
                    .take_while(|frame| frame.pts_ms < start)
                    .cloned()
                    .collect();
                frames.splice(0..0, lead);
            }
        }
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::frame::EncodedFrame;

    fn frame(pts_ms: u64) -> EncodedFrame {
        EncodedFrame {
            jpeg: vec![0xFF, 0xD8, 0xFF, 0xD9],
            h264: Vec::new(),
            hevc: false,
            keyframe: false,
            pts_ms,
            width: 16,
            height: 16,
        }
    }

    #[test]
    fn a_new_picture_size_starts_over() {
        let mut buf = ReplayBuffer::default();
        for i in 0..5 {
            buf.push(frame(i * 33));
        }
        let mut bigger = frame(200);
        bigger.width = 32;
        buf.push(bigger);
        assert_eq!(buf.len(), 1);
    }

    #[test]
    fn trims_to_two_minutes() {
        let mut buf = ReplayBuffer::default();
        for i in 0..150 {
            buf.push(frame(i * 1000));
        }
        assert!(buf.duration_secs() <= 120.5);
        assert!(buf.len() <= 121);
    }

    #[test]
    fn snapshot_last_fifteen() {
        let mut buf = ReplayBuffer::default();
        for i in 0..40 {
            buf.push(frame(i * 1000));
        }
        let clip = buf.snapshot_last(15);
        assert!(!clip.is_empty());
        let span = clip.last().unwrap().pts_ms - clip.first().unwrap().pts_ms;
        assert!(span <= 15_000);
        assert!(span >= 14_000);
    }
}
