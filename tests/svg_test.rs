mod fixtures;
use kino::{engine::Engine, schema::Clip};
const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="60" viewBox="0 0 100 60"><rect x="10" y="10" width="80" height="40" fill="#00ff00"/><path d="M20 30H80" stroke="#ffffff" stroke-width="2"/></svg>"##;
#[test]
fn inline_and_file_svg_motion_crisp_coverage_and_raster_cache() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let mut t = f.timeline.clone();
    t.captions.clear();
    t.clips.truncate(1);
    t.clips.push(serde_json::from_value::<Clip>(serde_json::json!({"id":"svg","trackId":"V2","svgMarkup":SVG,"timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000,"transform":{"scale":{"from":0.5,"to":0.9,"easing":"spring"},"x":{"from":0.4,"to":0.6}}}))?);
    t.ensure_valid()?;
    let mut engine = Engine::with_options(None, None, Some("libx264"))?;
    let a = engine.frame(&t, 2000, 1.0, false)?;
    let count = engine.svg.rasterizations;
    let b = engine.frame(&t, 2000, 1.0, false)?;
    assert_eq!(a.as_raw(), b.as_raw());
    assert_eq!(engine.svg.rasterizations, count);
    let green = a
        .pixels()
        .filter(|p| p[1] > 245 && p[0] < 10 && p[2] < 10)
        .count();
    assert!(green > 1000, "SVG must cover a meaningful region");
    let contrast = a.rows().any(|row| {
        let values: Vec<_> = row.collect();
        values.windows(2).any(|p| p[0][1].abs_diff(p[1][1]) > 120)
    });
    assert!(contrast);
    let start = engine.frame(&t, 0, 1.0, false)?;
    assert_ne!(start.as_raw(), a.as_raw());
    assert!(engine.svg.rasterizations > count);
    std::fs::write(f.dir.path().join("diagram.svg"), SVG)?;
    let asset: kino::schema::Asset = serde_json::from_value(
        serde_json::json!({"id":"diagram","kind":"svg","path":"diagram.svg"}),
    )?;
    t.assets.push(asset);
    t.clips[1].svg_markup = None;
    t.clips[1].asset_id = "diagram".into();
    t.ensure_valid()?;
    assert_eq!(engine.frame(&t, 2000, 1.0, false)?.as_raw(), a.as_raw());
    t.assets.last_mut().unwrap().svg_markup = Some(SVG.into());
    t.assets.last_mut().unwrap().path = Default::default();
    t.ensure_valid()?;
    assert_eq!(engine.frame(&t, 2000, 1.0, false)?.as_raw(), a.as_raw());
    Ok(())
}
