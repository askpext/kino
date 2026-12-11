use crate::schema::*;
use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    pub mask: Option<crate::effects::Mask>,
    pub chroma_key: Option<crate::effects::ChromaKey>,
    pub viewport: Option<crate::schema::Viewport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub svg_markup: Option<String>,
    pub clip_id: String,
    pub timeline_start_ms: u64,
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
    pub motion: crate::effects::AnimationPose,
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
        let alpha = if c.fade_out_ms > 0 {
            alpha.min((c.end_ms() - ms) as f64 / c.fade_out_ms as f64)
        } else {
            alpha
        };
        let explicit_viewport = c.viewport.is_some();
        let mut viewport = c.viewport.clone();
        if !c.keyframes.is_empty() && viewport.is_none() {
            viewport = Some(Viewport {
                fit: "contain".into(),
                scale: 1.,
                crop: [0.; 4],
                width: 1.,
                height: 1.,
                anchor_x: 0.5,
                anchor_y: 0.5,
            });
        }
        let mut x = a.x.at(p);
        let mut y = a.y.at(p);
        let mut rotation = a.rotation_deg.at(p);
        let mut opacity = a.opacity.at(p);
        if !c.keyframes.is_empty() {
            let left = c
                .keyframes
                .iter()
                .rev()
                .find(|k| k.time_ms <= elapsed)
                .unwrap_or(&c.keyframes[0]);
            let right = c
                .keyframes
                .iter()
                .find(|k| k.time_ms > elapsed)
                .unwrap_or(c.keyframes.last().unwrap());
            let fraction = ((elapsed as f64 - left.time_ms as f64)
                / (right.time_ms.saturating_sub(left.time_ms).max(1) as f64))
                .clamp(0., 1.);
            let low = left.easing.evaluate(left.easing_range[0]);
            let high = left.easing.evaluate(left.easing_range[1]);
            let fraction = (left.easing.evaluate(
                left.easing_range[0] + (left.easing_range[1] - left.easing_range[0]) * fraction,
            ) - low)
                / (high - low).max(1e-12);
            let lerp = |a: f64, b: f64| a + (b - a) * fraction;
            x = lerp(left.x, right.x);
            y = lerp(left.y, right.y);
            rotation = lerp(left.rotation, right.rotation);
            opacity = lerp(left.opacity, right.opacity);
            if let Some(v) = &mut viewport {
                v.scale = lerp(left.scale, right.scale);
                for i in 0..4 {
                    v.crop[i] = lerp(left.crop[i], right.crop[i]);
                }
            }
        }
        let animation = crate::effects::animation(c.animation.as_ref(), elapsed, c.duration_ms());
        x += animation.x;
        y += animation.y;
        opacity *= animation.opacity;
        let scale = if let Some(v) = &mut viewport {
            v.scale *= animation.scale;
            if explicit_viewport { a.scale.at(p) } else { 1. }
        } else {
            a.scale.at(p) * animation.scale
        };
        layers.push(Layer {
            mask: c.mask.clone(),
            chroma_key: c.chroma_key.clone(),
            viewport,
            svg_markup: c.svg_markup.clone(),
            clip_id: c.id.clone(),
            timeline_start_ms: c.timeline_start_ms,
            asset_id: c.asset_id.clone(),
            source_time_ms: c.source_in_ms
                + crate::effects::source_ms(
                    &c.speed_curve,
                    c.source_out_ms.saturating_sub(c.source_in_ms) as f64,
                    c.speed,
                    elapsed as f64,
                )
                .floor() as u64,
            z_index: track.z_index,
            x,
            y,
            scale,
            rotation_deg: rotation,
            opacity: opacity * alpha,
            style: c.style.clone(),
        });
    }
    layers.sort_by(|a, b| {
        a.z_index
            .cmp(&b.z_index)
            .then_with(|| a.timeline_start_ms.cmp(&b.timeline_start_ms))
            .then_with(|| a.clip_id.cmp(&b.clip_id))
    });
    let captions = t
        .captions
        .iter()
        .filter(|c| ms >= c.start_ms && ms < c.end_ms)
        .map(|c| ActiveCaption {
            motion: crate::effects::animation(
                c.animation.as_ref(),
                ms - c.start_ms,
                c.end_ms - c.start_ms,
            ),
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
