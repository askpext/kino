use anyhow::Result;
use serde_json::json;
fn main() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or("demo".into()));
    std::fs::create_dir_all(&dir)?;
    kino::codec::ffmpeg_pipe::checked(kino::codec::ffmpeg_pipe::ffmpeg().args(["-y","-v","error","-f","lavfi","-i","testsrc2=size=640x360:rate=30:duration=4","-f","lavfi","-i",r"aevalsrc=if(lt(t\,1.5)\,0.2*sin(2*PI*440*t)\,if(lt(t\,2.5)\,0\,0.2*sin(2*PI*880*t))):s=48000:d=4","-ac","2","-c:v","libx264","-preset","veryfast","-threads","2","-pix_fmt","yuv420p","-c:a","aac","-shortest"]).arg(dir.join("source.mp4")).output()?)?;
    image::RgbaImage::from_fn(256, 144, |x, y| {
        image::Rgba([255, (x / 2) as u8, (y + 60) as u8, 255])
    })
    .save(dir.join("overlay.png"))?;
    let t = json!({"schemaVersion":1,"canvas":{"width":1280,"height":720,"fps":30,"background":"#101219"},"audio":{"sampleRate":48000,"targetLufs":-14,"cutCrossfadeMs":10},"assets":[{"id":"main","path":"source.mp4","kind":"video"},{"id":"pip","path":"overlay.png","kind":"image"}],"tracks":[{"id":"V1","kind":"video","zIndex":0},{"id":"V2","kind":"overlay","zIndex":10},{"id":"T1","kind":"caption","zIndex":20}],"clips":[{"id":"main","trackId":"V1","assetId":"main","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":4000,"transform":{"scale":{"from":1,"to":1.12,"easing":"ease-out-cubic"}}},{"id":"pip","trackId":"V2","assetId":"pip","timelineStartMs":800,"sourceInMs":0,"sourceOutMs":2800,"transform":{"x":{"from":0.72,"to":0.75,"easing":"spring"},"y":{"from":0.32,"to":0.3},"scale":{"from":0.3,"to":0.36},"rotationDeg":{"from":-6,"to":2}},"style":{"cornerRadiusPx":24,"saturation":0.85},"transitionIn":{"type":"crossfade","durationMs":200}}],"captions":[{"id":"words","startMs":400,"endMs":1800,"text":"Agent-native GPU compositing.","style":"word-highlight","position":"bottom","accentColor":"#FF2E88","words":[{"word":"Agent-native","startMs":400,"endMs":850},{"word":"GPU","startMs":850,"endMs":1200},{"word":"compositing.","startMs":1200,"endMs":1800}]},{"id":"later","startMs":2200,"endMs":3900,"text":"Edit this caption to invalidate only chunk 1.","style":"bold-box","position":"bottom"}]});
    std::fs::write(dir.join("timeline.json"), serde_json::to_vec_pretty(&t)?)?;
    println!("{}", dir.join("timeline.json").display());
    Ok(())
}
