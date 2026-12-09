# KINO

An open-source, headless GPU video compositor for AI agents, TUIs such as SPLICE,
and automation pipelines. Feed it a versioned JSON timeline; get preview PNG/RGBA
frames, timestamped contact sheets, media telemetry, or incrementally cached MP4s.
There is no window, UI framework, or application event loop.

## Build and try it

Requires Rust 1.92+ and `ffmpeg` / `ffprobe` on PATH. FFmpeg must include libx264,
AAC, and the standard audio filters. Compilation uses Rust crates without
libclang, vcpkg, FFmpeg headers, Skia, OpenCV, or native codec bindings.
BLAKE3 uses its pure-Rust implementation. The normal platform Rust linker is
still required. A bundled Noto Sans font works without installed fonts; its OFL
license is in `assets/fonts/OFL.txt`.

```sh
cargo build --release
cargo test
cargo run --example adapter
cargo run --example demo -- demo

kino validate demo/timeline.json --json
kino frame demo/timeline.json --at 1200 --scale 0.25 --hud -o demo/frame.png
kino contact-sheet demo/timeline.json --from 0 --to 4000 --count 8 --cols 4 -o demo/sheet.png
kino analyze demo/source.mp4 --noise-db -32 --min-silence-ms 350 --json
kino render demo/timeline.json -o demo/out.mp4 --cache-dir .kino-cache --json
kino serve
```

Use `target/release/kino` (Windows: `target\release\kino.exe`) or `cargo install
--path .` to make `kino` available. If building inside a synced folder causes
artifact errors, point `CARGO_TARGET_DIR` at a local directory outside the sync
root. `WGPU_BACKEND` can select a backend for troubleshooting. Adapter selection
prefers hardware and retries with a fallback adapter; CI needs a software adapter
such as Mesa lavapipe when no physical GPU is available.

## Architecture

```text
CLI / newline-delimited JSON-RPC
           |
timeline.v1 -> validation -> deterministic FramePlan / AudioPlan
                                  |                |
                   persistent FFmpeg decoder    48k stereo PCM
                   + CPU frame LRU                  |
                                  |          gain/speed mixing
                     cosmic-text + tiny-skia  boundary fades
                                  |          two-pass loudnorm
                      headless wgpu compositor       |
                      + GPU texture LRU              |
                         /           \               |
                   PNG / RGBA     H.264 GOP chunks ---+
                                       |
                              concat + AAC mux -> MP4
```

`schema.rs` owns the IR and structured validation; `dag.rs` evaluates it without
media decoding. `cache.rs` hashes visual plans. `codec/` is the replaceable
decoder/encoder boundary; its default implementation uses FFmpeg subprocesses.
`gpu/` contains the WGSL affine transform, rounded SDF mask, alpha blend, color
grade, and offscreen readback. `text.rs`, `audio.rs`, and `analyze.rs` provide
captions, mixing, and semantic telemetry. `render.rs` and `rpc.rs` share `Engine`.
The library exposes these modules directly; for example:

```rust,no_run
use kino::{engine::Engine, schema::Timeline};
fn main() -> anyhow::Result<()> {
    let timeline = Timeline::load("demo/timeline.json")?;
    timeline.ensure_valid()?;
    let mut engine = Engine::new(None)?;
    engine.frame(&timeline, 1200, 0.25, true)?.save("preview.png")?;
    Ok(())
}
```

## Timeline v1

The formal contract is [timeline.v1.schema.json](schemas/timeline.v1.schema.json).
The demo generator writes a complete example with motion, rounded PiP, captions,
word timings, and synthetic audio containing a one-second silence gap.

```json
{
  "schemaVersion": 1,
  "canvas": {"width": 1920, "height": 1080, "fps": 30, "background": "#000000"},
  "assets": [{"id": "main", "path": "talk.mp4", "kind": "video"}],
  "tracks": [{"id": "V1", "kind": "video", "zIndex": 0, "muted": false}],
  "clips": [{
    "id": "c1", "trackId": "V1", "assetId": "main",
    "timelineStartMs": 0, "sourceInMs": 0, "sourceOutMs": 4000,
    "speed": 1.0, "volume": 1.0,
    "transform": {"scale": {"from": 1.0, "to": 1.12, "easing": "ease-out-cubic"}}
  }],
  "captions": [{"id": "cap1", "startMs": 200, "endMs": 2000,
    "text": "Agent-native GPU compositing.", "style": "bold-box", "position": "bottom"}]
}
```

* All timestamps are unsigned integer milliseconds. Active intervals are
  `[startMs, endMs)`; clip duration is `ceil((sourceOutMs-sourceInMs)/speed)`.
  Asset paths resolve relative to the timeline file, not the caller's directory.
