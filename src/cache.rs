use crate::{dag, schema::Timeline};
use serde::Serialize;
use std::path::PathBuf;
pub const SHADER_VERSION: &str = "kino-composite-v0.2-pts-svg";
pub fn default_dir() -> PathBuf {
    std::env::temp_dir().join("kino-cache")
}
pub fn total_frames(t: &Timeline) -> u64 {
    (t.duration_ms() as u128 * t.canvas.fps as u128)
        .div_ceil(1000)
        .min(u64::MAX as u128) as u64
}
pub fn frame_timestamp(frame: u64, fps: u32) -> u64 {
    ((frame as u128 * 1000) / fps.max(1) as u128).min(u64::MAX as u128) as u64
}
pub fn chunk_count(t: &Timeline) -> u64 {
    total_frames(t).div_ceil(t.canvas.fps as u64 * 2)
}
pub fn chunk_hash(t: &Timeline, index: u64) -> anyhow::Result<String> {
    let fps = t.canvas.fps as u64;
    anyhow::ensure!(fps > 0, "fps must be positive");
    let mut h = blake3::Hasher::new();
    h.update(SHADER_VERSION.as_bytes());
    h.update(include_bytes!("gpu/shaders/composite.wgsl"));
    h.update(blake3::hash(include_bytes!("../assets/fonts/NotoSans-Regular.ttf")).as_bytes());
    h.update(&serde_json::to_vec(&t.canvas)?);
    let mut assets = std::collections::BTreeSet::new();
    for frame in index * fps * 2..((index + 1) * fps * 2).min(total_frames(t)) {
        let p = dag::evaluate(t, frame_timestamp(frame, t.canvas.fps));
        for l in &p.layers {
            assets.insert(l.asset_id.clone());
        }
        h.update(&serde_json::to_vec(&p)?);
    }
    for id in assets {
        if let Some(a) = t.assets.iter().find(|a| a.id == id) {
            if let Some(markup) = &a.svg_markup {
                h.update(markup.as_bytes());
                continue;
            }
            let path = t.asset_path(a);
            let meta = std::fs::metadata(&path)?;
            h.update(id.as_bytes());
            h.update(path.to_string_lossy().as_bytes());
            h.update(&meta.len().to_le_bytes());
            h.update(
                &meta
                    .modified()?
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos()
                    .to_le_bytes(),
            );
        }
    }
    Ok(h.finalize().to_hex().to_string())
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub chunks_total: u64,
    pub changed_chunks: Vec<u64>,
    pub estimated_rerender_fraction: f64,
    pub audio_changed: bool,
}
pub fn diff(a: &Timeline, b: &Timeline) -> anyhow::Result<Diff> {
    let n = chunk_count(a).max(chunk_count(b));
    let mut changed = vec![];
    for i in 0..n {
        if i >= chunk_count(a) || i >= chunk_count(b) || chunk_hash(a, i)? != chunk_hash(b, i)? {
            changed.push(i);
        }
    }
    let audio_changed = serde_json::to_vec(&a.audio)? != serde_json::to_vec(&b.audio)?
        || serde_json::to_vec(&a.clips)? != serde_json::to_vec(&b.clips)?
        || serde_json::to_vec(&a.tracks)? != serde_json::to_vec(&b.tracks)?
        || serde_json::to_vec(&a.assets)? != serde_json::to_vec(&b.assets)?;
    Ok(Diff {
        chunks_total: n,
        estimated_rerender_fraction: if n == 0 {
            0.0
        } else {
            changed.len() as f64 / n as f64
        },
        changed_chunks: changed,
        audio_changed,
    })
}
