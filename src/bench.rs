//! Reproducible end-to-end benchmarks. No timings or RSS values are estimated.
use crate::{
    codec::ffmpeg_pipe::{checked, ffmpeg},
    gpu::{Gpu, LayerInput},
    schema::Timeline,
};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessesToUpdate, System};
const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect x="4" y="4" width="192" height="92" rx="12" fill="#142b3b" stroke="#32efbe" stroke-width="4"/><path d="M30 50H170M150 30L170 50L150 70" fill="none" stroke="white" stroke-width="6"/></svg>"##;
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
fn percentiles(values: &[f64]) -> Value {
    let mut s = values.to_vec();
    s.sort_by(f64::total_cmp);
    let q = |p: f64| s[((s.len() - 1) as f64 * p).ceil() as usize];
    json!({"n":s.len(),"p50Ms":q(0.5),"p95Ms":q(0.95),"p99Ms":q(0.99),"samplesMs":values})
}
fn sample_memory(sys: &mut System, root: Pid) -> (u64, u64) {
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut family = HashSet::from([root]);
    loop {
        let before = family.len();
        for (pid, p) in sys.processes() {
            if p.parent().is_some_and(|parent| family.contains(&parent)) {
                family.insert(*pid);
            }
        }
        if before == family.len() {
            break;
        }
    }
    let own = sys.process(root).map(|p| p.memory()).unwrap_or(0);
    let tree = family
        .into_iter()
        .filter_map(|pid| sys.process(pid))
        .map(|p| p.memory())
        .sum();
    (own, tree)
}
fn measured_command(mut command: Command, label: &str) -> Result<Value> {
    eprintln!("{}", json!({"benchmarkStage":label,"state":"started"}));
    let start = Instant::now();
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = Pid::from_u32(child.id());
    let done = Arc::new(AtomicBool::new(false));
    let signal = done.clone();
    let sampler = std::thread::spawn(move || {
        let mut sys = System::new();
        let (mut own, mut tree, mut samples) = (0, 0, 0);
        while !signal.load(Ordering::Relaxed) {
            let (a, b) = sample_memory(&mut sys, pid);
            own = own.max(a);
            tree = tree.max(b);
            samples += 1;
            std::thread::sleep(Duration::from_millis(50));
        }
        (own, tree, samples)
    });
    let mut stdout = child.stdout.take().unwrap();
    let output = std::thread::spawn(move || {
        let mut b = vec![];
        stdout.read_to_end(&mut b).map(|_| b)
    });
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut b = vec![];
        let mut block = [0_u8; 4096];
        loop {
            let n = stderr.read(&mut block)?;
            if n == 0 {
                break;
            }
            b.extend_from_slice(&block[..n]);
            if b.len() > 65536 {
                b.drain(..b.len() - 65536);
            }
        }
        Ok::<_, std::io::Error>(b)
    });
    let status = child.wait()?;
    let elapsed = ms(start);
    done.store(true, Ordering::Relaxed);
    let (rss, tree, samples) = sampler
        .join()
        .map_err(|_| anyhow::anyhow!("RSS sampler panicked"))?;
    let stdout = output.join().unwrap()?;
    let stderr = errors.join().unwrap()?;
    anyhow::ensure!(
        status.success(),
        "{label} failed: {} {}",
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr)
    );
    eprintln!(
        "{}",
        json!({"benchmarkStage":label,"state":"complete","wallMs":elapsed,"peakRssMb":rss as f64/1048576.0})
    );
    Ok(
        json!({"wallMs":elapsed,"peakRssMb":rss as f64/1048576.0,"peakProcessTreeRssMb":tree as f64/1048576.0,"memorySamples":samples,"result":serde_json::from_slice::<Value>(&stdout).ok()}),
    )
}
struct Rpc {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<std::process::ChildStdout>,
    id: u64,
}
impl Rpc {
    fn start(exe: &Path, gpu: Option<&str>, encoder: &str) -> Result<Self> {
        let mut c = Command::new(exe);
        c.args(["serve", "--encoder", encoder]);
        if let Some(g) = gpu {
            c.args(["--gpu", g]);
        }
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Ok(Self {
            child,
            input,
            output,
            id: 0,
        })
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        let request = json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params});
        let input = self.input.as_mut().unwrap();
        serde_json::to_writer(&mut *input, &request)?;
        input.write_all(b"\n")?;
        input.flush()?;
        loop {
            let mut line = String::new();
            anyhow::ensure!(
                self.output.read_line(&mut line)? > 0,
                "Daemon closed stdout"
            );
            let response: Value = serde_json::from_str(&line)?;
            if response["id"] == self.id {
                anyhow::ensure!(response.get("error").is_none(), "RPC failure: {response}");
                return Ok(response["result"].clone());
            }
        }
    }
}
impl Drop for Rpc {
    fn drop(&mut self) {
        self.input.take();
        let _ = self.child.wait();
    }
}
fn scene(dir: &Path, duration: u64) -> Result<Timeline> {
    let mut captions = vec![];
    for start in (0..duration).step_by(2000) {
        let end = (start + 2000).min(duration);
        captions.push(json!({"id":format!("cap-{start}"),"startMs":start,"endMs":end,"text":"GPU motion layers","style":"word-highlight","words":[{"word":"GPU","startMs":start,"endMs":start+(end-start)/3},{"word":"motion","startMs":start+(end-start)/3,"endMs":start+(end-start)*2/3},{"word":"layers","startMs":start+(end-start)*2/3,"endMs":end}]}));
    }
    let mut t: Timeline = serde_json::from_value(
        json!({"schemaVersion":1,"canvas":{"width":1920,"height":1080,"fps":30,"background":"#101018"},"assets":[{"id":"source","path":"source.mp4","kind":"video"},{"id":"pip","path":"pip.png","kind":"image"},{"id":"svg","kind":"svg","svgMarkup":SVG},{"id":"music","path":"music.wav","kind":"audio"}],"tracks":[{"id":"V1","kind":"video","zIndex":0},{"id":"V2","kind":"overlay","zIndex":10},{"id":"V3","kind":"overlay","zIndex":11},{"id":"A1","kind":"audio"}],"clips":[{"id":"main","assetId":"source","trackId":"V1","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":duration,"transform":{"scale":{"from":1,"to":1.12,"easing":"ease-out-cubic"}}},{"id":"pip","assetId":"pip","trackId":"V2","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":duration,"transform":{"x":{"from":0.77,"to":0.77},"y":{"from":0.28,"to":0.28},"scale":{"from":0.2,"to":0.2}},"style":{"cornerRadiusPx":24}},{"id":"svg","assetId":"svg","trackId":"V3","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":duration,"transform":{"x":{"from":0.25,"to":0.25},"y":{"from":0.3,"to":0.3},"scale":{"from":0.2,"to":0.3,"easing":"spring"}}},{"id":"music","assetId":"music","trackId":"A1","timelineStartMs":0,"sourceInMs":0,"sourceOutMs":duration,"volume":0.3}],"captions":captions}),
    )?;
    t.base_dir = dir.into();
    Ok(t)
}
fn fixture(dir: &Path, duration: u64) -> Result<()> {
    eprintln!(
        "{}",
        json!({"benchmarkStage":"generateMedia","seconds":duration})
    );
    checked(
        ffmpeg()
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=960x540:rate=30:duration=10",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=10",
                "-c:v",
                "libx264",
                "-crf",
                "22",
                "-preset",
                "veryfast",
                "-threads",
                "2",
                "-bf",
                "0",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg("-an")
            .arg(dir.join("seed.mp4"))
            .output()?,
    )?;
    checked(
        ffmpeg()
            .args(["-y", "-v", "error", "-stream_loop", "-1", "-i"])
            .arg(dir.join("seed.mp4"))
            .args([
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency=440:sample_rate=48000:duration={duration}"),
                "-t",
                &duration.to_string(),
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-ac",
                "2",
            ])
            .arg(dir.join("source.mp4"))
            .output()?,
    )?;
    checked(
        ffmpeg()
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency=220:sample_rate=48000:duration={duration}"),
                "-ac",
                "2",
                "-c:a",
                "pcm_f32le",
            ])
            .arg(dir.join("music.wav"))
            .output()?,
    )?;
    image::RgbaImage::from_fn(640, 360, |x, y| {
        image::Rgba([220, (x / 3) as u8, (y / 2) as u8, 255])
    })
    .save(dir.join("pip.png"))?;
    let mut svg = crate::svg::SvgRenderer::default();
    svg.rasterize(SVG, (1920, 1080), 0.3)?
        .save(dir.join("svg.png"))?;
    std::fs::create_dir_all(dir.join("fonts"))?;
    std::fs::write(
        dir.join("fonts/NotoSans-Regular.ttf"),
        include_bytes!("../assets/fonts/NotoSans-Regular.ttf"),
    )?;
    Ok(())
}
fn write_timeline(t: &Timeline, path: &Path) -> Result<()> {
    std::fs::write(path, serde_json::to_vec_pretty(t)?)?;
    Ok(())
}
fn ass_time(ms: u64) -> String {
    format!(
        "{}:{:02}:{:02}.{:02}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000 / 10
    )
}
fn write_ass(t: &Timeline, dir: &Path) -> Result<()> {
    let mut text = String::from(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 1920\nPlayResY: 1080\n[V4+ Styles]\nFormat: Name,Fontname,Fontsize,PrimaryColour,SecondaryColour,OutlineColour,BackColour,Bold,Italic,Underline,StrikeOut,ScaleX,ScaleY,Spacing,Angle,BorderStyle,Outline,Shadow,Alignment,MarginL,MarginR,MarginV,Encoding\nStyle: Default,Noto Sans,59,&H00FFFFFF,&H00FFFFFF,&H000C0808,&H000C0808,-1,0,0,0,100,100,0,0,3,6,0,2,192,192,108,1\n[Events]\nFormat: Layer,Start,End,Style,Name,MarginL,MarginR,MarginV,Effect,Text\n",
    );
    for cap in &t.captions {
        for (index, active) in cap.words.iter().enumerate() {
            let words = cap
                .words
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    format!(
                        "{{\\c&H{}&}}{}",
                        if i == index { "882EFF" } else { "FFFFFF" },
                        w.word
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            text.push_str(&format!(
                "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
                ass_time(active.start_ms),
                ass_time(active.end_ms),
                words
            ));
        }
    }
    std::fs::write(dir.join("captions.ass"), text)?;
    Ok(())
}
fn visual_filter(w: u32, h: u32, duration: f64, at: f64) -> String {
    let r = 24.0 * w as f64 / 1920.0;
    let pw = w / 5;
    let ph = h / 5;
    // Frame extraction seeks before decoding. Add its global offset back for
    // motion and subtitle evaluation; all looping still-image inputs start there too.
    let zoom = format!("1+0.12*(1-pow(1-min(1,(on/30+{at})/{duration}),3))");
    let spring = format!("(1-(1+8*t/{duration})*exp(-8*t/{duration}))/(1-9*exp(-8))");
    let alpha = format!(
        "255*clip(0.5-(hypot(max(abs(X-W/2)-(W/2-{r}),0),max(abs(Y-H/2)-(H/2-{r}),0))+min(max(abs(X-W/2)-(W/2-{r}),abs(Y-H/2)-(H/2-{r})),0)-{r}),0,1)"
    );
    format!(
        "[0:v]zoompan=z='{zoom}':x='iw/2-iw/(zoom*2)':y='ih/2-ih/(zoom*2)':d=1:s={w}x{h}:fps=30,setpts=PTS+{at}/TB[base];[1:v]scale={pw}:{ph},format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='{alpha}',setpts=PTS+{at}/TB[pip];[2:v]format=rgba,setpts=PTS+{at}/TB,scale=w='{w}*(0.2+0.1*{spring})':h=-1:eval=frame[svg];[base][pip]overlay=x=W*0.77-w/2:y=H*0.28-h/2:shortest=1[p];[p][svg]overlay=x=W*0.25-w/2:y=H*0.3-h/2:shortest=1,subtitles=filename=captions.ass:fontsdir=fonts,format=yuv420p[outv]"
    )
}
fn raw_visual(dir: &Path, w: u32, h: u32, duration: f64, at_ms: u64) -> Command {
    let mut c = ffmpeg();
    c.current_dir(dir).args([
        "-y",
        "-v",
        "error",
        "-threads",
        "2",
        "-ss",
        &format!("{:.6}", at_ms as f64 / 1000.0),
        "-i",
        "source.mp4",
        "-loop",
        "1",
        "-framerate",
        "30",
        "-i",
        "pip.png",
        "-loop",
        "1",
        "-framerate",
        "30",
        "-i",
        "svg.png",
        "-filter_complex_threads",
        "2",
        "-filter_complex",
        &visual_filter(w, h, duration, at_ms as f64 / 1000.0),
        "-map",
        "[outv]",
        "-an",
    ]);
    c
}
fn raw_frame(dir: &Path, at: u64, duration: f64, path: &Path) -> Result<()> {
    checked(
        raw_visual(dir, 480, 270, duration, at)
            .args(["-frames:v", "1", "-threads", "1"])
            .arg(path)
            .output()?,
    )?;
    Ok(())
}
fn agent_loop(
    exe: &Path,
    dir: &Path,
    t: &Timeline,
    gpu: Option<&str>,
    encoder: &str,
) -> Result<(Value, Value)> {
    write_ass(t, dir)?;
    let path = dir.join("vision.json");
    write_timeline(t, &path)?;
    let mut rpc = Rpc::start(exe, gpu, encoder)?;
    let info = rpc.call("engine.info", json!({}))?;
    let output = dir.join("vision.png");
    rpc.call(
        "frame.render",
        json!({"timeline":path,"atMs":0,"scale":0.25,"outputPath":output}),
    )?;
    let mut rows = vec![];
    let mut random = 0x4b494e4f_u64;
    for mode in ["sequential", "random"] {
        let mut kino = vec![];
        let mut raw = vec![];
        for i in 0..50 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            let at = if mode == "sequential" {
                i * 1000 / 30
            } else {
                random % t.duration_ms().saturating_sub(100).max(1)
            };
            let start = Instant::now();
            rpc.call(
                "frame.render",
                json!({"timeline":path,"atMs":at,"scale":0.25,"outputPath":output}),
            )?;
            kino.push(ms(start));
            let start = Instant::now();
            raw_frame(
                dir,
                at,
                t.duration_ms() as f64 / 1000.0,
                &dir.join("raw-frame.png"),
            )?;
            raw.push(ms(start));
        }
        rows.push(json!({"workload":mode,"kino":percentiles(&kino),"ffmpeg":percentiles(&raw)}));
        eprintln!(
            "{}",
            json!({"benchmarkStage":"agentVision","mode":mode,"state":"complete"})
        );
    }
    let mut kino = vec![];
    let mut raw = vec![];
    for i in 0..5 {
        let start = Instant::now();
        rpc.call("frame.contact_sheet",json!({"timeline":path,"fromMs":i*100,"toMs":t.duration_ms()-1,"count":8,"cols":4,"scale":0.25,"outputPath":dir.join("sheet.png")}))?;
        kino.push(ms(start));
        let start = Instant::now();
        let mut sheet = image::RgbaImage::new(1920, 540);
        for tile in 0..8 {
            let at = i * 100 + (t.duration_ms() - 1 - i * 100) * tile / 7;
            let file = dir.join("raw-frame.png");
            raw_frame(dir, at, t.duration_ms() as f64 / 1000.0, &file)?;
            image::imageops::replace(
                &mut sheet,
                &image::open(file)?.to_rgba8(),
                ((tile % 4) * 480) as i64,
                ((tile / 4) * 270) as i64,
            );
        }
        sheet.save(dir.join("raw-sheet.png"))?;
        raw.push(ms(start));
    }
    rows.push(
        json!({"workload":"contact-sheet-8","kino":percentiles(&kino),"ffmpeg":percentiles(&raw)}),
    );
    Ok((json!(rows), info))
}
fn render_command(
    exe: &Path,
    timeline: &Path,
    output: &Path,
    cache: &Path,
    gpu: Option<&str>,
    encoder: &str,
) -> Command {
    let mut c = Command::new(exe);
    c.arg("render")
        .arg(timeline)
        .arg("-o")
        .arg(output)
        .arg("--cache-dir")
        .arg(cache)
        .args(["--encoder", encoder, "--json"]);
    if let Some(g) = gpu {
        c.args(["--gpu", g]);
    }
    c
}
fn audio_filter(duration: f64) -> String {
    let end = duration - 0.01;
    format!(
        "[0:a]aformat=sample_rates=48000:channel_layouts=stereo,afade=t=in:d=0.01,afade=t=out:st={end}:d=0.01[voice];[1:a]volume=0.3,afade=t=in:d=0.01,afade=t=out:st={end}:d=0.01[music];[voice][music]amix=inputs=2:normalize=0[mix]"
    )
}
fn raw_full(dir: &Path, duration: f64, encoder: &str) -> Result<Value> {
    let start = Instant::now();
    let filter = audio_filter(duration) + ";[mix]loudnorm=I=-14:TP=-1:LRA=11:print_format=json[a]";
    let o = checked(
        ffmpeg()
            .current_dir(dir)
            .args([
                "-v",
                "info",
                "-i",
                "source.mp4",
                "-i",
                "music.wav",
                "-filter_complex",
                &filter,
                "-map",
                "[a]",
                "-t",
                &duration.to_string(),
                "-f",
                "null",
                "-",
            ])
            .output()?,
    )?;
    let log = String::from_utf8_lossy(&o.stderr);
    let stats: Value = serde_json::from_str(
        &log[log.rfind('{').context("Missing loudnorm JSON")?..=log.rfind('}').unwrap()],
    )?;
    let norm = format!(
        "loudnorm=I=-14:TP=-1:LRA=11:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true",
        stats["input_i"].as_str().unwrap(),
        stats["input_tp"].as_str().unwrap(),
        stats["input_lra"].as_str().unwrap(),
        stats["input_thresh"].as_str().unwrap(),
        stats["target_offset"].as_str().unwrap()
    );
    let af = audio_filter(duration).replace("[1:a]", "[3:a]");
    let filter = visual_filter(1920, 1080, duration, 0.0)
        + ";"
        + &af
        + ";[mix]"
        + &norm
        + ",aresample=48000[a]";
    let mut c = ffmpeg();
    c.current_dir(dir).args([
        "-y",
        "-v",
        "error",
        "-threads",
        "2",
        "-i",
        "source.mp4",
        "-loop",
        "1",
        "-framerate",
        "30",
        "-i",
        "pip.png",
        "-loop",
        "1",
        "-framerate",
        "30",
        "-i",
        "svg.png",
        "-i",
        "music.wav",
        "-filter_complex_threads",
        "2",
        "-filter_complex",
        &filter,
        "-map",
        "[outv]",
        "-map",
        "[a]",
        "-c:v",
        encoder,
        "-pix_fmt",
        "yuv420p",
        "-g",
        "60",
        "-bf",
        "0",
        "-threads",
        "2",
    ]);
    if encoder == "libx264" {
        c.args(["-preset", "veryfast", "-crf", "18", "-sc_threshold", "0"]);
    } else if encoder == "h264_nvenc" {
        c.args(["-preset", "p4", "-cq", "20"]);
    }
    c.args([
        "-c:a",
        "aac",
        "-b:a",
        "192k",
        "-ar",
        "48000",
        "-t",
        &duration.to_string(),
        "-movflags",
        "+faststart",
        "ffmpeg.mp4",
    ]);
    let mut result = measured_command(c, "ffmpegFull")?;
    result["wallMs"] = json!(ms(start));
    Ok(result)
}
fn ceiling(gpu: Option<&str>) -> Result<Value> {
    let mut gpu = Gpu::with_selection(gpu)?;
    let textures: Vec<_> = (0..4)
        .map(|i| {
            image::RgbaImage::from_fn(1920, 1080, |x, y| {
                image::Rgba([
                    (x / 9 + i * 30) as u8,
                    (y / 5 + i * 20) as u8,
                    80 + i as u8 * 20,
                    255,
                ])
            })
        })
        .collect();
    let layers: Vec<_> = textures
        .iter()
        .enumerate()
        .map(|(i, img)| {
            let mut l = LayerInput::plain(img);
            l.scale = 1.0 - i as f32 * 0.15;
            l.rotation_deg = i as f32 * 3.0;
            l.opacity = 0.7;
            l.radius = 30.0;
            l
        })
        .collect();
    let prepared = gpu.prepare(1920, 1080, &layers);
    for _ in 0..5 {
        gpu.composite_prepared(1920, 1080, [0, 0, 0, 255], &prepared)?;
    }
    let mut times = vec![];
    let start = Instant::now();
    for _ in 0..300 {
        let frame = Instant::now();
        let image = gpu.composite_prepared(1920, 1080, [0, 0, 0, 255], &prepared)?;
        std::hint::black_box(image);
        times.push(ms(frame));
    }
    let elapsed = ms(start);
    Ok(
        json!({"frames":300,"layers":4,"width":1920,"height":1080,"elapsedMs":elapsed,"fps":300000.0/elapsed,"meanGpuReadbackMs":elapsed/300.0,"latency":percentiles(&times)}),
    )
}
fn source_hash() -> Result<String> {
    macro_rules! hash_sources {($($path:literal),* $(,)?)=>{{let mut hash=blake3::Hasher::new();$(hash.update($path.as_bytes());hash.update(include_bytes!($path));)*hash.finalize().to_hex().to_string()}};}
    Ok(hash_sources!(
        "../Cargo.toml",
        "../Cargo.lock",
        "analyze.rs",
        "audio.rs",
        "bench.rs",
        "cache.rs",
        "cli.rs",
        "codec/ffmpeg_pipe.rs",
        "codec/mod.rs",
        "dag.rs",
        "engine.rs",
        "gpu/compositor.rs",
        "gpu/mod.rs",
        "gpu/shaders/composite.wgsl",
        "lib.rs",
        "main.rs",
        "render.rs",
        "rpc.rs",
        "schema.rs",
        "svg.rs",
        "text.rs",
        "../assets/fonts/NotoSans-Regular.ttf"
    ))
}

