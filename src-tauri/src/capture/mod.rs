#[cfg(windows)]
pub mod aac;
pub mod audio;
pub mod avi;
pub mod buffer;
pub mod encoder;
pub mod engine;
pub mod frame;
#[cfg(windows)]
pub mod h264;
#[cfg(windows)]
mod watermark;
pub mod mp4;
pub mod pace;
pub mod phase;
pub mod source;
pub mod stub;
pub mod thumb;
#[cfg(windows)]
pub mod tonemap;
pub mod video;
#[cfg(windows)]
pub mod trim;
#[cfg(windows)]
pub mod wasapi;

#[cfg(windows)]
pub mod dxgi;
#[cfg(windows)]
pub mod wgc;

#[cfg(test)]
mod pipeline_tests {
    use super::*;
    use super::source::FrameSource;
    use std::sync::Arc;

    #[test]
    fn synthetic_frames_encode_into_avi() {
        let mut source = stub::StubSource::new();
        let mut buffer = buffer::ReplayBuffer::default();
        for i in 0..12u64 {
            let frame = source.grab(None).unwrap().unwrap();
            let encoded = encoder::encode_frame(&frame, 320, 180, 70, i * 33).unwrap();
            buffer.push(encoded);
        }
        let frames = buffer.snapshot_last(15);
        assert!(frames.len() >= 10);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.avi");
        let bytes = avi::write_mjpeg_avi(&path, &frames, 30, None).unwrap();
        assert!(bytes > 1000);
        let data = std::fs::read(&path).unwrap();
        assert_eq!(&data[0..4], b"RIFF");
        let still = &frames[frames.len() / 2];
        let thumb = encoder::thumbnail_jpeg(&still.jpeg, 480, 270).unwrap();
        assert!(thumb.starts_with(&[0xFF, 0xD8]));
        std::fs::write(dir.path().join("pipeline.jpg"), &thumb).unwrap();
        let _ = Arc::clone(&frames[0]);
    }
}