* Canvas dimensions are 1..8192; fps is an integer 1..240. H.264 export requires
  even dimensions. Frame timestamps use `floor(frameIndex*1000/fps)`.
* Tracks are `video`, `overlay`, `audio`, or `caption`. Visual clips sort by
  `zIndex`, then `clipId` for deterministic ties. Same-track video overlaps are
  errors; use overlay tracks for overlapping layers. `muted` suppresses audio.
  Captions are global overlays above visual clips; T1 is reserved for client
  organization and does not control their ordering or visibility.
* `x`/`y` are normalized canvas centers (defaults 0.5/0.5). `scale` multiplies
  aspect-fit size (default 1); rotation is clockwise degrees; opacity defaults
  to 1. Animated values contain `from`, `to`, and optional `easing`: `linear`,
  `ease-in`, `ease-out`, `ease-in-out`, `ease-out-cubic`, or endpoint-normalized
  critically damped `spring`. Clip speed supports 0.05..16.
* Styles: `cornerRadiusPx` in canvas pixels; `brightness` -1..1, `contrast` and
  `saturation` 0..10 (defaults 0, 1, 1). `transitionIn` supports `crossfade`
  with `durationMs`, fading the incoming layer over layers beneath it. Place
  incoming media on an overlay track to dissolve two overlapping sources.
* Captions use `bold-box`, `minimal`, or `word-highlight`, with `top`, `center`,
  or `bottom` positioning and 10% safe margins. `accentColor` is `#RRGGBB` or
  `#RRGGBBAA`. `words[]` supplies ordered, nonoverlapping absolute timeline
  `startMs` / `endMs` intervals and `word` text. The highlight style shapes those
  words and colors the active word. `--font <font.ttf>` overrides the sans family.
* Audio defaults: 48000 Hz stereo, -14 LUFS, 10 ms linear boundary fades. Gain
  and speed apply per clip; overlapping tracks sum. Resampling changes pitch.
  FFmpeg performs a measured two-pass EBU loudness pass with a -1 dBTP ceiling.

`validate` rejects missing files/references, unsupported versions/fields,
duplicate IDs, invalid trims/speeds, overlapping video clips, malformed word
timings, and invalid transforms/styles. Errors include `code`, `clipId`, `field`,
`message`, and `hint`; syntactically valid negative trims identify the exact clip.
Validation does not decode assets to check their trim against media duration.

## CLI

All commands accept `--json`; stdout always contains machine-readable JSON.
Progress goes to stderr. Failures return a nonzero exit status and a JSON error.

| Command | Result |
|---|---|
| `validate <timeline>` | `{valid, errors[]}` |
| `diff <old> <new>` | Changed zero-based 2s chunk indices, rerender fraction, conservative audio-change flag |
| `frame <timeline> --at <ms> [--scale 0.5] [--hud] -o frame.png` | PNG plus dimensions/render time |
| `contact-sheet <timeline> --from <ms> --to <ms> --count 8 --cols 4 [--scale 0.25] [--hud] -o sheet.png` | Tiled PNG with timecode/frame number on every tile |
| `analyze <media> [--noise-db -32] [--min-silence-ms 350]` | Duration, fps/codecs, silence intervals, 100ms RMS dBFS energy, scene-change times, dimension/orientation checks |
| `render <timeline> -o out.mp4 [--cache-dir <dir>]` | Chunk totals/hits/renders, elapsed time, encoder, output path |
| `serve [--font <path>]` | Persistent JSON-RPC stdio daemon |

Contact-sheet range endpoints are included; `to` at/after the timeline end clamps
to its last millisecond. HUD adds safe-zone guides. Preview scale is (0, 2],
subject to GPU limits. Contact sheets are capped at 256 tiles / 64 megapixels.

## JSON-RPC 2.0

Start one `kino serve` child and keep stdin/stdout open. Send one UTF-8 JSON
request per line, terminated by `\n`. Responses preserve the request ID;
notifications have no response. Batches are supported. Stdout is protocol-only;
diagnostics stay on stderr. EOF shuts down the GPU and codec workers.

Each method takes named object params. `timeline`, `old`, and `new` accept either
a timeline file path or an inline timeline object. Inline assets resolve against
`baseDir` (default daemon working directory).

| Method | Params |
|---|---|
| `engine.info` | `{}` |
| `timeline.validate` | `{timeline, baseDir?}` |
| `timeline.diff` | `{old, new, baseDir?}` |
| `frame.render` | `{timeline, atMs, scale?, hud?, outputPath?, format?}` |
| `frame.contact_sheet` | `{timeline, fromMs?, toMs?, count?, cols?, scale?, hud?, outputPath?}` |
| `media.analyze` | `{mediaPath, noiseDb?, minSilenceMs?}` |
| `render.start` | `{timeline, outputPath, cacheDir?}` |

