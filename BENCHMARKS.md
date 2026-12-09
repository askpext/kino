# KINO v0.2 reproducible benchmarks

Mode: **FULL RELEASE**. These are measured results from one run on this machine, not portable performance promises.

## Machine and build

```json
{
  "arch": "x86_64",
  "build": "release",
  "cpu": "AMD Ryzen 5 5500H with Radeon Graphics         ",
  "encoderUsed": "libx264",
  "engine": {
    "adapterName": "AMD Radeon(TM) Graphics",
    "adapters": [
      {
        "backend": "Gl",
        "device": 0,
        "deviceType": "Other",
        "index": 0,
        "name": "AMD Radeon(TM) Graphics",
        "vendor": 0
      },
      {
        "backend": "Dx12",
        "device": 5688,
        "deviceType": "IntegratedGpu",
        "index": 1,
        "name": "AMD Radeon(TM) Graphics",
        "vendor": 4098
      },
      {
        "backend": "Vulkan",
        "device": 5688,
        "deviceType": "IntegratedGpu",
        "index": 2,
        "name": "AMD Radeon(TM) Graphics",
        "vendor": 4098
      },
      {
        "backend": "Dx12",
        "device": 140,
        "deviceType": "Cpu",
        "index": 3,
        "name": "Microsoft Basic Render Driver",
        "vendor": 5140
      }
    ],
    "backend": "Vulkan",
    "cacheHits": 0,
    "decodedFrames": 0,
    "decoderSpawns": 0,
    "encoders": [
      "libx264"
    ],
    "name": "KINO",
    "selectedAdapter": {
      "backend": "Vulkan",
      "device": 5688,
      "deviceType": "IntegratedGpu",
      "index": 2,
      "name": "AMD Radeon(TM) Graphics",
      "vendor": 4098
    },
    "selectedEncoder": "libx264",
    "version": "0.2.0"
  },
  "ffmpeg": "ffmpeg version 8.1.2-full_build-www.gyan.dev Copyright (c) 2000-2026 the FFmpeg developers",
  "kinoVersion": "0.2.0",
  "logicalCpus": 8,
  "os": "Windows 11 Home Single Language",
  "physicalRamMb": 5996.06640625,
  "sourceBlake3": "47f05c4367e3c1ab2bddefa964ecbec378549b71a20f2e3b0aa47f7d8ef16a9d",
  "unixTimestamp": 1796844285
}
```

Reproduce with `kino bench --out-md BENCHMARKS.md --out-json bench.json`. Use `--gpu <index|name>` and `--encoder libx264|nvenc|videotoolbox|amf|qsv|auto` for explicit routing. The source BLAKE3 covers Cargo manifests and all engine source/shaders.

## 1. Warm agent vision loop

480×270 PNGs with rounded PiP, animated SVG and active-word captions. KINO is a live stdio child; latency includes JSON round-trip and PNG writing, excludes daemon startup. The deterministic seed is recorded in JSON. Each row contains 50 sequential or 50 random frame requests, or 5 eight-tile sheets.

| Workload | Engine | n | p50 ms | p95 ms | p99 ms |
|---|---|---:|---:|---:|---:|
| sequential | KINO serve | 50 | 8.66 | 25.44 | 584.67 |
| sequential | FFmpeg CLI | 50 | 148.20 | 213.77 | 551.93 |
| random | KINO serve | 50 | 171.75 | 288.38 | 326.40 |
| random | FFmpeg CLI | 50 | 198.12 | 272.22 | 372.96 |
| contact-sheet-8 | KINO serve | 5 | 1155.33 | 1219.66 | 1219.66 |
| contact-sheet-8 | FFmpeg CLI | 5 | 1384.19 | 1540.75 | 1540.75 |

## 2. Incremental edit versus full FFmpeg render

1080p30 video with eased zoom, rounded image PiP, animated SVG callout, word-level captions and two-track -14 LUFS audio. Source media is 960×540p30, encoded from a deterministic ten-second testsrc2/tone seed and stream-looped to the full source duration. All timeline/render durations are real; input generation is excluded from timers. Only the caption at the recorded edit timestamp changes.

