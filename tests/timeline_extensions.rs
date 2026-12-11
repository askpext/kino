use kino::{dag, schema::Timeline};
#[test]
fn rounded_boundaries_cover_anchors_and_fade_out_are_evaluated() {
    let t:Timeline=serde_json::from_value(serde_json::json!({"schemaVersion":1,"canvas":{"width":320,"height":180,"fps":30},"assets":[{"id":"a","kind":"svg","svgMarkup":"<svg xmlns='http://www.w3.org/2000/svg'/>"}],"tracks":[{"id":"V1","kind":"video"}],"clips":[{"id":"c","trackId":"V1","assetId":"a","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":1000,"speed":3,"durationMs":333,"fadeOutMs":100,"viewport":{"width":1,"height":1,"anchorX":0.2,"anchorY":0.8}}]})).unwrap();
    t.ensure_valid().unwrap();
    assert_eq!(t.duration_ms(), 333);
    let p = dag::evaluate(&t, 332);
    assert_eq!(p.layers.len(), 1);
    assert!((p.layers[0].opacity - 0.01).abs() < 1e-6);
    assert_eq!(p.layers[0].viewport.as_ref().unwrap().anchor_x, 0.2);
    assert!(dag::evaluate(&t, 333).layers.is_empty());
}

#[test]
fn sliced_keyframe_easing_preserves_the_original_curve() {
    let key = |time_ms: u64, x: f64| serde_json::json!({"timeMs":time_ms,"x":x,"y":0.5,"scale":1,"rotation":0,"opacity":1,"crop":[0,0,0,0],"easing":"ease-in","easingRange":[0.125,0.875]});
    let t:Timeline=serde_json::from_value(serde_json::json!({"schemaVersion":1,"canvas":{"width":320,"height":180,"fps":30},"assets":[{"id":"a","kind":"svg","svgMarkup":"<svg xmlns='http://www.w3.org/2000/svg'/>"}],"tracks":[{"id":"V1","kind":"video"}],"clips":[{"id":"c","trackId":"V1","assetId":"a","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":6000,"keyframes":[key(0,0.015625),key(6000,0.765625)]}]})).unwrap();
    t.ensure_valid().unwrap();
    assert!((dag::evaluate(&t, 3000).layers[0].x - 0.25).abs() < 1e-8);
}

#[test]
fn reversed_easing_intervals_are_rejected() {
    let t:Timeline=serde_json::from_value(serde_json::json!({"schemaVersion":1,"canvas":{"width":320,"height":180,"fps":30},"assets":[{"id":"a","kind":"svg","svgMarkup":"<svg xmlns='http://www.w3.org/2000/svg'/>"}],"tracks":[{"id":"V1","kind":"video"}],"clips":[{"id":"c","trackId":"V1","assetId":"a","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":1000,"keyframes":[{"timeMs":0,"x":0.5,"y":0.5,"scale":1,"rotation":0,"opacity":1,"crop":[0,0,0,0],"easingRange":[0.8,0.2]}]}]})).unwrap();
    assert!(t.ensure_valid().is_err());
}

#[test]
fn keyframes_without_an_explicit_viewport_apply_scale_and_crop() {
    let t:Timeline=serde_json::from_value(serde_json::json!({"schemaVersion":1,"canvas":{"width":160,"height":90,"fps":30},"assets":[{"id":"a","kind":"svg","svgMarkup":"<svg xmlns='http://www.w3.org/2000/svg'/>"}],"tracks":[{"id":"V1","kind":"video"}],"clips":[{"id":"c","assetId":"a","trackId":"V1","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":1000,"transform":{"scale":{"from":5,"to":5}},"keyframes":[{"timeMs":0,"x":0.5,"y":0.5,"scale":0.4,"rotation":0,"opacity":1,"crop":[0,0,0,0]},{"timeMs":1000,"x":0.5,"y":0.5,"scale":0.8,"rotation":0,"opacity":1,"crop":[0.2,0,0,0]}]}]})).unwrap();
    t.ensure_valid().unwrap();
    let p = dag::evaluate(&t, 500);
    let v = p.layers[0].viewport.as_ref().unwrap();
    assert!((v.scale - 0.6).abs() < 1e-9);
    assert!((v.crop[0] - 0.1).abs() < 1e-9);
    assert_eq!(v.fit, "contain");
    assert_eq!(p.layers[0].scale, 1.);
}
#[test]
fn viewport_does_not_bypass_transition_duration_validation() {
    let t:Timeline=serde_json::from_value(serde_json::json!({"schemaVersion":1,"canvas":{"width":160,"height":90,"fps":30},"assets":[{"id":"a","kind":"svg","svgMarkup":"<svg xmlns='http://www.w3.org/2000/svg'/>"}],"tracks":[{"id":"V1","kind":"video"}],"clips":[{"id":"c","assetId":"a","trackId":"V1","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":1000,"viewport":{"width":1,"height":1,"anchorX":0.5,"anchorY":0.5},"transitionIn":{"type":"crossfade","durationMs":2000}}]})).unwrap();
    assert!(t.validate().iter().any(|e| e.code == "transition"));
}