Frame methods return `{width, height, renderMs, outputPath}` when a destination
is supplied. Otherwise they return `pngBase64`, or `rgbaBase64` for `format:
"rgba"` (packed straight RGBA8, row-major). `renderMs` includes timeline loading,
validation, decoding/compositing, and PNG encoding or writing, after daemon startup.
The device, font raster cache, decoded-frame LRU, and GPU texture LRU remain warm.

```json
{"jsonrpc":"2.0","id":1,"method":"engine.info","params":{}}
{"jsonrpc":"2.0","id":2,"method":"frame.render","params":{"timeline":"demo/timeline.json","atMs":1200,"scale":0.25,"outputPath":"demo/preview.png"}}
{"jsonrpc":"2.0","id":3,"method":"render.start","params":{"timeline":"demo/timeline.json","outputPath":"demo/out.mp4"}}
```

`render.start` emits `render.progress` notifications before its final response:

```json
{"jsonrpc":"2.0","method":"render.progress","params":{"requestId":3,"progress":{"stage":"video","chunkIndex":0,"chunksTotal":2,"chunksCached":0,"chunksRendered":1,"cached":false,"encoderUsed":"libx264","fraction":0.5}}}
```

Requests execute sequentially; a render occupies the daemon until its completion
response. Clients must consume progress notifications while waiting for their
request ID. Use separate daemons for concurrent independent jobs. Standard error
codes are -32700 (parse), -32600 (request), -32601 (method), -32602 (params), and
-32000 (engine/media failure). Validation failures carry `error.data.errors`.

An agent or TUI can integrate using only the Python standard library:

```python
import json, subprocess

with subprocess.Popen(["kino", "serve"], stdin=subprocess.PIPE,
                      stdout=subprocess.PIPE, text=True, encoding="utf-8") as p:
    def call(id, method, params):
        p.stdin.write(json.dumps(dict(jsonrpc="2.0", id=id, method=method, params=params)) + "\n")
        p.stdin.flush()
        for line in p.stdout:
            message = json.loads(line)
            if message.get("id") == id:
                if "error" in message:
                    raise RuntimeError(message["error"])
                return message["result"]
            # Handle render.progress here.
    print(call(1, "engine.info", {}))
    print(call(2, "frame.render", dict(timeline="demo/timeline.json", atMs=1200,
                                     scale=0.25, outputPath="demo/agent.png")))
    p.stdin.close()
```

## Incremental rendering and limits

Chunks contain exactly `2*fps` frames, except the final partial chunk. Keys cover
canvas settings, every visual FramePlan in that chunk, sampled asset size/mtime
and path, shader contents/version, font fingerprint, and encoder profile. An edit
to a caption active only at 3500ms keeps chunk 0 and invalidates chunk 1. Edits
to a caption spanning both chunks may invalidate both. Audio is independently
mixed and normalized every render; changing only audio reuses video chunks.

The default cache is `<OS temp>/kino-cache`. Cache entries are checked with
FFprobe; corrupt entries are rebuilt. Chunks and final outputs are published
atomically. The renderer probes usable NVENC / VideoToolbox encoders, then x264,
and retries with another encoder after a failure. Cache profiles keep encoders
separate. Outputs cannot overwrite source assets. Cached chunks are stream-copy
concatenated and muxed with AAC; final video is H.264, YUV420p.

This v1 implementation keeps whole decoded audio assets and the final mix in RAM;
long-form jobs need memory proportional to audio duration. Video preview decode
uses the reported average source frame rate and timestamp seeks, so variable-rate
sources should first be conformed to constant frame rate for frame-exact work.
Scene detection is an FFmpeg scene-score threshold of 0.3; layout checks report
geometry, not object/face recognition. Asset keys use metadata, so changing bytes
while deliberately preserving file size and mtime requires clearing the cache.
The temp cache has no automatic disk eviction. GPU/CPU frame caches have fixed
128 MiB / 96 MiB budgets; a single larger frame can exceed its cache budget.

Tests generate their own four-second H.264/AAC fixture. They cover easing and
ordering, hash locality, structured errors, GPU corner/caption pixels, decoder
reuse, silence detection, gain/speed/fades, measured loudness/peak, MP4 streams,
incremental/corrupt caches, and multi-request RPC sessions with progress/error
recovery. Hardware encoding is capability-dependent; x264 remains the fallback.

MIT licensed; bundled Noto Sans is SIL OFL 1.1.
