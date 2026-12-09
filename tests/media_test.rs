mod fixtures;
use kino::{
    analyze, audio,
    codec::{VideoDecoder, ffmpeg_pipe::FfmpegBackend},
    engine::Engine,
};
#[test]
fn persistent_decode_previews_and_semantic_analysis() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let mut codec = FfmpegBackend::new();
    let a = codec.decode_frame(&f.media, 0, (160, 90))?;
    let b = codec.decode_frame(&f.media, 0, (160, 90))?;
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    codec.decode_frame(&f.media, 100, (160, 90))?;
    assert_eq!(codec.cache_hits, 1);
    assert_eq!(codec.decoded_frames, 2);
    let sequential = codec.decode_frame(&f.media, 200, (160, 90))?;
    let mut fresh = FfmpegBackend::new();
    let seeked = fresh.decode_frame(&f.media, 200, (160, 90))?;
    assert_eq!(
        sequential.as_raw(),
        seeked.as_raw(),
        "Fractional frame timestamps must not skip a frame on seek"
    );
    let mut engine = Engine::new(None)?;
    let frame = engine.frame(&f.timeline, 2800, 0.5, true)?;
    assert_eq!(frame.dimensions(), (80, 45));
    let sheet = engine.contact_sheet(&f.timeline, 0, 4000, 4, 2, 1.0, false)?;
    assert_eq!(sheet.dimensions(), (320, 180));
    sheet.save(f.dir.path().join("sheet.png"))?;
    let info = analyze::analyze(&f.media, -32.0, 350)?;
    let silences = info["silences"].as_array().unwrap();
    assert!(
        silences
            .iter()
            .any(|s| (s["startMs"].as_i64().unwrap() - 1500).abs() < 80
                && (s["endMs"].as_i64().unwrap() - 2500).abs() < 80),
        "{info}"
    );
    assert_eq!(info["fps"], 12.0);
    assert!(info["audioEnergy"].as_array().unwrap().len() >= 39);
    let cli = std::process::Command::new(env!("CARGO_BIN_EXE_kino"))
        .arg("frame")
        .arg(&f.timeline_path)
        .args(["--at", "500", "--scale", "0.5", "--hud", "-o"])
        .arg(f.dir.path().join("frame.png"))
        .arg("--json")
        .output()?;
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stdout)
    );
    assert_eq!(image::open(f.dir.path().join("frame.png"))?.width(), 80);
    let cli = std::process::Command::new(env!("CARGO_BIN_EXE_kino"))
        .arg("contact-sheet")
        .arg(&f.timeline_path)
        .args([
            "--from", "0", "--to", "4000", "--count", "4", "--cols", "2", "--scale", "1", "-o",
        ])
        .arg(f.dir.path().join("cli-sheet.png"))
        .output()?;
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stdout)
    );
    Ok(())
}
#[test]
fn anti_pop_gain_speed_mixing_and_two_pass_loudness() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let mut codec = FfmpegBackend::new();
    let mixed = f.dir.path().join("mixed.wav");
    audio::mix_to_wav(&f.timeline, &mut codec, &mixed)?;
    let pcm: Vec<f32> = hound::WavReader::open(&mixed)?
        .samples::<f32>()
        .collect::<Result<_, _>>()?;
    assert_eq!(pcm.len(), 4 * 48000 * 2);
    assert_eq!(pcm[0], 0.0);
    assert!(pcm[pcm.len() - 2].abs() < 1e-6);
    assert!(pcm.iter().all(|s| s.is_finite()));
    let raw = f.dir.path().join("raw.wav");
    let norm = f.dir.path().join("normalized.wav");
    audio::write_wav(&raw, &pcm)?;
    audio::normalize(&raw, &norm, -14.0)?;
    let o = kino::codec::ffmpeg_pipe::checked(
        kino::codec::ffmpeg_pipe::ffmpeg()
            .args(["-i"])
            .arg(&norm)
            .args([
                "-af",
                "loudnorm=I=-14:TP=-1:print_format=json",
                "-f",
                "null",
                "-",
            ])
            .output()?,
    )?;
    let log = String::from_utf8_lossy(&o.stderr);
    let stats: serde_json::Value =
        serde_json::from_str(&log[log.rfind('{').unwrap()..=log.rfind('}').unwrap()])?;
    let measured = stats["input_i"].as_str().unwrap().parse::<f64>()?;
    let peak = stats["input_tp"].as_str().unwrap().parse::<f64>()?;
    assert!((measured + 14.0).abs() < 1.0, "{stats}");
    assert!(peak <= -0.8, "{stats}");
    // A constant source makes boundary clicks and the exact gain easy to detect.
    let step = f.dir.path().join("step.wav");
    audio::write_wav(&step, &vec![0.5; 48000 * 2])?;
    let mut t = f.timeline.clone();
    t.assets[0].path = step;
    t.assets[0].kind = kino::schema::AssetKind::Audio;
    t.tracks[0].kind = kino::schema::TrackKind::Audio;
    t.clips.truncate(1);
    t.captions.clear();
    t.clips[0].source_out_ms = 1000;
    t.clips[0].speed = 2.0;
    t.clips[0].volume = 0.5;
    let mixed = f.dir.path().join("step-mixed.wav");
    audio::mix_to_wav(&t, &mut codec, &mixed)?;
    let p: Vec<f32> = hound::WavReader::open(mixed)?
        .samples::<f32>()
        .collect::<Result<_, _>>()?;
    assert_eq!(p.len(), 48000);
    assert_eq!(p[0], 0.0);
    assert_eq!(p[p.len() - 1], 0.0);
    assert!((p[960] - 0.25).abs() < 1e-6);
    assert!((p[2] - p[0]).abs() < 0.001);
    Ok(())
}
