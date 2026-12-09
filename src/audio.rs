use crate::{
    codec::{
        CodecBackend,
        ffmpeg_pipe::{checked, ffmpeg},
    },
    schema::{AssetKind, Timeline},
};
use std::path::Path;
pub const SAMPLE_RATE: u32 = 48000;
pub const WINDOW_FRAMES: usize = 96_000;
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixStats {
    pub windows: u64,
    pub frames: u64,
    pub peak_buffer_bytes: usize,
}
pub fn mix_to_wav(
    t: &Timeline,
    codec: &mut impl CodecBackend,
    path: &Path,
) -> anyhow::Result<MixStats> {
    let total = (t.duration_ms() as u128 * SAMPLE_RATE as u128).div_ceil(1000) as u64;
    let mut writer = hound::WavWriter::create(
        path,
        hound::WavSpec {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )?;
    let mut stats = MixStats {
        windows: 0,
        frames: total,
        peak_buffer_bytes: 0,
    };
    for start in (0..total).step_by(WINDOW_FRAMES) {
        let size = (total - start).min(WINDOW_FRAMES as u64) as usize;
        let mut mix = vec![0.0_f32; size * 2];
        stats.peak_buffer_bytes = stats.peak_buffer_bytes.max(mix.capacity() * 4);
        for c in &t.clips {
            if c.volume == 0.0 || !t.tracks.iter().any(|tr| tr.id == c.track_id && !tr.muted) {
                continue;
            }
            let Some(asset) = t.assets.iter().find(|a| {
                a.id == c.asset_id && matches!(a.kind, AssetKind::Video | AssetKind::Audio)
            }) else {
                continue;
            };
            let clip_start = c.timeline_start_ms * SAMPLE_RATE as u64 / 1000;
            let length =
                ((c.source_out_ms - c.source_in_ms) as f64 * SAMPLE_RATE as f64 / 1000.0 / c.speed)
                    .ceil() as u64;
            let lo = start.max(clip_start);
            let hi = (start + size as u64).min(clip_start + length);
            if hi <= lo {
                continue;
            }
            let first = c.source_in_ms as f64 * 48.0 + (lo - clip_start) as f64 * c.speed;
            let source_start = first.floor() as u64;
            let source_count = (((hi - lo) as f64 * c.speed).ceil() as usize) + 2;
            let source =
                codec.decode_audio_window(&t.asset_path(asset), source_start, source_count)?;
            stats.peak_buffer_bytes = stats
                .peak_buffer_bytes
                .max(mix.capacity() * 4 + source.capacity() * 4);
            let fade = (t.audio.cut_crossfade_ms * 48).min(length / 2);
            for dest in lo..hi {
                let clip_i = dest - clip_start;
                let position =
                    c.source_in_ms as f64 * 48.0 + clip_i as f64 * c.speed - source_start as f64;
                let n = position.floor() as usize;
                let fraction = (position - n as f64) as f32;
                let gain = c.volume as f32
                    * if fade == 0 {
                        1.0
                    } else {
                        (clip_i as f32 / fade as f32)
                            .min((length - 1 - clip_i) as f32 / fade as f32)
                            .min(1.0)
                    };
                for ch in 0..2 {
                    let a = source.get(n * 2 + ch).copied().unwrap_or(0.0);
                    let b = source.get((n + 1) * 2 + ch).copied().unwrap_or(a);
                    mix[(dest - start) as usize * 2 + ch] += (a + (b - a) * fraction) * gain;
                }
            }
        }
        for sample in mix {
            writer.write_sample(sample)?;
        }
        stats.windows += 1;
    }
    writer.finalize()?;
    Ok(stats)
}
pub fn write_wav(path: &Path, samples: &[f32]) -> anyhow::Result<()> {
    let mut w = hound::WavWriter::create(
        path,
        hound::WavSpec {
            channels: 2,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )?;
    for &s in samples {
        w.write_sample(s)?;
    }
    w.finalize()?;
    Ok(())
}
pub fn normalize(input: &Path, output: &Path, target: f64) -> anyhow::Result<serde_json::Value> {
    let filter = format!("loudnorm=I={target}:TP=-1.0:LRA=11:print_format=json");
    let first = checked(
        ffmpeg()
            .args(["-v", "info", "-i"])
            .arg(input)
            .args(["-af", &filter, "-f", "null", "-"])
            .output()?,
    )?;
    let text = String::from_utf8_lossy(&first.stderr);
    let start = text
        .rfind('{')
        .ok_or_else(|| anyhow::anyhow!("Missing loudnorm measurement"))?;
    let end = text
        .rfind('}')
        .ok_or_else(|| anyhow::anyhow!("Incomplete loudnorm report"))?;
    let stats: serde_json::Value = serde_json::from_str(&text[start..=end])?;
    if stats["input_i"].as_str().is_some_and(|v| v == "-inf") {
        std::fs::copy(input, output)?;
        return Ok(stats);
    }
    let filter = format!(
        "loudnorm=I={target}:TP=-1.0:LRA=11:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true:print_format=json",
        stats["input_i"].as_str().unwrap_or("-70"),
        stats["input_tp"].as_str().unwrap_or("-70"),
        stats["input_lra"].as_str().unwrap_or("0"),
        stats["input_thresh"].as_str().unwrap_or("-70"),
        stats["target_offset"].as_str().unwrap_or("0")
    );
    checked(
        ffmpeg()
            .args(["-y", "-v", "error", "-i"])
            .arg(input)
            .args([
                "-af",
                &filter,
                "-ar",
                "48000",
                "-ac",
                "2",
                "-c:a",
                "pcm_f32le",
            ])
            .arg(output)
            .output()?,
    )?;
    Ok(stats)
}
