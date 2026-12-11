use image::{Rgba, RgbaImage};
use kino::{
    dag::ActiveCaption,
    gpu::{Gpu, LayerInput},
    text::TextRenderer,
};
#[test]
fn headless_composite_rounded_pip_caption_and_hud() -> anyhow::Result<()> {
    let mut gpu = Gpu::new()?;
    let base = RgbaImage::from_fn(320, 180, |x, y| Rgba([x as u8, y as u8, 80, 255]));
    let pip = RgbaImage::from_pixel(160, 90, Rgba([255, 0, 0, 255]));
    let mut p = LayerInput::plain(&pip);
    p.scale = 0.5;
    p.radius = 25.0;
    let plain = gpu.composite(320, 180, [0, 0, 0, 0], &[p])?;
    assert_eq!(plain.dimensions(), (320, 180));
    assert_eq!(plain.get_pixel(80, 45)[3], 0);
    assert!(plain.get_pixel(160, 90)[0] > 250);
    assert_eq!(plain.get_pixel(160, 90)[3], 255);
    let caption: ActiveCaption = ActiveCaption {motion:Default::default(),
        caption: serde_json::from_value(
            serde_json::json!({"id":"cap","startMs":0,"endMs":1000,"text":"GPU caption"}),
        )?,
        active_word: None,
    };
    let mut fonts = TextRenderer::new(None)?;
    let overlay = fonts.rasterize(320, 180, &[caption], Some((500, 30)))?;
    assert!(
        overlay
            .pixels()
            .filter(|p| p[0] > 230 && p[1] > 230 && p[2] > 230 && p[3] > 150)
            .count()
            > 20
    );
    let out = gpu.composite(
        320,
        180,
        [0, 0, 0, 255],
        &[LayerInput::plain(&base), LayerInput::plain(&overlay)],
    )?;
    assert!(out.pixels().any(|p| p[0] > 240 && p[1] > 240 && p[2] > 240));
    assert!(out.get_pixel(5, 5)[0] < 80);
    Ok(())
}
