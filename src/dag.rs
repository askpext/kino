use crate::schema::*;
use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub svg_markup: Option<String>,
    pub clip_id: String,
    pub asset_id: String,
    pub source_time_ms: u64,
    pub z_index: i32,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation_deg: f64,
    pub opacity: f64,
    pub style: Style,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveCaption {
    pub caption: Caption,
    pub active_word: Option<usize>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FramePlan {
    pub timestamp_ms: u64,
    pub layers: Vec<Layer>,
    pub captions: Vec<ActiveCaption>,
}
#[derive(Debug, Clone, Serialize)]
pub struct AudioLayer {
    pub clip_id: String,
    pub asset_id: String,
    pub source_time_ms: u64,
    pub speed: f64,
    pub volume: f64,
}
#[derive(Debug, Clone, Serialize)]
pub struct AudioPlan {
    pub layers: Vec<AudioLayer>,
}
pub fn evaluate(t: &Timeline, ms: u64) -> FramePlan {
    let mut layers = vec![];
    for c in &t.clips {
        if ms < c.timeline_start_ms || ms >= c.end_ms() {
            continue;
        }
        let Some(track) = t.tracks.iter().find(|a| a.id == c.track_id) else {
            continue;
        };
        if !matches!(track.kind, TrackKind::Video | TrackKind::Overlay) {
            continue;
        }
        let elapsed = ms - c.timeline_start_ms;
        let p = elapsed as f64 / c.duration_ms().max(1) as f64;
        let a = &c.transform;
        let alpha = c
            .transition_in
            .as_ref()
            .map(|tr| {
                if tr.duration_ms == 0 {
                    1.0
                } else {
                    (elapsed as f64 / tr.duration_ms as f64).min(1.0)
                }
            })
            .unwrap_or(1.0);
        layers.push(Layer {
            svg_markup: c.svg_markup.clone(),
            clip_id: c.id.clone(),
            asset_id: c.asset_id.clone(),
            source_time_ms: c.source_in_ms + (elapsed as f64 * c.speed).floor() as u64,
            z_index: track.z_index,
            x: a.x.at(p),
            y: a.y.at(p),
            scale: a.scale.at(p),
            rotation_deg: a.rotation_deg.at(p),
            opacity: a.opacity.at(p) * alpha,
            style: c.style.clone(),
        });
    }
    layers.sort_by(|a, b| {
        a.z_index
            .cmp(&b.z_index)
            .then_with(|| a.clip_id.cmp(&b.clip_id))
    });
    let captions = t
        .captions
        .iter()
        .filter(|c| ms >= c.start_ms && ms < c.end_ms)
        .map(|c| ActiveCaption {
            caption: c.clone(),
            active_word: c
                .words
                .iter()
                .position(|w| ms >= w.start_ms && ms < w.end_ms),
        })
        .collect();
    FramePlan {
        timestamp_ms: ms,
        layers,
        captions,
    }
}
pub fn evaluate_audio(t: &Timeline, ms: u64) -> AudioPlan {
    AudioPlan {
        layers: t
            .clips
            .iter()
            .filter(|c| ms >= c.timeline_start_ms && ms < c.end_ms())
            .filter(|c| {
                t.tracks.iter().any(|a| {
                    a.id == c.track_id
                        && !a.muted
                        && matches!(
                            a.kind,
                            TrackKind::Audio | TrackKind::Video | TrackKind::Overlay
                        )
                })
            })
            .filter(|c| {
                t.assets
                    .iter()
                    .any(|a| a.id == c.asset_id && a.kind != AssetKind::Image)
            })
            .map(|c| AudioLayer {
                clip_id: c.id.clone(),
                asset_id: c.asset_id.clone(),
                source_time_ms: c.source_in_ms
                    + ((ms - c.timeline_start_ms) as f64 * c.speed).floor() as u64,
                speed: c.speed,
                volume: c.volume,
            })
            .collect(),
    }
}
