mod fixtures;
use anyhow::Context;
use base64::Engine as _;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::Duration,
};
struct Daemon {
    child: Child,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
}
impl Daemon {
    fn start() -> anyhow::Result<Self> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kino"))
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let input = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            child,
            input,
            lines,
        })
    }
    fn send(&mut self, v: Value) -> anyhow::Result<()> {
        let input = self.input.as_mut().unwrap();
        serde_json::to_writer(&mut *input, &v)?;
        input.write_all(b"\n")?;
        input.flush()?;
        Ok(())
    }
    fn next(&self) -> anyhow::Result<Value> {
        Ok(serde_json::from_str(
            &self.lines.recv_timeout(Duration::from_secs(45))?,
        )?)
    }
    fn call(&mut self, id: u32, method: &str, params: Value) -> anyhow::Result<Value> {
        eprintln!("RPC request {id}: {method}");
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        let response = self
            .next()
            .with_context(|| format!("Waiting for RPC {id}: {method}"))?;
        assert_eq!(response["id"], id, "{response}");
        assert!(response.get("error").is_none(), "{response}");
        Ok(response["result"].clone())
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        self.input.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[test]
fn persistent_session_frames_contact_sheet_validation_and_render_progress() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let mut d = Daemon::start()?;
    let info = d.call(1, "engine.info", json!({}))?;
    assert!(info["adapterName"].is_string());
    assert!(
        info["encoders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e == "libx264")
    );
    let png = f.dir.path().join("frame.png");
    let a = d.call(
        2,
        "frame.render",
        json!({"timeline":f.timeline_path,"atMs":2800,"scale":1,"hud":true,"outputPath":png}),
    )?;
    assert_eq!(a["width"], 160);
    assert!(png.is_file());
    let b = d.call(
        3,
        "frame.render",
        json!({"timeline":f.timeline_path,"atMs":2800,"scale":1,"hud":true}),
    )?;
    let bytes = base64::prelude::BASE64_STANDARD.decode(b["pngBase64"].as_str().unwrap())?;
    assert_eq!(image::load_from_memory(&bytes)?.width(), 160);
    assert!(
        b["renderMs"].as_f64().unwrap() < 5000.0,
        "Warm request unexpectedly slow: {b}"
    );
    let sheet = d.call(
        4,
        "frame.contact_sheet",
        json!({"timeline":f.timeline_path,"count":4,"cols":2,"scale":1}),
    )?;
    let bytes = base64::prelude::BASE64_STANDARD.decode(sheet["pngBase64"].as_str().unwrap())?;
    let image = image::load_from_memory(&bytes)?;
    assert_eq!((image.width(), image.height()), (320, 180));
    let mut bad = serde_json::to_value(&f.timeline)?;
    bad["clips"][0]["sourceInMs"] = json!(-10);
    let validation = d.call(
        5,
        "timeline.validate",
        json!({"timeline":bad,"baseDir":f.dir.path()}),
    )?;
    assert_eq!(validation["valid"], false);
    assert_eq!(validation["errors"][0]["clipId"], "main");
    assert_eq!(validation["errors"][0]["field"], "clips[0].sourceInMs");
    let mut edited = serde_json::to_value(&f.timeline)?;
    edited["captions"][0]["text"] = json!("changed");
    let diff = d.call(
        6,
        "timeline.diff",
        json!({"old":f.timeline_path,"new":edited,"baseDir":f.dir.path()}),
    )?;
    assert_eq!(diff["changedChunks"], json!([1]));
    let analysis = d.call(7, "media.analyze", json!({"mediaPath":f.media}))?;
    assert!(!analysis["silences"].as_array().unwrap().is_empty());
    d.send(json!({"jsonrpc":"2.0","id":8,"method":"render.start","params":{"timeline":f.timeline_path,"outputPath":f.dir.path().join("rpc.mp4"),"cacheDir":f.dir.path().join("cache")}}))?;
    let mut chunks = 0;
    loop {
        let response = d.next()?;
        if response["method"] == "render.progress" {
            assert_eq!(response["params"]["requestId"], 8);
            if response["params"]["progress"]["stage"] == "video" {
                chunks += 1;
            }
        } else {
            assert_eq!(response["id"], 8);
            assert!(response.get("error").is_none(), "{response}");
            assert_eq!(response["result"]["chunksTotal"], 2);
            break;
        }
    }
    assert_eq!(chunks, 2);
    d.send(json!({"jsonrpc":"2.0","method":"engine.info"}))?;
    let info = d.call(9, "engine.info", json!({}))?;
    assert!(info["cacheHits"].as_u64().unwrap() > 0);
    d.send(json!({"jsonrpc":"2.0","id":10,"method":"does.not.exist"}))?;
    assert_eq!(d.next()?["error"]["code"], -32601);
    d.input.as_mut().unwrap().write_all(b"not json\n")?;
    d.input.as_mut().unwrap().flush()?;
    assert_eq!(d.next()?["error"]["code"], -32700);
    d.send(json!([{"jsonrpc":"2.0","id":11,"method":"engine.info"},{"jsonrpc":"2.0","method":"engine.info"},{"jsonrpc":"2.0","id":12,"method":"bad"}]))?;
    let batch = d.next()?;
    assert_eq!(batch.as_array().unwrap().len(), 2);
    assert_eq!(batch[0]["id"], 11);
    assert_eq!(batch[1]["error"]["code"], -32601);
    d.send(json!({"jsonrpc":"2.0","id":13,"method":"frame.render","params":{"timeline":f.timeline_path,"atMs":-1}}))?;
    assert_eq!(d.next()?["error"]["code"], -32602);
    d.input.take();
    assert!(d.child.wait()?.success());
    Ok(())
}
