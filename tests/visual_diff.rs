mod fixtures;
use image::RgbaImage;
use kino::{
    codec::{VideoDecoder, ffmpeg_pipe::FfmpegBackend},
    engine::Engine,
    render,
    schema::*,
};
fn luminance(p: &image::Rgba<u8>) -> f64 {
    0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64
}
pub fn psnr(a: &RgbaImage, b: &RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let mse = a
        .pixels()
        .zip(b.pixels())
        .map(|(a, b)| (luminance(a) - luminance(b)).powi(2))
        .sum::<f64>()
        / (a.width() * a.height()) as f64;
    if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0_f64.powi(2) / mse).log10()
    }
}
pub fn ssim(a: &RgbaImage, b: &RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let mut sum = 0.0;
    let mut windows = 0;
    for y in (0..a.height()).step_by(8) {
        for x in (0..a.width()).step_by(8) {
            let mut pairs = vec![];
            for yy in y..(y + 8).min(a.height()) {
                for xx in x..(x + 8).min(a.width()) {
                    pairs.push((
                        luminance(a.get_pixel(xx, yy)),
                        luminance(b.get_pixel(xx, yy)),
                    ));
                }
            }
            let n = pairs.len() as f64;
            let ma = pairs.iter().map(|p| p.0).sum::<f64>() / n;
            let mb = pairs.iter().map(|p| p.1).sum::<f64>() / n;
            let va = pairs.iter().map(|p| (p.0 - ma).powi(2)).sum::<f64>() / n;
            let vb = pairs.iter().map(|p| (p.1 - mb).powi(2)).sum::<f64>() / n;
            let cov = pairs.iter().map(|p| (p.0 - ma) * (p.1 - mb)).sum::<f64>() / n;
            sum += ((2.0 * ma * mb + 6.5025) * (2.0 * cov + 58.5225))
                / ((ma * ma + mb * mb + 6.5025) * (va + vb + 58.5225));
            windows += 1;
        }
    }
    sum / windows as f64
}
fn rich(dir: &std::path::Path) -> anyhow::Result<Timeline> {
    image::RgbaImage::from_fn(480, 270, |x, y| {
        image::Rgba([20 + (x / 6) as u8, 30 + (y / 3) as u8, 90, 255])
    })
    .save(dir.join("gradient.png"))?;
    image::RgbaImage::from_pixel(100, 100, image::Rgba([250, 210, 20, 255]))
        .save(dir.join("pip.png"))?;
    let mut t: Timeline = serde_json::from_value(
        serde_json::json!({"schemaVersion":1,"canvas":{"width":480,"height":270,"fps":30},"assets":[{"id":"base","path":"gradient.png","kind":"image"},{"id":"pip","path":"pip.png","kind":"image"}],"tracks":[{"id":"V1","kind":"video"},{"id":"V2","kind":"overlay","zIndex":10}],"clips":[{"id":"base","assetId":"base","trackId":"V1","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000},{"id":"pip","assetId":"pip","trackId":"V2","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000,"transform":{"x":{"from":0.75,"to":0.75},"y":{"from":0.32,"to":0.32},"scale":{"from":0.32,"to":0.38,"easing":"ease-out-cubic"}},"style":{"cornerRadiusPx":18}},{"id":"svg","trackId":"V2","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000,"svgMarkup":"<svg xmlns='http://www.w3.org/2000/svg' width='100' height='60'><rect x='5' y='5' width='90' height='50' rx='4' fill='#174838' stroke='#40ffb0' stroke-width='2'/><path d='M20 30H80M70 20L80 30L70 40' stroke='white' stroke-width='3' fill='none'/></svg>","transform":{"x":{"from":0.25,"to":0.25},"y":{"from":0.35,"to":0.35},"scale":{"from":0.35,"to":0.4,"easing":"spring"}}}],"captions":[{"id":"caption","startMs":2000,"endMs":4000,"text":"GPU motion layers","style":"word-highlight","accentColor":"#FF2E88","words":[{"word":"GPU","startMs":2000,"endMs":2800},{"word":"motion","startMs":2800,"endMs":3500},{"word":"layers","startMs":3500,"endMs":4000}]}]}),
    )?;
    t.base_dir = dir.into();
    Ok(t)
}
#[test]
fn metric_sanity() {
    let black = RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 255]));
    let white = RgbaImage::from_pixel(16, 16, image::Rgba([255, 255, 255, 255]));
    assert_eq!(ssim(&black, &black), 1.0);
    assert!(psnr(&black, &black).is_infinite());
    assert!(ssim(&black, &white) < 0.001);
    assert!(psnr(&black, &white).abs() < 1e-10);
}
#[test]
fn rich_scene_baseline_word_color_corners_and_bit_exact_cache_paths() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let t = rich(dir.path())?;
    let mut engine = Engine::with_options(None, None, Some("libx264"))?;
    let cold = engine.frame(&t, 2600, 1.0, true)?;
    let warm = engine.frame(&t, 2600, 1.0, true)?;
    assert_eq!(blake3::hash(cold.as_raw()), blake3::hash(warm.as_raw()));
    engine.clear_caches();
    let cleared = engine.frame(&t, 2600, 1.0, true)?;
    assert_eq!(ssim(&cold, &cleared), 1.0);
    let mut base = t.clone();
    base.clips.truncate(1);
    base.captions.clear();
    let background = engine.frame(&base, 2600, 1.0, true)?;
    assert_eq!(
        cold.get_pixel(312, 39),
        background.get_pixel(312, 39),
        "Rounded PiP corner must reveal the background"
    );
    assert!(
        cold.enumerate_pixels()
            .filter(|(_, y, p)| *y > 190 && p[0] > 230 && p[1] < 80 && p[2] > 100 && p[2] < 180)
            .count()
            > 30,
        "Active word accent must be present in the caption band"
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/baselines/rich.png");
    if std::env::var_os("KINO_UPDATE_BASELINES").is_some() {
        std::fs::create_dir_all(path.parent().unwrap())?;
        cold.save(&path)?;
    }
    let reference = image::open(path)?.to_rgba8();
    let score = ssim(&cold, &reference);
    assert!(
        score >= 0.99,
        "SSIM={score}, PSNR={}",
        psnr(&cold, &reference)
    );
    Ok(())
}
#[test]
fn cached_chunk_frame_matches_cold_render_perceptually() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let mut t = f.timeline.clone();
    t.clips.push(serde_json::from_value(serde_json::json!({"id":"svg","trackId":"V2","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000,"svgMarkup":"<svg xmlns='http://www.w3.org/2000/svg' width='100' height='60'><circle cx='50' cy='30' r='25' fill='lime'/></svg>","transform":{"scale":{"from":0.3,"to":0.3},"x":{"from":0.3,"to":0.3},"y":{"from":0.3,"to":0.3}}}))?);
    let mut engine = Engine::with_options(None, None, Some("libx264"))?;
    let cache = f.dir.path().join("cache");
    let a = f.dir.path().join("a.mp4");
    let b = f.dir.path().join("b.mp4");
    render::render(&mut engine, &t, &a, &cache, |_| {})?;
    t.captions.push(serde_json::from_value(serde_json::json!({"id":"early-edit","startMs":100,"endMs":900,"text":"Only chunk zero changes"}))?);
    let report = render::render(&mut engine, &t, &b, &cache, |_| {})?;
    assert_eq!(report.chunks_cached, 1);
    let mut codec = FfmpegBackend::new();
    let cold = codec.decode_frame(&a, 3000, (160, 90))?;
    let cached = codec.decode_frame(&b, 3000, (160, 90))?;
    assert!(ssim(&cold, &cached) >= 0.995);
    Ok(())
}
