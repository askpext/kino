use crate::codec::{
    CodecBackend,
    ffmpeg_pipe::{FfmpegBackend, checked, ffmpeg, fps},
};
use serde_json::{Value, json};
use std::path::Path;
pub fn analyze(path: &Path, noise_db: f64, min_silence_ms: u64) -> anyhow::Result<Value> {
    anyhow::ensure!(
        (-100.0..=0.0).contains(&noise_db) && min_silence_ms > 0,
        "Invalid silence threshold or duration"
    );
    let mut codec = FfmpegBackend::new();
    let info = codec.probe(path)?;
    let streams = info["streams"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Missing streams"))?;
    let video = streams.iter().find(|s| s["codec_type"] == "video");
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    let duration = info["format"]["duration"]
        .as_str()
        .unwrap_or("0")
        .parse::<f64>()
        .unwrap_or(0.0);
    let mut silences = vec![];
    let mut energy = vec![];
    if audio.is_some() {
        let filter = format!(
            "silencedetect=noise={noise_db}dB:d={}",
            min_silence_ms as f64 / 1000.0
        );
        let o = checked(
            ffmpeg()
                .args(["-v", "info", "-i"])
                .arg(path)
                .args(["-vn", "-af", &filter, "-f", "null", "-"])
                .output()?,
        )?;
        let logs = String::from_utf8_lossy(&o.stderr);
        let mut start = None;
        for line in logs.lines() {
            if let Some(v) = number_after(line, "silence_start:") {
                start = Some((v * 1000.0).round().max(0.0) as u64);
            }
            if let Some(v) = number_after(line, "silence_end:") {
                if let Some(s) = start.take() {
                    silences.push(json!({"startMs":s,"endMs":(v*1000.0).round() as u64}));
                }
            }
        }
        if let Some(s) = start {
            silences.push(json!({"startMs":s,"endMs":(duration*1000.0).round() as u64}));
        }
        for start in (0..(duration * 48000.0).ceil() as u64).step_by(96000) {
            let pcm = codec.decode_audio_window(path, start, 96000)?;
            for (i, bin) in pcm.chunks(9600).enumerate() {
                let rms = (bin.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / bin.len() as f64)
                    .sqrt();
                energy.push(json!({"timestampMs":start/48+i as u64*100,"rmsDb":(20.0*rms.max(1e-6).log10()).max(-120.0)}));
            }
        }
    }
    let mut scenes = vec![];
    if video.is_some() {
        let o = checked(
            ffmpeg()
                .args(["-v", "info", "-threads", "1", "-i"])
                .arg(path)
                .args([
                    "-an",
                    "-vf",
                    "select='gt(scene,0.3)',showinfo",
                    "-fps_mode",
                    "vfr",
                    "-f",
                    "null",
                    "-",
                ])
                .output()?,
        )?;
        for line in String::from_utf8_lossy(&o.stderr).lines() {
            if let Some(v) = number_after(line, "pts_time:") {
                scenes.push((v * 1000.0).round() as u64);
            }
        }
        scenes.sort();
        scenes.dedup();
    }
    let layout=video.map(|v|{let w=v["width"].as_u64().unwrap_or(0);let h=v["height"].as_u64().unwrap_or(1);json!({"width":w,"height":h,"aspectRatio":w as f64/h as f64,"orientation":if w>=h {"landscape"}else{"portrait"},"evenDimensions":w%2==0&&h%2==0})});
    Ok(
        json!({"isVfr":info["isVfr"],"vfrSampleFrames":info["vfrSampleFrames"],"durationMs":(duration*1000.0).round() as u64,"fps":video.map(|v|fps(v["avg_frame_rate"].as_str().unwrap_or("30/1"))),"videoCodec":video.and_then(|v|v["codec_name"].as_str()),"audioCodec":audio.and_then(|v|v["codec_name"].as_str()),"silences":silences,"audioEnergy":energy,"sceneChangesMs":scenes,"layout":layout}),
    )
}
fn number_after(line: &str, key: &str) -> Option<f64> {
    line.split_once(key)?
        .1
        .trim_start()
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}