| Run | Wall seconds | Cached / total chunks | Process peak RSS MiB | Process-tree peak MiB |
|---|---:|---:|---:|---:|
| KINO cold | 102.58 | 0 / 30 | 332.59 | 543.30 |
| KINO incremental | 17.13 | 29 / 30 | 281.26 | 490.23 |
| FFmpeg full edited render | 108.47 | � | 548.82 | 548.82 |

Cold/incremental speedup: **5.99×**. FFmpeg timing includes an audio-only measurement pass, then a complete filter_complex re-render with zoompan, SDF alpha via geq, SVG PNG scaling/motion, libass active-word events, amix and measured two-pass loudnorm. The SVG asset is pre-rasterized at its maximum rendered size for FFmpeg; KINO rasterizes vectors as size changes. Text rasterizers and resampling kernels differ, so these are feature-equivalent workloads, not pixel-identical encodes. Raw sheets use eight independent CLI frame jobs plus PNG tiling; there is no persistent FFmpeg baseline daemon.

## 3. Duration and measured memory scaling

Each row is a fresh isolated KINO CLI process and empty cache, with the same layer density. Wall time includes engine startup/probes, mixing, normalization and muxing. RSS is observed from the OS through sysinfo with a configured 50ms sleep between OS refreshes (refresh overhead adds to the interval), not calculated from frame sizes. Tree RSS sums the simultaneously resident KINO and descendant FFmpeg processes. Sampled maxima may miss short bursts; they are not kernel high-water counters.

| Duration s | Wall s | Realtime × | KINO peak RSS MiB | Tree peak MiB | Samples |
|---:|---:|---:|---:|---:|---:|
| 10 | 18.34 | 0.55 | 351.77 | 562.55 | 211 |
| 60 | 99.86 | 0.60 | 353.28 | 564.54 | 1107 |
| 300 | 506.57 | 0.59 | 290.04 | 501.01 | 5398 |

The streaming mixer has fixed two-second output windows and bounded source windows (scaled by clip speed), independent of duration. A 10/60/300s test verifies identical peak audio-buffer allocations. Process RSS also includes driver caches, font/SVG caches and allocator retention; these tables should be inspected rather than interpreted as a universal O(1) process-memory guarantee.

## 4. Prepared wgpu compositor ceiling

Four pre-uploaded 1080p RGBA layers, five warmup frames, 300 measured frames. No FFmpeg, files, rasterization, hashing, texture uploads or bind-group construction occur inside the timed loop. Host wall time includes command submission, GPU compositing, synchronization, RGBA readback/allocation/copy. It is not a GPU timestamp-query measurement.

| Frames | Layers | FPS | Mean GPU + readback ms | p50 ms | p95 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|---:|
| 300 | 4 | 75.28 | 13.28 | 12.40 | 19.35 | 21.51 |

## Interpretation and limits

In this run, FFmpeg had lower random-preview p95 latency (272.22ms versus KINO's 288.38ms) and lower sequential p99 latency (551.93ms versus 584.67ms). Cold full-render times were close: KINO 102.58s versus FFmpeg 108.47s. The largest measured advantage came from skipping unchanged chunks, not a large cold-render throughput lead. A simple single-stream transcode was not separately timed here.

Compare the actual tables: warm cached edits avoid video work, while a simple single-stream transcode without compositing remains better served directly by FFmpeg. Hardware comparisons are available only when the real two-frame probe succeeds; a machine exposing only libx264 cannot establish NVENC/AMF/QSV/VideoToolbox performance. Results are a single run, affected by OS load, power/thermal state and shared integrated-GPU memory. JSON retains individual latency samples and exact configuration. Media/cache/output scratch files are auto-cleaned when the benchmark exits.

One initial debug visual-test run aborted on a native ptr::copy_nonoverlapping precondition; it did not reproduce in an isolated run, five subsequent visual suites, or the final accumulated suite. Root cause remains unconfirmed; no stability guarantee is inferred from passing tests.
