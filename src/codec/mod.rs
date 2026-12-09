pub mod ffmpeg_pipe;
use image::RgbaImage;
use std::{path::Path, sync::Arc};
pub trait VideoDecoder {
    fn decode_frame(
        &mut self,
        path: &Path,
        timestamp_ms: u64,
        max_size: (u32, u32),
    ) -> anyhow::Result<Arc<RgbaImage>>;
}
pub trait VideoEncoder {
    fn write_frame(&mut self, rgba: &RgbaImage) -> anyhow::Result<()>;
    fn finish(&mut self) -> anyhow::Result<()>;
}
pub trait CodecBackend: VideoDecoder {
    fn decode_audio_window(
        &mut self,
        path: &Path,
        start_sample: u64,
        frames: usize,
    ) -> anyhow::Result<Vec<f32>>;
    fn probe(&mut self, path: &Path) -> anyhow::Result<serde_json::Value>;
}
