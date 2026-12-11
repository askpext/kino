mod fixtures;
use kino::{
    audio,
    codec::{
        CodecBackend, VideoDecoder,
        ffmpeg_pipe::{FfmpegBackend, checked, ffmpeg, probe_file, probe_media},
    },
    engine::Engine,
    render,
    schema::*,
};
use std::{path::Path, sync::Arc};
struct ConstantCodec {
    max_frames: usize,
}
impl VideoDecoder for ConstantCodec {
    fn decode_frame(
        &mut self,
        _: &Path,
        _: u64,
        _: (u32, u32),
    ) -> anyhow::Result<Arc<image::RgbaImage>> {
        unreachable!()
    }
}
impl CodecBackend for ConstantCodec {
    fn decode_audio_window(&mut self, _: &Path, _: u64, frames: usize) -> anyhow::Result<Vec<f32>> {
        self.max_frames = self.max_frames.max(frames);
        Ok(vec![0.25; frames * 2])
    }
    fn probe(&mut self, _: &Path) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({}))
    }
}
#[test]
fn bounded_audio_memory_and_no_window_boundary_fades() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let mut t = f.timeline.clone();
    t.clips.truncate(1);
    t.captions.clear();
    t.assets[0].kind = AssetKind::Audio;
    t.tracks[0].kind = TrackKind::Audio;
    let mut peaks = vec![];
    for duration in [10_000, 60_000, 300_000] {
        t.clips[0].source_out_ms = duration;
        let mut codec = ConstantCodec { max_frames: 0 };
        let path = f.dir.path().join(format!("{duration}.wav"));
        let stats = audio::mix_to_wav(&t, &mut codec, &path)?;
        peaks.push(stats.peak_buffer_bytes);
        assert!(codec.max_frames <= audio::WINDOW_FRAMES + 2);
        let mut reader = hound::WavReader::open(path)?;
        reader.seek(95_999)?;
        let v: Vec<_> = reader.samples::<f32>().take(6).collect::<Result<_, _>>()?;
        assert!(
            v.iter().all(|v| (*v - 0.25).abs() < 1e-6),
            "Window joins must not add fades"
        );
    }
    assert_eq!(peaks[0], peaks[1]);
    assert_eq!(peaks[1], peaks[2]);
    Ok(())
}
#[test]
fn vfr_pts_normalization_and_render_sync() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let path = f.dir.path().join("vfr.mp4");
    checked(
        ffmpeg()
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x90:rate=30:duration=4",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=4",
                "-vf",
                "select='eq(n,119)+if(lt(t,2),not(mod(n,2)),not(mod(n,3)))'",
                "-fps_mode",
                "vfr",
                "-c:v",
                "libx264",
                "-bf",
                "0",
                "-preset",
                "ultrafast",
                "-threads",
                "1",
                "-c:a",
                "aac",
            ])
            .arg(&path)
            .output()?,
    )?;
    assert_eq!(probe_media(&path)?["isVfr"], true);
    let mut t = f.timeline.clone();
    t.clips.truncate(1);
    t.captions.clear();
    t.clips[0].transform = Transform::default();
    t.assets[0].path = path.clone();
    let report = kino::schema::validation_report(serde_json::to_value(&t)?, f.dir.path().into());
    assert!(
        report["notices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["code"] == "vfrConform")
    );
    let reference = checked(
        ffmpeg()
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args([
                "-an",
                "-vf",
                "fps=fps=12:start_time=0:round=near,scale=160:90",
                "-pix_fmt",
                "rgba",
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()?,
    )?
    .stdout;
    assert_eq!(reference.len(), 48 * 160 * 90 * 4);
    let mut engine = Engine::with_options(None, None, Some("libx264"))?;
    for n in 0..48 {
        let frame = engine.frame(&t, n * 1000 / 12, 1.0, false)?;
        let decoded = engine.codec.decode_frame(&path, n * 1000 / 12, (160, 90))?;
        let i = n as usize * 160 * 90 * 4;
        assert_eq!(
            blake3::hash(decoded.as_raw()),
            blake3::hash(&reference[i..i + 160 * 90 * 4]),
            "PTS frame {n}"
        );
        let source =
            image::RgbaImage::from_raw(160, 90, reference[i..i + 160 * 90 * 4].to_vec()).unwrap();
        let expected = engine.gpu.composite(
            160,
            90,
            [0, 0, 0, 255],
            &[kino::gpu::LayerInput::plain(&source)],
        )?;
        assert_eq!(frame.as_raw(), expected.as_raw());
    }
    assert_eq!(engine.codec.decoder_spawns, 1);
    let output = f.dir.path().join("vfr-render.mp4");
    render::render(
        &mut engine,
        &t,
        &output,
        &f.dir.path().join("cache"),
        |_| {},
    )?;
    let p = probe_file(&output)?;
    let streams = p["streams"].as_array().unwrap();
    let video = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
    assert_eq!(video["nb_frames"], "48");
    assert_eq!(video["avg_frame_rate"], "12/1");
    let audio = streams.iter().find(|s| s["codec_type"] == "audio").unwrap();
    let vd = video["duration"].as_str().unwrap().parse::<f64>()?;
    let ad = audio["duration"].as_str().unwrap().parse::<f64>()?;
    assert!((vd - ad).abs() < 1.0 / 12.0);
    let mut decoder = FfmpegBackend::new();
    assert!(decoder.decode_frame(&output, 3000, (160, 90)).is_ok());
    Ok(())
}

#[test]
fn packet_pts_probe_does_not_mistake_b_frame_reordering_for_vfr()->anyhow::Result<()> {
    let dir=tempfile::tempdir()?;let path=dir.path().join("bframes.mp4");
    checked(ffmpeg().args(["-v","error","-f","lavfi","-i","testsrc2=s=160x90:r=30:d=2","-c:v","libx264","-bf","3","-threads","1"]).arg(&path).output()?)?;
    let p=probe_media(&path)?;assert_eq!(p["isVfr"],false);assert!(p["vfrSampleFrames"].as_u64().unwrap()>30);Ok(())
}
