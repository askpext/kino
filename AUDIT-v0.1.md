# v0.1 baseline audit

Recorded before v0.2 edits, 2026-12-09. All 10 tests passed. Release daemon:
AMD Radeon(TM) Graphics, Vulkan, libx264. v0.1 exposed only the selected adapter;
complete enumeration is recorded by the v0.2 `devices` command.

* GPU implementation lives in `gpu/compositor.rs`; `gpu/mod.rs` reexports it.
  It requests HighPerformance, then a fallback adapter, but does not explicitly
  rank discrete devices or offer an override.
* `FfmpegBackend` already has persistent rawvideo stdout workers, frame LRU, and
  backward/large-jump seeks. Sequential frame requests reuse a pipe; there is
  no unconditional per-frame FFmpeg spawn. Multiple clips sharing a source and
  alternating source ranges can, however, cause repeated seeks.
* Encoders are gated by text enumeration AND a real one-frame 64x64 smoke encode.
  AMF/QSV are absent. v0.2 removes the text gate and probes two frames.
* `audio::mix` holds every decoded audio source and the entire stereo timeline
  in RAM. `render.rs` calls it before writing a WAV. Loudnorm already streams
  two passes over that WAV, but the preceding mix is duration-proportional.
* Modules: schema/DAG/cache, codec pipes, headless GPU, text, audio, analyzer,
  shared Engine, chunk renderer, CLI and synchronous NDJSON RPC.