pub fn run(
    quick: bool,
    out_md: &Path,
    out_json: &Path,
    gpu: Option<&str>,
    encoder: &str,
) -> Result<()> {
    anyhow::ensure!(
        quick || !cfg!(debug_assertions),
        "Full benchmark requires an optimized release binary"
    );
    let work = tempfile::tempdir()?;
    let dir = work.path();
    let duration = if quick { 10 } else { 60 };
    let scaling = if quick { [10, 30, 120] } else { [10, 60, 300] };
    fixture(dir, *scaling.iter().max().unwrap())?;
    let exe = std::env::current_exe()?;
    let mut t = scene(dir, duration * 1000)?;
    let (vision, engine_info) = agent_loop(&exe, dir, &t, gpu, encoder)?;
    let timeline = dir.join("timeline.json");
    let edited_path = dir.join("edited.json");
    write_timeline(&t, &timeline)?;
    let cache = dir.join("edit-cache");
    let output = dir.join("kino.mp4");
    let cold = measured_command(
        render_command(&exe, &timeline, &output, &cache, gpu, encoder),
        "kinoCold",
    )?;
    let edit_ms = if quick { 4000 } else { 42000 };
    let cap = t
        .captions
        .iter_mut()
        .find(|c| c.start_ms == edit_ms)
        .context("Missing benchmark caption")?;
    cap.text = "EDITED motion layers".into();
    cap.words[0].word = "EDITED".into();
    write_timeline(&t, &edited_path)?;
    let incremental = measured_command(
        render_command(&exe, &edited_path, &output, &cache, gpu, encoder),
        "kinoIncremental",
    )?;
    anyhow::ensure!(
        incremental["result"]["chunksCached"].as_u64().unwrap_or(0) > 0,
        "Incremental benchmark did not reuse chunks"
    );
    write_ass(&t, dir)?;
    let used = cold["result"]["encoderUsed"]
        .as_str()
        .context("Missing encoder telemetry")?
        .to_owned();
    let raw = raw_full(dir, duration as f64, &used)?;
    let mut scales = vec![];
    for seconds in scaling {
        let job = tempfile::tempdir_in(dir)?;
        let scene = scene(dir, seconds * 1000)?;
        let path = job.path().join("timeline.json");
        let mut scene = scene;
        scene.base_dir = dir.into();
        for a in &mut scene.assets {
            if a.svg_markup.is_none() {
                a.path = dir.join(&a.path);
            }
        }
        write_timeline(&scene, &path)?;
        let mut measure = measured_command(
            render_command(
                &exe,
                &path,
                &job.path().join("out.mp4"),
                &job.path().join("cache"),
                gpu,
                encoder,
            ),
            &format!("scaling{seconds}s"),
        )?;
        measure["durationSeconds"] = json!(seconds);
        measure["realtimeX"] = json!(seconds as f64 * 1000.0 / measure["wallMs"].as_f64().unwrap());
        scales.push(measure);
    }
    eprintln!(
        "{}",
        json!({"benchmarkStage":"compositorCeiling","state":"started"})
    );
    let gpu_ceiling = ceiling(gpu)?;
    let mut system = System::new_all();
    system.refresh_all();
    let ffmpeg_version = Command::new("ffmpeg").arg("-version").output()?;
    let profile = json!({"os":System::long_os_version(),"arch":std::env::consts::ARCH,"cpu":system.cpus().first().map(|c|c.brand()),"logicalCpus":system.cpus().len(),"physicalRamMb":system.total_memory() as f64/1048576.0,"engine":engine_info,"encoderUsed":used,"ffmpeg":String::from_utf8_lossy(&ffmpeg_version.stdout).lines().next(),"kinoVersion":env!("CARGO_PKG_VERSION"),"build":if cfg!(debug_assertions){"debug"}else{"release"},"sourceBlake3":source_hash()?,"unixTimestamp":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs()});
    let report = json!({"schemaVersion":1,"quick":quick,"machine":profile,"workload":{"sourceWidth":960,"sourceHeight":540,"canvasWidth":1920,"canvasHeight":1080,"fps":30,"editDurationSeconds":duration,"editTimestampMs":edit_ms,"seed":"0x4b494e4f","memorySampleIntervalMs":50},"agentVision":vision,"incrementalEdit":{"cold":cold,"incremental":incremental,"ffmpeg":raw,"speedup":cold["wallMs"].as_f64().unwrap()/incremental["wallMs"].as_f64().unwrap()},"scaling":scales,"compositorCeiling":gpu_ceiling});
    std::fs::write(out_json, serde_json::to_vec_pretty(&report)?)?;
    std::fs::write(out_md, markdown(&report))?;
    println!(
        "{}",
        json!({"outMd":out_md,"outJson":out_json,"quick":quick,"sourceBlake3":report["machine"]["sourceBlake3"]})
    );
    Ok(())
}
fn number(v: &Value) -> String {
    v.as_f64()
        .map(|n| format!("{n:.2}"))
        .unwrap_or_else(|| v.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_ffmpeg_baseline_and_os_memory_sampler() -> Result<()> {
        let work = tempfile::tempdir()?;
        fixture(work.path(), 2)?;
        let t = scene(work.path(), 2000)?;
        write_ass(&t, work.path())?;
        let png = work.path().join("frame.png");
        raw_frame(work.path(), 1000, 2.0, &png)?;
        let image = image::open(png)?;
        assert_eq!((image.width(), image.height()), (480, 270));
        let measured = raw_full(work.path(), 2.0, "libx264")?;
        assert!(measured["peakRssMb"].as_f64().unwrap() > 0.0);
        assert!(measured["memorySamples"].as_u64().unwrap() > 0);
        let p = crate::codec::ffmpeg_pipe::probe_file(&work.path().join("ffmpeg.mp4"))?;
        assert_eq!(p["streams"].as_array().unwrap().len(), 2);
        assert!((p["format"]["duration"].as_str().unwrap().parse::<f64>()? - 2.0).abs() < 0.1);
        Ok(())
    }
}
fn markdown(r: &Value) -> String {
    let m = &r["machine"];
    let mut s = format!(
        "# KINO v0.2 reproducible benchmarks\n\nMode: **{}**. These are measured results from one run on this machine, not portable performance promises.\n\n## Machine and build\n\n```json\n{}\n```\n\nReproduce with `kino bench --out-md BENCHMARKS.md --out-json bench.json`. Use `--gpu <index|name>` and `--encoder libx264|nvenc|videotoolbox|amf|qsv|auto` for explicit routing. The source BLAKE3 covers Cargo manifests and all engine source/shaders.\n\n## 1. Warm agent vision loop\n\n480×270 PNGs with rounded PiP, animated SVG and active-word captions. KINO is a live stdio child; latency includes JSON round-trip and PNG writing, excludes daemon startup. The deterministic seed is recorded in JSON. Each row contains 50 sequential or 50 random frame requests, or 5 eight-tile sheets.\n\n| Workload | Engine | n | p50 ms | p95 ms | p99 ms |\n|---|---|---:|---:|---:|---:|\n",
        if r["quick"] == true {
            "QUICK (development only)"
        } else {
            "FULL RELEASE"
        },
        serde_json::to_string_pretty(m).unwrap()
    );
    for row in r["agentVision"].as_array().unwrap() {
        for (key, label) in [("kino", "KINO serve"), ("ffmpeg", "FFmpeg CLI")] {
            let v = &row[key];
            s.push_str(&format!(
                "| {} | {label} | {} | {} | {} | {} |\n",
                row["workload"].as_str().unwrap(),
                v["n"],
                number(&v["p50Ms"]),
                number(&v["p95Ms"]),
                number(&v["p99Ms"])
            ));
        }
    }
    s.push_str("\n## 2. Incremental edit versus full FFmpeg render\n\n1080p30 video with eased zoom, rounded image PiP, animated SVG callout, word-level captions and two-track -14 LUFS audio. Source media is 960×540p30, encoded from a deterministic ten-second testsrc2/tone seed and stream-looped to the full source duration. All timeline/render durations are real; input generation is excluded from timers. Only the caption at the recorded edit timestamp changes.\n\n| Run | Wall seconds | Cached / total chunks | Process peak RSS MiB | Process-tree peak MiB |\n|---|---:|---:|---:|---:|\n");
    for (key, label) in [
        ("cold", "KINO cold"),
        ("incremental", "KINO incremental"),
        ("ffmpeg", "FFmpeg full edited render"),
    ] {
        let v = &r["incrementalEdit"][key];
        s.push_str(&format!(
            "| {label} | {:.2} | {} / {} | {} | {} |\n",
            v["wallMs"].as_f64().unwrap() / 1000.0,
            v["result"]["chunksCached"],
            v["result"]["chunksTotal"],
            number(&v["peakRssMb"]),
            number(&v["peakProcessTreeRssMb"])
        ));
    }
    s.push_str(&format!("\nCold/incremental speedup: **{}×**. FFmpeg timing includes an audio-only measurement pass, then a complete filter_complex re-render with zoompan, SDF alpha via geq, SVG PNG scaling/motion, libass active-word events, amix and measured two-pass loudnorm. The SVG asset is pre-rasterized at its maximum rendered size for FFmpeg; KINO rasterizes vectors as size changes. Text rasterizers and resampling kernels differ, so these are feature-equivalent workloads, not pixel-identical encodes. Raw sheets use eight independent CLI frame jobs plus PNG tiling; there is no persistent FFmpeg baseline daemon.\n\n## 3. Duration and measured memory scaling\n\nEach row is a fresh isolated KINO CLI process and empty cache, with the same layer density. Wall time includes engine startup/probes, mixing, normalization and muxing. RSS is observed from the OS through sysinfo at 50ms intervals, not calculated from frame sizes. Tree RSS sums the simultaneously resident KINO and descendant FFmpeg processes. Sampled maxima may miss short bursts; they are not kernel high-water counters.\n\n| Duration s | Wall s | Realtime × | KINO peak RSS MiB | Tree peak MiB | Samples |\n|---:|---:|---:|---:|---:|---:|\n",number(&r["incrementalEdit"]["speedup"])));
    for v in r["scaling"].as_array().unwrap() {
        s.push_str(&format!(
            "| {} | {:.2} | {} | {} | {} | {} |\n",
            v["durationSeconds"],
            v["wallMs"].as_f64().unwrap() / 1000.0,
            number(&v["realtimeX"]),
            number(&v["peakRssMb"]),
            number(&v["peakProcessTreeRssMb"]),
            v["memorySamples"]
        ));
    }
    let c = &r["compositorCeiling"];
    s.push_str(&format!("\nThe streaming mixer has fixed two-second output windows and bounded source windows (scaled by clip speed), independent of duration. A 10/60/300s test verifies identical peak audio-buffer allocations. Process RSS also includes driver caches, font/SVG caches and allocator retention; these tables should be inspected rather than interpreted as a universal O(1) process-memory guarantee.\n\n## 4. Prepared wgpu compositor ceiling\n\nFour pre-uploaded 1080p RGBA layers, five warmup frames, 300 measured frames. No FFmpeg, files, rasterization, hashing, texture uploads or bind-group construction occur inside the timed loop. Host wall time includes command submission, GPU compositing, synchronization, RGBA readback/allocation/copy. It is not a GPU timestamp-query measurement.\n\n| Frames | Layers | FPS | Mean GPU + readback ms | p50 ms | p95 ms | p99 ms |\n|---:|---:|---:|---:|---:|---:|---:|\n| 300 | 4 | {} | {} | {} | {} | {} |\n\n## Interpretation and limits\n\nCompare the actual tables: warm cached edits avoid video work, while a simple single-stream transcode without compositing remains better served directly by FFmpeg. Hardware comparisons are available only when the real two-frame probe succeeds; a machine exposing only libx264 cannot establish NVENC/AMF/QSV/VideoToolbox performance. Results are a single run, affected by OS load, power/thermal state and shared integrated-GPU memory. JSON retains individual latency samples and exact configuration. Media/cache/output scratch files are auto-cleaned when the benchmark exits.\n\nOne initial debug visual-test run aborted on a native ptr::copy_nonoverlapping precondition; it did not reproduce in an isolated run, five subsequent visual suites, or the final accumulated suite. Root cause remains unconfirmed; no stability guarantee is inferred from passing tests.\n",number(&c["fps"]),number(&c["meanGpuReadbackMs"]),number(&c["latency"]["p50Ms"]),number(&c["latency"]["p95Ms"]),number(&c["latency"]["p99Ms"])));
    s
}
