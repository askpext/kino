use super::{CodecBackend, VideoDecoder, VideoEncoder};
use anyhow::{Context, Result};
use image::RgbaImage;
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::Arc,
};
pub fn ffmpeg() -> Command {
    let mut c = command("ffmpeg");
    c.args(["-hide_banner", "-nostdin"]);
    c
}
fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c
}
pub fn checked(output: std::process::Output) -> Result<std::process::Output> {
    anyhow::ensure!(
        output.status.success(),
        "FFmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}
pub fn probe_file(path: &Path) -> Result<Value> {
    let o = command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .context("Run ffprobe (install FFmpeg and add it to PATH)")?;
    anyhow::ensure!(
        o.status.success(),
        "ffprobe failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    Ok(serde_json::from_slice(&o.stdout)?)
}
pub fn fps(s: &str) -> f64 {
    let (a, b) = s.split_once('/').unwrap_or((s, "1"));
    let v = a.parse::<f64>().unwrap_or(0.0) / b.parse::<f64>().unwrap_or(1.0);
    if v.is_finite() && v > 0.0 {
        v
    } else {
        30.0
    }
}
fn fingerprint(path: &Path) -> Result<String> {
    let path = std::fs::canonicalize(path)?;
    let m = std::fs::metadata(&path)?;
    Ok(format!(
        "{}:{}:{}",
        path.display(),
        m.len(),
        m.modified()?
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ))
}
pub fn probe_media(path: &Path) -> Result<Value> {
    let mut p = probe_file(path)?;
    let video = p["streams"]
        .as_array()
        .and_then(|s| s.iter().find(|v| v["codec_type"] == "video"));
    let mut is_vfr = false;
    let mut samples = 0;
    if let Some(v) = video {
        let avg = fps(v["avg_frame_rate"].as_str().unwrap_or("0"));
        let nominal = fps(v["r_frame_rate"].as_str().unwrap_or("0"));
        is_vfr = (avg - nominal).abs() / nominal > 0.01;
        let o = command("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-read_intervals",
                "%+8",
                "-show_entries",
                "packet=pts_time",
                "-of",
                "json",
            ])
            .arg(path)
            .output()?;
        if o.status.success() {
            let frames: Value = serde_json::from_slice(&o.stdout)?;
            let mut times: Vec<f64> = frames["packets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f["pts_time"].as_str()?.parse().ok())
                .collect();
            // Packet PTS detects VFR without decoding eight seconds of 4K video.
            // B-frames arrive in decode order, so compare sorted presentation times.
            times.sort_by(f64::total_cmp);
            times.dedup();
            samples = times.len();
            let deltas: Vec<_> = times
                .windows(2)
                .map(|w| w[1] - w[0])
                .filter(|d| *d > 0.0)
                .collect();
            let min = deltas.iter().copied().fold(f64::INFINITY, f64::min);
            let max = deltas.iter().copied().fold(0.0_f64, f64::max);
            if deltas.len() > 2 && max - min > 0.0005 {
                is_vfr = true;
            }
        }
    }
    p["isVfr"] = serde_json::json!(is_vfr);
    p["vfrSampleFrames"] = serde_json::json!(samples);
    Ok(p)
}
struct Worker {
    scope: String,
    child: Child,
    stdout: ChildStdout,
    next: u64,
    width: u32,
    height: u32,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
struct Cached {
    image: Arc<RgbaImage>,
    used: u64,
}
#[derive(Default)]
pub struct FfmpegBackend {
    workers: HashMap<String, Worker>,
    frames: HashMap<String, Cached>,
    probes: HashMap<String, Value>,
    tick: u64,
    pub cache_hits: u64,
    pub decoded_frames: u64,
    pub decoder_spawns: u64,
    pub clip_scope: String,
    pub protected_scopes: std::collections::HashSet<String>,
    pub streaming_mode: bool,
    pub target_fps: Option<u32>,
    pub target_exact_fps: Option<f64>,
}
impl FfmpegBackend {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn available_encoders() -> Result<Vec<String>> {
        Self::select_encoders("auto")
    }
    pub fn select_encoders(selection: &str) -> Result<Vec<String>> {
        let candidates: Vec<&str> = match selection {
            "auto" => vec![
                "h264_nvenc",
                "h264_videotoolbox",
                "h264_amf",
                "h264_qsv",
                "libx264",
            ],
            "nvenc" | "h264_nvenc" => vec!["h264_nvenc"],
            "videotoolbox" | "h264_videotoolbox" => vec!["h264_videotoolbox"],
            "amf" | "h264_amf" => vec!["h264_amf"],
            "qsv" | "h264_qsv" => vec!["h264_qsv"],
            "libx264" => vec!["libx264"],
            _ => anyhow::bail!("Unknown encoder override {selection}"),
        };
        let mut found = vec![];
        for name in candidates {
            let o = ffmpeg()
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=s=64x64:r=30:d=0.067",
                    "-frames:v",
                    "2",
                    "-c:v",
                    name,
                    "-threads",
                    "1",
                    "-f",
                    "null",
                    "-",
                ])
                .output()?;
            if o.status.success() {
                found.push(name.to_owned());
            }
        }
        anyhow::ensure!(
            !found.is_empty(),
            "No usable encoder for {selection}; every candidate failed a real two-frame encode"
        );
        Ok(found)
    }
}
impl VideoDecoder for FfmpegBackend {
    fn decode_frame(
        &mut self,
        path: &Path,
        ms: u64,
        max_size: (u32, u32),
    ) -> Result<Arc<RgbaImage>> {
        anyhow::ensure!(
            max_size.0 > 0 && max_size.1 > 0,
            "Invalid decode dimensions"
        );
        let fp = fingerprint(path)?;
        let probe = self.probe(path)?;
        let stream = probe["streams"]
            .as_array()
            .and_then(|s| s.iter().find(|s| s["codec_type"] == "video"))
            .context("Asset has no video stream")?;
        let mut sw = stream["width"].as_u64().context("Missing video width")? as u32;
        let mut sh = stream["height"].as_u64().context("Missing video height")? as u32;
        let rotation = stream["side_data_list"]
            .as_array()
            .and_then(|items| items.iter().find_map(|v| v["rotation"].as_f64()))
            .or_else(|| {
                stream["tags"]["rotate"]
                    .as_str()
                    .and_then(|v| v.parse::<f64>().ok())
            })
            .unwrap_or(0.);
        if (rotation.round() as i64).rem_euclid(180) == 90 {
            std::mem::swap(&mut sw, &mut sh);
        }
        let is_vfr = probe["isVfr"] == true;
        let rate = if is_vfr {
            self.target_exact_fps
                .unwrap_or(self.target_fps.unwrap_or(30) as f64)
        } else {
            fps(stream["avg_frame_rate"].as_str().unwrap_or("30/1"))
        };
        let index = ((ms as f64 + 0.999) * rate / 1000.0).floor() as u64;
        let fit = (max_size.0 as f64 / sw as f64)
            .min(max_size.1 as f64 / sh as f64)
            .min(1.0);
        let w = (sw as f64 * fit).round().max(1.0) as u32;
        let h = (sh as f64 * fit).round().max(1.0) as u32;
        let worker_key = format!("{fp}:{w}x{h}:{}:{rate}", self.clip_scope);
        let key = format!("{worker_key}:{index}");
        self.tick += 1;
        if let Some(c) = self.frames.get_mut(&key) {
            c.used = self.tick;
            self.cache_hits += 1;
            return Ok(c.image.clone());
        }
        let restart = self.workers.get(&worker_key).is_none_or(|s| {
            index < s.next || (!self.streaming_mode && index - s.next > rate.ceil() as u64)
        });
        if restart {
            self.decoder_spawns += 1;
            self.workers.remove(&worker_key);
            if self.workers.len() >= 8 {
                let key = self
                    .workers
                    .iter()
                    .find(|(_, w)| !self.protected_scopes.contains(&w.scope))
                    .map(|(k, _)| k.clone());
                if let Some(k) = key {
                    self.workers.remove(&k);
                }
            }
            let seek = if is_vfr {
                0.0
            } else {
                (index as f64 / rate * 1_000_000.0).floor() / 1_000_000.0
            };
            let filter = if is_vfr {
                format!("fps=fps={rate}:start_time=0:round=near,scale={w}:{h}")
            } else {
                format!("scale={w}:{h}")
            };
            let mut child = ffmpeg()
                .args([
                    "-v",
                    "error",
                    "-threads",
                    "1",
                    "-ss",
                    // FFmpeg seeks in microseconds. Round down so a fractional
                    // frame timestamp cannot round past the requested frame.
                    &format!("{:.6}", seek),
                    "-i",
                ])
                .arg(path)
                .args([
                    "-an",
                    "-sn",
                    "-vf",
                    &filter,
                    "-fps_mode",
                    "passthrough",
                    "-pix_fmt",
                    "rgba",
                    "-threads",
                    "1",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .context("Start persistent FFmpeg decoder")?;
            let stdout = child.stdout.take().unwrap();
            self.workers.insert(
                worker_key.clone(),
                Worker {
                    scope: self.clip_scope.clone(),
                    child,
                    stdout,
                    next: if is_vfr { 0 } else { index },
                    width: w,
                    height: h,
                },
            );
        }
        let worker = self.workers.get_mut(&worker_key).unwrap();
        let mut raw = vec![0; worker.width as usize * worker.height as usize * 4];
        while worker.next <= index {
            worker.stdout.read_exact(&mut raw).with_context(|| {
                format!(
                    "Decode {} at {}ms (source may be shorter than the trim)",
                    path.display(),
                    ms
                )
            })?;
            worker.next += 1;
            self.decoded_frames += 1;
        }
        let image = Arc::new(RgbaImage::from_raw(w, h, raw).unwrap());
        while self.frames.values().map(|v| v.image.len()).sum::<usize>() + image.len()
            > 96 * 1024 * 1024
            && !self.frames.is_empty()
        {
            let k = self
                .frames
                .iter()
                .min_by_key(|(_, v)| v.used)
                .unwrap()
                .0
                .clone();
            self.frames.remove(&k);
        }
        self.frames.insert(
            key,
            Cached {
                image: image.clone(),
                used: self.tick,
            },
        );
        Ok(image)
    }
}
impl CodecBackend for FfmpegBackend {
    fn probe(&mut self, path: &Path) -> Result<Value> {
        let key = fingerprint(path)?;
        if let Some(v) = self.probes.get(&key) {
            return Ok(v.clone());
        }
        let v = probe_media(path)?;
        if self.probes.len() > 128 {
            self.probes.clear();
        }
        self.probes.insert(key, v.clone());
        Ok(v)
    }
    fn decode_audio_window(
        &mut self,
        path: &Path,
        start_sample: u64,
        frames: usize,
    ) -> Result<Vec<f32>> {
        let p = self.probe(path)?;
        if !p["streams"]
            .as_array()
            .is_some_and(|s| s.iter().any(|s| s["codec_type"] == "audio"))
        {
            return Ok(vec![]);
        }
        let o = checked(
            ffmpeg()
                .args([
                    "-v",
                    "error",
                    "-threads",
                    "1",
                    "-ss",
                    &format!("{:.9}", start_sample as f64 / 48000.0),
                    "-i",
                ])
                .arg(path)
                .args([
                    "-t",
                    &format!("{:.9}", frames as f64 / 48000.0),
                    "-vn",
                    "-ac",
                    "2",
                    "-ar",
                    "48000",
                    "-c:a",
                    "pcm_f32le",
                    "-f",
                    "f32le",
                    "pipe:1",
                ])
                .output()?,
        )?;
        Ok(o.stdout
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect())
    }
}
pub struct FfmpegEncoder {
    child: Child,
    input: Option<ChildStdin>,
    width: u32,
    height: u32,
    finished: bool,
    stderr: Option<std::thread::JoinHandle<Vec<u8>>>,
}
impl FfmpegEncoder {
    pub fn new(
        path: &Path,
        width: u32,
        height: u32,
        fps: impl Into<f64>,
        encoder: &str,
    ) -> Result<Self> {
        Self::with_quality(path, width, height, fps, encoder, 18)
    }
    pub fn with_quality(
        path: &Path,
        width: u32,
        height: u32,
        fps: impl Into<f64>,
        encoder: &str,
        crf: u8,
    ) -> Result<Self> {
        let fps = fps.into();
        anyhow::ensure!(
            width % 2 == 0 && height % 2 == 0,
            "H.264 exports require even canvas dimensions"
        );
        let mut c = ffmpeg();
        c.args([
            "-y",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
            &format!("{width}x{height}"),
            "-framerate",
            &fps.to_string(),
            "-i",
            "pipe:0",
            "-an",
            "-c:v",
            encoder,
            "-pix_fmt",
            "yuv420p",
            "-g",
            &(fps.round() as u32 * 2).to_string(),
            "-bf",
            "0",
            "-threads",
            "2",
        ]);
        if encoder == "libx264" {
            c.args([
                "-preset",
                "veryfast",
                "-crf",
                &crf.to_string(),
                "-sc_threshold",
                "0",
            ]);
        } else if encoder == "h264_nvenc" {
            c.args(["-preset", "p4", "-cq", &crf.to_string()]);
        }
        if encoder != "libx264" && encoder != "h264_nvenc" {
            let bitrate = (width as f64
                * height as f64
                * fps
                * if crf <= 18 {
                    0.12
                } else if crf <= 22 {
                    0.08
                } else {
                    0.04
                })
            .round() as u64;
            c.args(["-b:v", &bitrate.to_string()]);
        }
        let mut child = c
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take();
        let mut stderr = child.stderr.take().unwrap();
        let stderr = Some(std::thread::spawn(move || {
            let mut b = vec![];
            let _ = stderr.read_to_end(&mut b);
            b
        }));
        Ok(Self {
            child,
            input,
            width,
            height,
            finished: false,
            stderr,
        })
    }
}
impl VideoEncoder for FfmpegEncoder {
    fn write_frame(&mut self, rgba: &RgbaImage) -> Result<()> {
        anyhow::ensure!(
            rgba.dimensions() == (self.width, self.height),
            "Encoder frame dimensions changed"
        );
        self.input
            .as_mut()
            .context("Encoder is closed")?
            .write_all(rgba.as_raw())?;
        Ok(())
    }
    fn finish(&mut self) -> Result<()> {
        self.input.take();
        let status = self.child.wait()?;
        self.finished = true;
        let stderr = self
            .stderr
            .take()
            .and_then(|s| s.join().ok())
            .unwrap_or_default();
        anyhow::ensure!(
            status.success(),
            "Encoder failed: {}",
            String::from_utf8_lossy(&stderr)
        );
        Ok(())
    }
}
impl Drop for FfmpegEncoder {
    fn drop(&mut self) {
        self.input.take();
        if !self.finished {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(t) = self.stderr.take() {
            let _ = t.join();
        }
    }
}
