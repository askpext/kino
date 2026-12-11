use kino::{cache, dag, schema::*};
pub fn timeline() -> Timeline {
    serde_json::from_value(serde_json::json!({"schemaVersion":1,"canvas":{"width":320,"height":180,"fps":30},"tracks":[{"id":"V1","kind":"video","zIndex":0},{"id":"V2","kind":"overlay","zIndex":10}],"captions":[{"id":"c","startMs":3500,"endMs":4000,"text":"hello"}]})).unwrap()
}
#[test]
fn easing_endpoints_and_math() {
    for e in [
        Easing::Linear,
        Easing::EaseIn,
        Easing::EaseOut,
        Easing::EaseInOut,
        Easing::EaseOutCubic,
        Easing::Spring,
    ] {
        assert!(e.evaluate(0.0).abs() < 1e-10);
        assert!((e.evaluate(1.0) - 1.0).abs() < 1e-10);
        let mut prev = 0.0;
        for i in 0..=100 {
            let v = e.evaluate(i as f64 / 100.0);
            assert!(v >= prev);
            prev = v;
        }
    }
    assert_eq!(Easing::EaseOutCubic.evaluate(0.5), 0.875);
}
#[test]
fn caption_hash_is_local() {
    let a = timeline();
    let mut b = a.clone();
    b.captions[0].text = "changed".into();
    assert_eq!(
        cache::chunk_hash(&a, 0).unwrap(),
        cache::chunk_hash(&b, 0).unwrap()
    );
    assert_ne!(
        cache::chunk_hash(&a, 1).unwrap(),
        cache::chunk_hash(&b, 1).unwrap()
    );
    assert_eq!(cache::diff(&a, &b).unwrap().changed_chunks, vec![1]);
}
#[test]
fn ordering_speed_transition_and_validation() {
    let mut t = timeline();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("asset"), b"test").unwrap();
    t.base_dir = dir.path().into();
    t.assets.push(Asset {
        source_offset_ms:0,
        svg_markup: None,
        id: "a".into(),
        path: "asset".into(),
        kind: AssetKind::Video,
    });
    let c:Clip=serde_json::from_value(serde_json::json!({"id":"z","trackId":"V1","assetId":"a","timelineStartMs":100,"sourceInMs":200,"sourceOutMs":2200,"speed":2,"transitionIn":{"type":"crossfade","durationMs":200}})).unwrap();
    let mut overlay = c.clone();
    overlay.id = "a".into();
    overlay.track_id = "V2".into();
    t.clips = vec![overlay, c];
    assert!(t.validate().is_empty());
    let p = dag::evaluate(&t, 200);
    assert_eq!(p.layers[0].clip_id, "z");
    assert_eq!(p.layers[0].source_time_ms, 400);
    assert_eq!(p.layers[0].opacity, 0.5);
    assert!(dag::evaluate(&t, 1100).layers.is_empty());
    let mut duplicate = t.clips[1].clone();
    duplicate.id = "overlap".into();
    t.clips.push(duplicate);
    let e = t.validate();
    assert!(
        e.iter()
            .any(|e| e.code == "overlap" && e.clip_id.as_deref() == Some("overlap"))
    );
    t.clips[0].speed = 0.0;
    t.clips[0].source_out_ms = 0;
    assert!(t.validate().iter().any(|e| e.code == "speed"));
    assert!(t.validate().iter().any(|e| e.code == "trim"));
}
#[test]
fn negative_timestamp_rejected() {
    let mut v = serde_json::to_value(timeline()).unwrap();
    v["captions"][0]["startMs"] = serde_json::json!(-1);
    assert!(serde_json::from_value::<Timeline>(v).is_err());
}
#[test]
fn structured_negative_trim_error() {
    let mut v = serde_json::to_value(timeline()).unwrap();
    v["clips"] = serde_json::json!([{"id":"bad-clip","trackId":"V1","assetId":"a","timelineStartMs":0,"sourceInMs":-2,"sourceOutMs":1000}]);
    let report = kino::schema::validation_report(v, std::path::PathBuf::new());
    assert_eq!(report["valid"], false);
    assert_eq!(report["errors"][0]["clipId"], "bad-clip");
    assert_eq!(report["errors"][0]["field"], "clips[0].sourceInMs");
}
