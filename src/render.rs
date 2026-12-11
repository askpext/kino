use crate::{
    audio, cache,
    codec::{
        VideoEncoder,
        ffmpeg_pipe::{FfmpegEncoder, checked, ffmpeg, probe_file},
    },
    engine::Engine,
    schema::Timeline,
};
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderReport {
    pub chunks_total: u64,
    pub chunks_cached: u64,
    pub chunks_rendered: u64,
    pub elapsed_ms: u128,
    pub audio_peak_buffer_bytes: usize,
    pub encoder_used: String,
    pub output_path: PathBuf,
}
fn valid_chunk(path: &Path, t: &Timeline, frames: u64) -> bool {
    if !path.is_file() {
        return false;
    }
    let Ok(p) = probe_file(path) else {
        return false;
    };
    p["streams"].as_array().is_some_and(|streams| {
        streams.iter().any(|s| {
            s["codec_type"] == "video"
                && s["codec_name"] == "h264"
                && s["width"] == t.canvas.width
                && s["height"] == t.canvas.height
                && s["nb_frames"].as_str().and_then(|v| v.parse::<u64>().ok()) == Some(frames)
        })
    })
}
pub fn render(
    engine: &mut Engine,
    t: &Timeline,
    output: &Path,
    cache_dir: &Path,
    mut progress: impl FnMut(serde_json::Value),
) -> anyhow::Result<RenderReport> {
    let now = std::time::Instant::now();
    t.ensure_valid()?;
    anyhow::ensure!(
        t.canvas.width % 2 == 0 && t.canvas.height % 2 == 0,
        "H.264 requires even canvas dimensions"
    );
    anyhow::ensure!(
        cache::total_frames(t) > 0,
        "Cannot render an empty timeline"
    );
    std::fs::create_dir_all(cache_dir)?;
    let output = std::path::absolute(output)?;
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    for a in &t.assets {
        if a.svg_markup.is_some() {
            continue;
        }
        anyhow::ensure!(
            std::fs::canonicalize(t.asset_path(a))? != output
                && std::fs::canonicalize(t.asset_path(a))?
                    != std::fs::canonicalize(&output).unwrap_or(output.clone()),
            "Output cannot overwrite a source asset"
        );
    }
    let mut chosen = None;
    let encoders = engine.encoders.clone();
    let mut last_error = None;
    engine.codec.streaming_mode = true;
    for encoder in encoders {
        match video_chunks(engine, t, cache_dir, &encoder, &mut progress) {
            Ok(result) => {
                chosen = Some((encoder, result));
                break;
            }
            Err(e) => {
                progress(
                    json!({"stage":"encoderFallback","encoder":encoder,"message":format!("{e:#}")}),
                );
                last_error = Some(e);
            }
        }
    }
    engine.codec.streaming_mode = false;
    let (encoder, (paths, cached, rendered)) = chosen
        .ok_or_else(|| last_error.unwrap_or_else(|| anyhow::anyhow!("No available encoder")))?;
    if let Some(index) = engine.encoders.iter().position(|e| e == &encoder) {
        let selected = engine.encoders.remove(index);
        engine.encoders.insert(0, selected);
    }
    let work = tempfile::tempdir_in(cache_dir)?;
    let raw = work.path().join("mix.wav");
    let normalized = work.path().join("normalized.wav");
    progress(
        json!({"stage":"audio","chunksTotal":paths.len(),"chunksCached":cached,"chunksRendered":rendered}),
    );
    let audio_stats = audio::mix_to_wav(t, &mut engine.codec, &raw)?;
    if t.audio.normalize_mix {
        audio::normalize(&raw, &normalized, t.audio.target_lufs)?;
    } else {
        checked(
            ffmpeg()
                .args(["-y", "-v", "error", "-i"])
                .arg(&raw)
                .args([
                    "-af",
                    "alimiter=limit=0.95:level=false",
                    "-c:a",
                    "pcm_f32le",
                ])
                .arg(&normalized)
                .output()?,
        )?;
    }
    let concat = work.path().join("concat.txt");
    let mut list = String::new();
    for path in &paths {
        let s = std::fs::canonicalize(path)?
            .to_string_lossy()
            .replace('\\', "/");
        let s = s.strip_prefix("//?/").unwrap_or(&s).replace('\'', "'\\''");
        anyhow::ensure!(!s.contains(['\n', '\r']), "Cache path contains a newline");
        list.push_str(&format!("file '{s}'\n"));
    }
    std::fs::write(&concat, list)?;
    let final_temp = tempfile::Builder::new()
        .prefix(".kino-")
        .suffix(".mp4")
        .tempfile_in(cache_dir)?;
    checked(
        ffmpeg()
            .args(["-y", "-v", "error", "-f", "concat", "-safe", "0", "-i"])
            .arg(&concat)
            .arg("-i")
            .arg(&normalized)
            .args([
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-t",
                &format!("{:.9}", cache::total_frames(t) as f64 / t.canvas.fps as f64),
                "-movflags",
                "+faststart",
            ])
            .arg(final_temp.path())
            .output()?,
    )?;
    let probe = probe_file(final_temp.path())?;
    anyhow::ensure!(
        probe["streams"]
            .as_array()
            .is_some_and(|s| s.iter().any(|v| v["codec_type"] == "video")
                && s.iter().any(|v| v["codec_type"] == "audio")),
        "Rendered MP4 is missing a stream"
    );
    if let Err(e) = final_temp.persist(&output) {
        // Cross-volume publication cannot rename. Copy the completed final file
        // while keeping every intermediate in the selected cache.
        if e.error.kind() == std::io::ErrorKind::CrossesDevices
            || e.error.raw_os_error() == Some(17)
        {
            std::fs::copy(e.file.path(), &output)?;
        } else {
            return Err(e.error.into());
        }
    }
    let report = RenderReport {
        chunks_total: paths.len() as u64,
        chunks_cached: cached,
        chunks_rendered: rendered,
        elapsed_ms: now.elapsed().as_millis(),
        audio_peak_buffer_bytes: audio_stats.peak_buffer_bytes,
        encoder_used: encoder,
        output_path: output,
    };
    progress(json!({"stage":"complete","report":report}));
    Ok(report)
}
fn video_chunks(
    engine: &mut Engine,
    t: &Timeline,
    dir: &Path,
    encoder: &str,
    progress: &mut impl FnMut(serde_json::Value),
) -> anyhow::Result<(Vec<PathBuf>, u64, u64)> {
    let fps = t.canvas.fps.round() as u64;
    let total = cache::total_frames(t);
    let count = cache::chunk_count(t);
    let mut paths = vec![];
    let mut cached = 0;
    let mut rendered = 0;
    for index in 0..count {
        let start = index * fps * 2;
        let end = ((index + 1) * fps * 2).min(total);
        let key = blake3::hash(
            format!(
                "{}:{encoder}:{}:h264-yuv420p-gop2-no-b-v2:crf={}",
                cache::chunk_hash(t, index)?,
                engine.font_key,
                engine.export_crf
            )
            .as_bytes(),
        )
        .to_hex()
        .to_string();
        let path = dir.join(format!("{key}.mp4"));
        let hit = valid_chunk(&path, t, end - start);
        if hit {
            cached += 1;
        } else {
            let tmp = tempfile::Builder::new()
                .prefix(".chunk-")
                .suffix(".mp4")
                .tempfile_in(dir)?;
            let mut writer = FfmpegEncoder::with_quality(
                tmp.path(),
                t.canvas.width,
                t.canvas.height,
                t.canvas.fps,
                encoder,
                engine.export_crf,
            )?;
            for frame in start..end {
                let rgba =
                    engine.frame(t, cache::frame_timestamp(frame, t.canvas.fps), 1.0, false)?;
                writer.write_frame(&rgba)?;
            }
            writer.finish()?;
            anyhow::ensure!(
                valid_chunk(tmp.path(), t, end - start),
                "Encoder produced an invalid chunk {index}"
            );
            tmp.persist(&path).map_err(|e| e.error)?;
            rendered += 1;
        }
        paths.push(path);
        progress(
            json!({"stage":"video","chunkIndex":index,"chunksTotal":count,"chunksCached":cached,"chunksRendered":rendered,"cached":hit,"encoderUsed":encoder,"fraction":(index+1) as f64/count as f64}),
        );
    }
    Ok((paths, cached, rendered))
}
