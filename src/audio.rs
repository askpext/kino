use crate::{
    codec::{
        CodecBackend,
        ffmpeg_pipe::{checked, ffmpeg},
    },
    schema::{AssetKind, Timeline},
};
use std::{collections::HashMap, path::Path};
pub const SAMPLE_RATE: u32 = 48000;
pub fn mix(t: &Timeline, codec: &mut impl CodecBackend) -> anyhow::Result<Vec<f32>> {
    let frames = (t.duration_ms() as u128 * SAMPLE_RATE as u128).div_ceil(1000);
    anyhow::ensure!(
        frames <= usize::MAX as u128 / 8,
        "Audio duration is too large"
    );
    let mut out = Vec::new();
    out.try_reserve_exact(frames as usize * 2)?;
    out.resize(frames as usize * 2, 0.0);
    let mut sources = HashMap::new();
    for c in &t.clips {
        if c.volume == 0.0 || !t.tracks.iter().any(|a| a.id == c.track_id && !a.muted) {
            continue;
        }
        let Some(a) = t
            .assets
            .iter()
            .find(|a| a.id == c.asset_id && a.kind != AssetKind::Image)
        else {
            continue;
        };
        if !sources.contains_key(&a.id) {
            sources.insert(a.id.clone(), codec.decode_audio(&t.asset_path(a))?);
        }
        let src = &sources[&a.id];
        let start = (c.timeline_start_ms as u128 * SAMPLE_RATE as u128 / 1000) as usize;
        let length =
            ((c.source_out_ms - c.source_in_ms) as f64 * SAMPLE_RATE as f64 / 1000.0 / c.speed)
                .ceil() as usize;
        let fade =
            (t.audio.cut_crossfade_ms as usize * SAMPLE_RATE as usize / 1000).min(length / 2);
        for i in 0..length.min(out.len() / 2 - start) {
            let pos = c.source_in_ms as f64 * SAMPLE_RATE as f64 / 1000.0 + i as f64 * c.speed;
            let n = pos.floor() as usize;
            if n >= src.len() / 2 {
                continue;
            }
            let f = (pos - n as f64) as f32;
            let gain = c.volume as f32
                * if fade == 0 {
                    1.0
                } else {
                    (i as f32 / fade as f32)
                        .min((length - 1 - i) as f32 / fade as f32)
                        .min(1.0)
                };
            for ch in 0..2 {
                let s0 = src.get(n * 2 + ch).copied().unwrap_or(0.0);
                let s1 = src.get((n + 1) * 2 + ch).copied().unwrap_or(s0);
                out[(start + i) * 2 + ch] += (s0 + (s1 - s0) * f) * gain;
            }
        }
    }
    Ok(out)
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
