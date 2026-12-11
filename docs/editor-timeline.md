# Editor timeline fields

Times use integer milliseconds. Fractions are normalized as specified below.
Schema version remains 1; all additions are optional.

| Field | Meaning |
| --- | --- |
| `canvas.fps` | Finite 1–240, including fractional rates. Frame clock uses `floor(n*1000/fps)`. |
| `clips[].viewport` | Canvas-relative `width/height`, `anchorX/anchorY`; `fit` is `contain` or `cover`; geometric `scale`; `crop` is `[left,top,right,bottom]`. Without this field, existing aspect-fit transforms remain. |
| `clips[].keyframes` | Ordered clip-relative `timeMs`, normalized canvas-center `x/y`, geometric `scale`, degrees `rotation`, `opacity`, crop fractions. Optional `easing` and `easingRange: [start,end]` retain sliced easing intervals. |
| `clips[].animation`, `captions[].animation` | `{enter,exit,inMs,outMs}`. Names: `none`, `fade`, `rise`, `slide-left`, `slide-right`, `soft-pop`, `float`, `zoom`. Each duration is at most 10,000ms. |
| Animation `offsetMs`, `totalMs` | Preserve the original phase on a trimmed/split fragment. Omit for a new entrance/exit. Motion composes with manual keyframes. |
| `clips[].mask` | `{kind,x,y,width,height,feather,invert}`. Rectangle/ellipse mask in source-layer fractions; feather 0–0.25. |
| `clips[].chromaKey` | `{color,tolerance,softness,spill}`. Hex colour, chroma-distance tolerance 0–0.7, softness 0.001–0.5 and spill removal 0–1. |
| `clips[].speedCurve` | 2–32 ordered `{at,speed}` points. Source fraction starts at 0 and ends at 1; rates 0.25–4. Overrides constant speed for visual sampling. Duration integrates reciprocal speed; frame sampling uses its analytic inverse. |
| `assets[].sourceOffsetMs` | Original source-clock start of a video proxy segment. Decode subtracts this offset while clip/caption/animation clocks stay intact. Video assets only. |
| `clips[].durationMs` | Explicit duration may differ from the natural duration by at most 1ms for round-to-nearest clients. |
| `clips[].fadeOutMs` | Outgoing visual opacity fade. |
| `clips[].transitionIn` | `crossfade` or `dissolve` plus `durationMs`. Dissolve permits one bounded same-track overlap; triple overlaps remain invalid. Visual transitions only. |
| `captions[].x/y` | Canvas-relative center. `fontSize` uses pixels at 1080p; `maxWidth` is a canvas fraction. Backgrounds follow placement and motion. |
| Caption style `accent-highlight` | Uniform accent style, separate from timed `word-highlight`. |
| `audio.normalizeMix` | Defaults true (two-pass normalization); false retains the mix with peak limiting and limiter auto-gain disabled. Does not add per-clip normalization. |
| RPC `render.start.crf` | Optional 12–35, default 18; included in chunk cache keys. |

## Prepared audio contract

The native mixer still uses constant-rate resampling and does not implement
pitch-preserving speed ramps. For video/audio clips with `speedCurve`, or video
proxy assets with nonzero `sourceOffsetMs`, set the visual clip's volume to zero.
Prepare the correctly trimmed/stretched waveform in the client, then add it as
an ordinary audio asset with speed 1 and its own source range. Validation rejects
unprepared nonzero audio with structured code `preparedAudioRequired`. Proxy
offsets on non-video assets report `sourceOffset`.

Proxy segments are useful for frame previews; a render sampling beyond the
available segment cannot decode missing media. Export original assets instead.
The client chooses when to generate/cache/replace proxies. No proxy generation
or editor event loop is built into the engine.

## Compatibility

Existing defaults remain: full-mix normalization, constant-speed audio, prior
transform easing and per-clip gain. Resampling changes pitch. New geometry and
caption effects use the same compositor for previews and MP4 exports. Validate
with `Timeline::ensure_valid` / `timeline.validate` before lower-level Rust frame
calls. The JSON schema covers structure; semantic validation checks references,
overlaps, and prepared audio. No editor, Node runtime, microphone capture,
speech analysis, or application history dependency is introduced.

Transform keyframes work without an explicit viewport: an aspect-preserving
contain viewport is synthesized for keyframe scale/crop. Keyframes replace the
base geometric pose. With an explicit viewport, `transform.scale` remains the
anchored UV zoom and keyframe scale controls the viewport's geometry. A viewport
does not bypass transition-duration validation.

The JSON v1 additions are backward compatible for existing documents. Public
Rust structs gain fields, so Rust callers using exhaustive struct literals must
initialize the new fields (JSON deserialization supplies their defaults).
