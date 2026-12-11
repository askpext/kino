use kino::{
    codec::ffmpeg_pipe::{checked, ffmpeg, fps, probe_file},
    engine::Engine,
    render,
    schema::Timeline,
};
use serde_json::json;
fn scene(dir: &std::path::Path) -> anyhow::Result<Timeline> {
    image::RgbaImage::from_pixel(160, 90, image::Rgba([255, 0, 0, 255]))
        .save(dir.join("red.png"))?;
    image::RgbaImage::from_fn(160, 90, |x, y| {
        if (50..110).contains(&x) && (25..65).contains(&y) {
            image::Rgba([0, 0, 255, 255])
        } else {
            image::Rgba([0, 255, 0, 255])
        }
    })
    .save(dir.join("screen.png"))?;
    let mut t: Timeline = serde_json::from_value(
        json!({"schemaVersion":1,"canvas":{"width":160,"height":90,"fps":29.97},"audio":{"normalizeMix":false},"assets":[{"id":"bg","path":"red.png","kind":"image"},{"id":"fg","path":"screen.png","kind":"image"}],"tracks":[{"id":"V1","kind":"video"},{"id":"V2","kind":"overlay","zIndex":1}],"clips":[{"id":"bg","assetId":"bg","trackId":"V1","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":1000,"volume":0},{"id":"fg","assetId":"fg","trackId":"V2","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":1000,"volume":0,"chromaKey":{"color":"#00ff00","tolerance":0.18,"softness":0.1,"spill":0.7},"animation":{"enter":"soft-pop","exit":"fade","inMs":300,"outMs":200}}],"captions":[{"id":"text","startMs":0,"endMs":1000,"text":"MOVE","style":"minimal","position":"bottom","fontSize":30,"animation":{"enter":"rise","exit":"fade","inMs":300,"outMs":200}}]}),
    )?;
    t.base_dir = dir.into();
    Ok(t)
}
#[test]
fn animated_layers_captions_masks_key_and_fractional_export_share_the_compositor()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut t = scene(dir.path())?;
    t.ensure_valid()?;
    let mut engine = Engine::with_options(None, None, Some("libx264"))?;
    let start = engine.frame(&t, 0, 1., false)?;
    assert!(start.get_pixel(80, 45)[0] > 240);
    let settled = engine.frame(&t, 500, 1., false)?;
    assert!(settled.get_pixel(2, 2)[0] > 240);
    assert!(settled.get_pixel(80, 45)[2] > 240);
    t.clips[1].mask = Some(serde_json::from_value(
        json!({"kind":"ellipse","x":0.5,"y":0.5,"width":0.2,"height":0.5,"feather":0.01,"invert":false}),
    )?);
    let masked = engine.frame(&t, 500, 1., false)?;
    assert!(masked.get_pixel(80, 45)[2] > 240);
    assert!(masked.get_pixel(104, 45)[0] > 240);
    t.clips[1].mask.as_mut().unwrap().invert = true;
    let inverted = engine.frame(&t, 500, 1., false)?;
    assert!(inverted.get_pixel(80, 45)[0] > 240);
    t.clips[1].mask.as_mut().unwrap().invert = false;
    let out = dir.path().join("out.mp4");
    render::render(&mut engine, &t, &out, &dir.path().join("cache"), |_| {})?;
    let p = probe_file(&out)?;
    let video = p["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["codec_type"] == "video")
        .unwrap();
    assert!((fps(video["avg_frame_rate"].as_str().unwrap()) - 29.97).abs() < 0.001);
    for n in [3, 15, 27] {
        let at = kino::cache::frame_timestamp(n, t.canvas.fps);
        let expected = engine.frame(&t, at, 1., false)?;
        let raw = checked(
            ffmpeg()
                .args(["-v", "error", "-i"])
                .arg(&out)
                .args(["-vf", &format!("select=eq(n\\,{n})")])
                .args([
                    "-frames:v",
                    "1",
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
        assert_eq!(raw.len(), 160 * 90 * 4);
        let error: f64 = raw
            .chunks_exact(4)
            .zip(expected.as_raw().chunks_exact(4))
            .map(|(a, b)| {
                (0..3)
                    .map(|c| (a[c] as f64 - b[c] as f64).abs())
                    .sum::<f64>()
            })
            .sum::<f64>()
            / (160. * 90. * 3.);
        assert!(error < 5., "preview/export mismatch at {at}: {error}");
    }
    Ok(())
}
#[test]
fn speed_curves_and_proxy_offsets_require_prepared_audio_in_standalone_timelines()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("source.mp4"), b"validation fixture")?;
    let mut t: Timeline = serde_json::from_value(
        json!({"schemaVersion":1,"canvas":{"width":160,"height":90,"fps":30},"assets":[{"id":"a","path":"source.mp4","kind":"video"}],"tracks":[{"id":"V1","kind":"video"}],"clips":[{"id":"c","assetId":"a","trackId":"V1","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000,"speedCurve":[{"at":0,"speed":0.5},{"at":1,"speed":2}]}]}),
    )?;
    t.base_dir = dir.path().into();
    assert!(
        t.validate()
            .iter()
            .any(|e| e.code == "preparedAudioRequired")
    );
    t.clips[0].volume = 0.;
    t.ensure_valid()?;
    t.clips[0].speed_curve.clear();
    t.assets[0].source_offset_ms = 4000;
    t.clips[0].source_in_ms = 4000;
    t.clips[0].source_out_ms = 8000;
    t.clips[0].volume = 1.;
    assert!(
        t.validate()
            .iter()
            .any(|e| e.code == "preparedAudioRequired")
    );
    t.clips[0].volume = 0.;
    t.ensure_valid()?;
    t.assets[0].kind = kino::schema::AssetKind::Audio;
    assert!(t.validate().iter().any(|e| e.code == "sourceOffset"));
    Ok(())
}

#[test]
fn disabling_mix_normalization_retains_quiet_clip_gain() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let wave = dir.path().join("tone.wav");
    let samples: Vec<f32> = (0..48000)
        .flat_map(|n| {
            let s = (std::f32::consts::TAU * 440. * n as f32 / 48000.).sin() * 0.2;
            [s, s]
        })
        .collect();
    kino::audio::write_wav(&wave, &samples)?;
    let mut t: Timeline = serde_json::from_value(
        json!({"schemaVersion":1,"canvas":{"width":160,"height":90,"fps":10},"audio":{"normalizeMix":false},"assets":[{"id":"a","path":"tone.wav","kind":"audio"}],"tracks":[{"id":"A1","kind":"audio"}],"clips":[{"id":"a","assetId":"a","trackId":"A1","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":1000,"volume":0.5}]}),
    )?;
    t.base_dir = dir.path().into();
    t.ensure_valid()?;
    let mut e = Engine::with_options(None, None, Some("libx264"))?;
    let output = dir.path().join("out.mp4");
    render::render(&mut e, &t, &output, &dir.path().join("cache"), |_| {})?;
    let raw = checked(
        ffmpeg()
            .args(["-v", "error", "-i"])
            .arg(&output)
            .args(["-vn", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"])
            .output()?,
    )?
    .stdout;
    let data: Vec<f64> = raw
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()) as f64)
        .collect();
    let part = &data[19200..76800];
    let rms = (part.iter().map(|v| v * v).sum::<f64>() / part.len() as f64).sqrt();
    let expected = 0.1 / 2_f64.sqrt();
    let db = 20. * (rms / expected).log10();
    assert!(db.abs() < 0.2, "unexpected gain change: {db} dB");
    Ok(())
}
