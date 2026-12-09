mod fixtures;
use kino::{codec::ffmpeg_pipe::probe_file, engine::Engine, render};
#[test]
fn full_mp4_incremental_caption_edit_and_cached_render() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let cache = f.dir.path().join("cache");
    let output = f.dir.path().join("render.mp4");
    let mut engine = Engine::new(None)?;
    engine.encoders = vec!["libx264".into()];
    let mut events = vec![];
    let first = render::render(&mut engine, &f.timeline, &output, &cache, |e| {
        events.push(e)
    })?;
    assert_eq!(first.chunks_total, 2);
    assert_eq!(first.chunks_rendered, 2);
    assert_eq!(first.chunks_cached, 0);
    assert_eq!(events.iter().filter(|e| e["stage"] == "video").count(), 2);
    let p = probe_file(&output)?;
    let streams = p["streams"].as_array().unwrap();
    assert!(streams.iter().any(|s| s["codec_type"] == "video"
        && s["width"] == 160
        && s["height"] == 90
        && s["codec_name"] == "h264"));
    assert!(
        streams.iter().any(|s| s["codec_type"] == "audio"
            && s["sample_rate"] == "48000"
            && s["channels"] == 2)
    );
    let duration = p["format"]["duration"].as_str().unwrap().parse::<f64>()?;
    assert!((duration - 4.0).abs() < 0.1);
    let mut edited = f.timeline.clone();
    edited.captions[0].text = "ONLY SECOND HALF CHANGED".into();
    let second = render::render(&mut engine, &edited, &output, &cache, |_| {})?;
    assert!(second.chunks_cached >= 1);
    assert!(second.chunks_rendered < second.chunks_total);
    assert_eq!(second.chunks_rendered, 1);
    let decoded = engine.codec.decoded_frames;
    let warm = render::render(&mut engine, &edited, &output, &cache, |_| {})?;
    assert_eq!(warm.chunks_cached, 2);
    assert_eq!(warm.chunks_rendered, 0);
    assert_eq!(
        engine.codec.decoded_frames, decoded,
        "A fully cached video must not decode any frames"
    );
    eprintln!("cold={}ms warm={}ms", first.elapsed_ms, warm.elapsed_ms);
    // A truncated cache entry must be repaired rather than muxed into the output.
    let mut files: Vec<_> = std::fs::read_dir(&cache)?
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|v| v == "mp4"))
        .collect();
    files.sort_by_key(|e| e.file_name());
    for file in files {
        std::fs::write(file.path(), b"corrupt")?;
    }
    let repaired = render::render(&mut engine, &edited, &output, &cache, |_| {})?;
    assert_eq!(repaired.chunks_rendered, 2);
    let mut unsafe_engine = Engine::new(None)?;
    unsafe_engine.encoders = vec!["libx264".into()];
    assert!(render::render(&mut unsafe_engine, &f.timeline, &f.media, &cache, |_| {}).is_err());
    Ok(())
}
