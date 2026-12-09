#![allow(dead_code)]
use kino::schema::Timeline;
use std::path::PathBuf;
pub struct Fixture {
    pub dir: tempfile::TempDir,
    pub media: PathBuf,
    pub timeline: Timeline,
    pub timeline_path: PathBuf,
}
pub fn fixture() -> anyhow::Result<Fixture> {
    let dir = tempfile::tempdir()?;
    let media = dir.path().join("source.mp4");
    let output=std::process::Command::new("ffmpeg").args(["-y","-hide_banner","-v","error","-f","lavfi","-i","testsrc2=size=160x90:rate=12:duration=4","-f","lavfi","-i",r"aevalsrc=if(lt(t\,1.5)\,0.2*sin(2*PI*440*t)\,if(lt(t\,2.5)\,0\,0.2*sin(2*PI*880*t))):s=48000:d=4","-ac","2","-c:v","libx264","-preset","ultrafast","-pix_fmt","yuv420p","-threads","1","-c:a","aac","-shortest"]).arg(&media).output()?;
    anyhow::ensure!(
        output.status.success(),
        "Fixture FFmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    image::RgbaImage::from_fn(80, 45, |x, y| {
        image::Rgba([240, x as u8 * 2, y as u8 * 4, 255])
    })
    .save(dir.path().join("overlay.png"))?;
    let mut timeline: Timeline = serde_json::from_value(
        serde_json::json!({"schemaVersion":1,"canvas":{"width":160,"height":90,"fps":12},"assets":[{"id":"video","path":"source.mp4","kind":"video"},{"id":"overlay","path":"overlay.png","kind":"image"}],"tracks":[{"id":"V1","kind":"video","zIndex":0},{"id":"V2","kind":"overlay","zIndex":10}],"clips":[{"id":"main","trackId":"V1","assetId":"video","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000,"transform":{"scale":{"from":1,"to":1.12,"easing":"ease-out-cubic"}}},{"id":"pip","trackId":"V2","assetId":"overlay","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000,"transform":{"x":{"from":0.75,"to":0.75},"y":{"from":0.3,"to":0.3},"scale":{"from":0.35,"to":0.35}},"style":{"cornerRadiusPx":8}}],"captions":[{"id":"caption","startMs":2500,"endMs":3900,"text":"KINO GPU"}]}),
    )?;
    timeline.base_dir = dir.path().into();
    let timeline_path = dir.path().join("timeline.json");
    std::fs::write(&timeline_path, serde_json::to_vec_pretty(&timeline)?)?;
    Ok(Fixture {
        dir,
        media,
        timeline,
        timeline_path,
    })
}
