use serde::{Deserialize, Serialize, de::IntoDeserializer};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
fn one() -> f64 {
    1.0
}
fn yes() -> bool {
    true
}
fn rate() -> u32 {
    48000
}
fn lufs() -> f64 {
    -14.0
}
fn fade() -> u64 {
    10
}
fn black() -> String {
    "#000000".into()
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Timeline {
    pub schema_version: u32,
    pub canvas: Canvas,
    #[serde(default)]
    pub audio: AudioSettings,
    #[serde(default)]
    pub assets: Vec<Asset>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub captions: Vec<Caption>,
    #[serde(skip)]
    pub base_dir: PathBuf,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    #[serde(default = "black")]
    pub background: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioSettings {
    #[serde(default = "yes")]
    pub normalize_mix: bool,
    #[serde(default = "rate")]
    pub sample_rate: u32,
    #[serde(default = "lufs")]
    pub target_lufs: f64,
    #[serde(default = "fade")]
    pub cut_crossfade_ms: u64,
}
impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            normalize_mix: true,
            sample_rate: rate(),
            target_lufs: lufs(),
            cut_crossfade_ms: fade(),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetKind {
    Video,
    Image,
    Audio,
    Svg,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Asset {
    pub id: String,
    #[serde(default)]
    pub source_offset_ms: u64,
    #[serde(default)]
    pub path: PathBuf,
    pub kind: AssetKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg_markup: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    Video,
    Overlay,
    Audio,
    Caption,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    #[serde(default)]
    pub z_index: i32,
    #[serde(default)]
    pub muted: bool,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Easing {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    EaseOutCubic,
    Spring,
}
impl Easing {
    pub fn evaluate(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => 1.0 - (1.0 - t).powi(2),
            Self::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            Self::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Self::Spring => {
                (1.0 - (1.0 + 8.0 * t) * (-8.0 * t).exp()) / (1.0 - 9.0 * (-8.0_f64).exp())
            }
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Animated {
    pub from: f64,
    pub to: f64,
    #[serde(default)]
    pub easing: Easing,
}
impl Animated {
    pub fn constant(v: f64) -> Self {
        Self {
            from: v,
            to: v,
            easing: Easing::Linear,
        }
    }
    pub fn at(&self, t: f64) -> f64 {
        self.from + (self.to - self.from) * self.easing.evaluate(t)
    }
}
fn center() -> Animated {
    Animated::constant(0.5)
}
fn unit() -> Animated {
    Animated::constant(1.0)
}
fn zero() -> Animated {
    Animated::constant(0.0)
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transform {
    #[serde(default = "center")]
    pub x: Animated,
    #[serde(default = "center")]
    pub y: Animated,
    #[serde(default = "unit")]
    pub scale: Animated,
    #[serde(default = "zero")]
    pub rotation_deg: Animated,
    #[serde(default = "unit")]
    pub opacity: Animated,
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            x: center(),
            y: center(),
            scale: unit(),
            rotation_deg: zero(),
            opacity: unit(),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Style {
    #[serde(default)]
    pub corner_radius_px: f64,
    #[serde(default)]
    pub brightness: f64,
    #[serde(default = "one")]
    pub contrast: f64,
    #[serde(default = "one")]
    pub saturation: f64,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            corner_radius_px: 0.0,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transition {
    #[serde(rename = "type")]
    pub kind: String,
    pub duration_ms: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Clip {
    #[serde(default)]
    pub animation: Option<crate::effects::Animation>,
    #[serde(default)]
    pub mask: Option<crate::effects::Mask>,
    #[serde(default)]
    pub chroma_key: Option<crate::effects::ChromaKey>,
    #[serde(default)]
    pub speed_curve: Vec<crate::effects::SpeedPoint>,
    #[serde(default)]
    pub keyframes: Vec<LayerKeyframe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Viewport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub fade_out_ms: u64,
    pub id: String,
    pub track_id: String,
    #[serde(default)]
    pub asset_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg_markup: Option<String>,
    pub timeline_start_ms: u64,
    pub source_in_ms: u64,
    pub source_out_ms: u64,
    #[serde(default = "one")]
    pub speed: f64,
    #[serde(default = "one")]
    pub volume: f64,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default)]
    pub style: Style,
    #[serde(default)]
    pub transition_in: Option<Transition>,
}
impl Clip {
    pub fn duration_ms(&self) -> u64 {
        if let Some(ms) = self.duration_ms {
            return ms;
        }
        if self.speed.is_finite() && self.speed > 0.0 {
            crate::effects::timeline_ms(
                &self.speed_curve,
                self.source_out_ms.saturating_sub(self.source_in_ms) as f64,
                self.speed,
            )
            .ceil() as u64
        } else {
            0
        }
    }
    pub fn end_ms(&self) -> u64 {
        self.timeline_start_ms.saturating_add(self.duration_ms())
    }
}
fn cover_fit() -> String {
    "cover".into()
}
fn full_easing_range() -> [f64; 2] {
    [0., 1.]
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayerKeyframe {
    #[serde(default)]
    pub easing: Easing,
    #[serde(default = "full_easing_range")]
    pub easing_range: [f64; 2],
    pub time_ms: u64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
    pub crop: [f64; 4],
}
/// Fixed canvas-relative rectangle with cover-cropped source and zoom anchors.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Viewport {
    #[serde(default = "cover_fit")]
    pub fit: String,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub crop: [f64; 4],
    pub width: f64,
    pub height: f64,
    pub anchor_x: f64,
    pub anchor_y: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Word {
    pub word: String,
    pub start_ms: u64,
    pub end_ms: u64,
}
fn caption_style() -> String {
    "bold-box".into()
}
fn bottom() -> String {
    "bottom".into()
}
fn accent() -> String {
    "#FF2E88".into()
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Caption {
    #[serde(default)]
    pub animation: Option<crate::effects::Animation>,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub font_size: Option<f64>,
    #[serde(default)]
    pub max_width: Option<f64>,
    pub id: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    #[serde(default = "caption_style")]
    pub style: String,
    #[serde(default = "bottom")]
    pub position: String,
    #[serde(default = "accent")]
    pub accent_color: String,
    #[serde(default)]
    pub words: Vec<Word>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationError {
    pub code: String,
    pub clip_id: Option<String>,
    pub field: String,
    pub message: String,
    pub hint: String,
}
#[derive(Debug, thiserror::Error)]
#[error("Timeline has validation errors")]
pub struct DocumentError {
    pub errors: Vec<ValidationError>,
}
pub fn from_document(
    value: serde_json::Value,
    base_dir: PathBuf,
) -> Result<Timeline, DocumentError> {
    let result: Result<Timeline, _> =
        serde_path_to_error::deserialize(value.clone().into_deserializer());
    match result {
        Ok(mut t) => {
            t.base_dir = base_dir;
            Ok(t)
        }
        Err(e) => {
            let field = e.path().to_string();
            let clip_id = field
                .strip_prefix("clips[")
                .and_then(|s| s.split_once(']'))
                .and_then(|(i, _)| i.parse::<usize>().ok())
                .and_then(|i| value["clips"][i]["id"].as_str())
                .map(str::to_owned);
            Err(DocumentError{errors:vec![ValidationError{code:"schema".into(),clip_id,field,message:e.inner().to_string(),hint:"Use the timeline.v1 schema; timestamps must be nonnegative integer milliseconds and required fields must be present".into()}]})
        }
    }
}
pub fn validation_report(value: serde_json::Value, base_dir: PathBuf) -> serde_json::Value {
    let mut notices = vec![];
    let errors = match from_document(value, base_dir) {
        Ok(t) => {
            for a in &t.assets {
                if a.kind == AssetKind::Video && t.asset_path(a).is_file() {
                    if let Ok(p) = crate::codec::ffmpeg_pipe::probe_media(&t.asset_path(a)) {
                        if p["isVfr"] == true {
                            notices.push(serde_json::json!({"code":"vfrConform","assetId":a.id,"message":"VFR source will be PTS-normalized to the timeline CFR","targetFps":t.canvas.fps}));
                        }
                    }
                }
            }
            t.validate()
        }
        Err(e) => e.errors,
    };
    serde_json::json!({"valid":errors.is_empty(),"errors":errors,"notices":notices})
}
pub fn validate_file(path: impl AsRef<Path>) -> anyhow::Result<serde_json::Value> {
    let path = std::fs::canonicalize(path)?;
    let bytes = std::fs::read(&path)?;
    Ok(match serde_json::from_slice(&bytes) {
        Ok(v) => validation_report(v, path.parent().unwrap().into()),
        Err(e) => {
            serde_json::json!({"valid":false,"errors":[{"code":"parse","clipId":null,"field":"$","message":e.to_string(),"hint":"Correct the JSON syntax"}]})
        }
    })
}
impl Timeline {
    pub fn load(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let path = std::fs::canonicalize(path)?;
        Ok(from_document(
            serde_json::from_slice(&std::fs::read(&path)?)?,
            path.parent().unwrap().into(),
        )?)
    }
    pub fn asset_path(&self, a: &Asset) -> PathBuf {
        let path = self.base_dir.join(&a.path);
        std::fs::canonicalize(&path).unwrap_or(path)
    }
    pub fn duration_ms(&self) -> u64 {
        self.clips
            .iter()
            .map(Clip::end_ms)
            .chain(self.captions.iter().map(|c| c.end_ms))
            .max()
            .unwrap_or(0)
    }
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut e = vec![];
        let mut add = |id: Option<&str>, code: &str, field: &str, msg: &str, hint: &str| {
            e.push(ValidationError {
                code: code.into(),
                clip_id: id.map(str::to_owned),
                field: field.into(),
                message: msg.into(),
                hint: hint.into(),
            })
        };
        if self.schema_version != 1 {
            add(
                None,
                "version",
                "schemaVersion",
                "Unsupported schema version",
                "Use schemaVersion 1",
            );
        }
        if self.canvas.width == 0
            || self.canvas.height == 0
            || self.canvas.width > 8192
            || self.canvas.height > 8192
            || !(1.0..=240.0).contains(&self.canvas.fps)
        {
            add(
                None,
                "canvas",
                "canvas",
                "Invalid canvas dimensions or fps",
                "Use dimensions 1..8192 and fps 1..240",
            );
        }
        if color(&self.canvas.background).is_none() {
            add(
                None,
                "color",
                "canvas.background",
                "Invalid color",
                "Use #RRGGBB or #RRGGBBAA",
            );
        }
        if self.audio.sample_rate != 48000
            || !(-70.0..=-5.0).contains(&self.audio.target_lufs)
            || self.audio.cut_crossfade_ms > 1000
        {
            add(
                None,
                "audio",
                "audio",
                "Invalid audio settings",
                "Use 48000 Hz, LUFS -70..-5, crossfade 0..1000ms",
            );
        }
        for (name, ids) in [
            (
                "assets",
                self.assets
                    .iter()
                    .map(|a| a.id.as_str())
                    .collect::<Vec<_>>(),
            ),
            (
                "tracks",
                self.tracks.iter().map(|a| a.id.as_str()).collect(),
            ),
            ("clips", self.clips.iter().map(|a| a.id.as_str()).collect()),
            (
                "captions",
                self.captions.iter().map(|a| a.id.as_str()).collect(),
            ),
        ] {
            let mut seen = HashSet::new();
            for id in ids {
                if id.is_empty() || !seen.insert(id) {
                    add(
                        Some(id),
                        "duplicateId",
                        name,
                        "Empty or duplicate id",
                        "Assign unique nonempty IDs",
                    );
                }
            }
        }
        for a in &self.assets {
            if a.source_offset_ms > 0 && a.kind != AssetKind::Video {
                add(
                    None,
                    "sourceOffset",
                    "assets.sourceOffsetMs",
                    "Source offsets apply only to video proxy assets",
                    "Keep audio on its own source clock",
                );
            }

            if a.svg_markup.is_some() && a.kind != AssetKind::Svg {
                add(
                    None,
                    "svg",
                    "assets.svgMarkup",
                    "Inline markup requires kind svg",
                    "Set kind to svg",
                );
            }
            if a.svg_markup.is_none() && !self.asset_path(a).is_file() {
                add(
                    None,
                    "missingAsset",
                    "assets.path",
                    &format!("Asset {} not found: {}", a.id, self.asset_path(a).display()),
                    "Set a path relative to the timeline file",
                );
            }
        }
        for c in &self.clips {
            if !crate::effects::valid_animation(c.animation.as_ref()) {
                add(
                    Some(&c.id),
                    "animation",
                    "animation",
                    "Invalid animation",
                    "Use supported presets and durations up to 10000 ms",
                );
            }
            if !c.speed_curve.is_empty()
                && (c.speed_curve.len() < 2
                    || c.speed_curve.len() > 32
                    || c.speed_curve[0].at != 0.
                    || c.speed_curve.last().unwrap().at != 1.
                    || c.speed_curve.iter().enumerate().any(|(i, k)| {
                        !k.at.is_finite()
                            || !k.speed.is_finite()
                            || !(0.0..=1.).contains(&k.at)
                            || !(0.25..=4.).contains(&k.speed)
                            || (i > 0 && k.at <= c.speed_curve[i - 1].at)
                    }))
            {
                add(
                    Some(&c.id),
                    "speedCurve",
                    "speedCurve",
                    "Invalid speed curve",
                    "Use ordered source fractions from 0 to 1 and speeds 0.25–4",
                );
            }
            if c.mask.as_ref().is_some_and(|m| {
                !["rectangle", "ellipse"].contains(&m.kind.as_str())
                    || ![m.x, m.y, m.width, m.height, m.feather]
                        .iter()
                        .all(|v| v.is_finite())
                    || !(0.0..=1.).contains(&m.x)
                    || !(0.0..=1.).contains(&m.y)
                    || !(0.01..=1.).contains(&m.width)
                    || !(0.01..=1.).contains(&m.height)
                    || !(0.0..=0.25).contains(&m.feather)
            }) {
                add(
                    Some(&c.id),
                    "mask",
                    "mask",
                    "Invalid mask",
                    "Use normalized bounds and feather 0–0.25",
                );
            }
            if c.chroma_key.as_ref().is_some_and(|k| {
                k.color.len() != 7
                    || color(&k.color).is_none()
                    || ![k.tolerance, k.softness, k.spill]
                        .iter()
                        .all(|v| v.is_finite())
                    || !(0.0..=0.7).contains(&k.tolerance)
                    || !(0.001..=0.5).contains(&k.softness)
                    || !(0.0..=1.).contains(&k.spill)
            }) {
                add(
                    Some(&c.id),
                    "chromaKey",
                    "chromaKey",
                    "Invalid chroma key",
                    "Use a hex colour and valid tolerance/softness/spill",
                );
            }

            if let Some(v) = &c.viewport {
                if !(0.001..=1.).contains(&v.width)
                    || !(0.001..=1.).contains(&v.height)
                    || !(0.0..=1.).contains(&v.anchor_x)
                    || !(0.0..=1.).contains(&v.anchor_y)
                    || !["cover", "contain"].contains(&v.fit.as_str())
                    || !(0.01..=8.).contains(&v.scale)
                    || !v
                        .crop
                        .iter()
                        .all(|x| x.is_finite() && (0.0..=0.95).contains(x))
                    || v.crop[0] + v.crop[2] >= 0.99
                    || v.crop[1] + v.crop[3] >= 0.99
                {
                    add(
                        Some(&c.id),
                        "viewport",
                        "viewport",
                        "Invalid cover viewport",
                        "Use width/height in (0,1] and anchors 0..1",
                    );
                }
            }
            for (index, k) in c.keyframes.iter().enumerate() {
                if !k
                    .easing_range
                    .iter()
                    .all(|n| n.is_finite() && (0.0..=1.0).contains(n))
                    || k.easing_range[0] >= k.easing_range[1]
                    || k.time_ms > c.duration_ms()
                    || (index > 0 && k.time_ms <= c.keyframes[index - 1].time_ms)
                    || ![k.x, k.y, k.scale, k.rotation, k.opacity]
                        .iter()
                        .all(|n| n.is_finite())
                    || !(-2.0..=3.).contains(&k.x)
                    || !(-2.0..=3.).contains(&k.y)
                    || !(0.01..=8.).contains(&k.scale)
                    || !(0.0..=1.).contains(&k.opacity)
                    || !k
                        .crop
                        .iter()
                        .all(|n| n.is_finite() && (0.0..=0.95).contains(n))
                    || k.crop[0] + k.crop[2] >= 0.99
                    || k.crop[1] + k.crop[3] >= 0.99
                {
                    add(
                        Some(&c.id),
                        "keyframe",
                        "keyframes",
                        "Invalid keyframe",
                        "Use ordered clip-relative times and valid transforms",
                    );
                }
            }
            if let Some(ms) = c.duration_ms {
                let natural = crate::effects::timeline_ms(
                    &c.speed_curve,
                    c.source_out_ms.saturating_sub(c.source_in_ms) as f64,
                    c.speed,
                )
                .ceil() as u64;
                if natural.abs_diff(ms) > 1 {
                    add(
                        Some(&c.id),
                        "duration",
                        "durationMs",
                        "Duration differs from source range",
                        "Only rounding by one millisecond is allowed",
                    );
                }
            }
            let asset = self.assets.iter().find(|a| a.id == c.asset_id);
            let track = self.tracks.iter().find(|a| a.id == c.track_id);
            if c.volume > 0.0
                && asset.is_some_and(|a| matches!(a.kind, AssetKind::Video | AssetKind::Audio))
                && (!c.speed_curve.is_empty() || asset.is_some_and(|a| a.source_offset_ms > 0))
            {
                add(
                    Some(&c.id),
                    "preparedAudioRequired",
                    "volume",
                    "Speed curves and segmented proxies need independently prepared audio",
                    "Set visual clip volume to 0 and add a retimed audio asset on an audio track",
                );
            }

            if asset.is_none() && c.svg_markup.is_none() {
                add(
                    Some(&c.id),
                    "assetRef",
                    "assetId",
                    "Unknown asset",
                    "Add the asset or correct assetId",
                );
            }
            if track.is_none() {
                add(
                    Some(&c.id),
                    "trackRef",
                    "trackId",
                    "Unknown track",
                    "Add the track or correct trackId",
                );
            }
            if let (Some(a), Some(t)) = (asset, track) {
                if t.kind == TrackKind::Caption
                    || (matches!(t.kind, TrackKind::Video | TrackKind::Overlay)
                        && a.kind == AssetKind::Audio)
                {
                    add(
                        Some(&c.id),
                        "trackKind",
                        "trackId",
                        "Incompatible asset and track",
                        "Use an audio track for audio, captions[] for text",
                    );
                }
            }
            if c.source_out_ms <= c.source_in_ms {
                add(
                    Some(&c.id),
                    "trim",
                    "sourceOutMs",
                    "Inverted or empty trim",
                    "Set sourceOutMs greater than sourceInMs",
                );
            }
            if !(0.05..=16.0).contains(&c.speed) {
                add(
                    Some(&c.id),
                    "speed",
                    "speed",
                    "Speed outside supported range",
                    "Use speed 0.05..16",
                );
            }
            if !(0.0..=16.0).contains(&c.volume) {
                add(
                    Some(&c.id),
                    "volume",
                    "volume",
                    "Invalid volume",
                    "Use gain 0..16",
                );
            }
            let t = &c.transform;
            for (name, a, min, max) in [
                ("x", &t.x, -100.0, 100.0),
                ("y", &t.y, -100.0, 100.0),
                ("scale", &t.scale, 0.001, 100.0),
                ("rotationDeg", &t.rotation_deg, -36000.0, 36000.0),
                ("opacity", &t.opacity, 0.0, 1.0),
            ] {
                if !(min..=max).contains(&a.from) || !(min..=max).contains(&a.to) {
                    add(
                        Some(&c.id),
                        "transform",
                        name,
                        "Invalid animated value",
                        "Use finite values inside the supported range",
                    );
                }
            }
            if !(0.0..=8192.0).contains(&c.style.corner_radius_px)
                || !(0.0..=10.0).contains(&c.style.contrast)
                || !(0.0..=10.0).contains(&c.style.saturation)
                || !(-1.0..=1.0).contains(&c.style.brightness)
            {
                add(
                    Some(&c.id),
                    "style",
                    "style",
                    "Invalid color grade or radius",
                    "Use radius 0..8192, contrast/saturation 0..10, brightness -1..1",
                );
            }
            if let Some(t) = &c.transition_in {
                if !["crossfade", "dissolve"].contains(&t.kind.as_str())
                    || t.duration_ms > c.duration_ms()
                {
                    add(
                        Some(&c.id),
                        "transition",
                        "transitionIn",
                        "Invalid transition",
                        "Use crossfade no longer than the clip",
                    );
                }
            }
        }
        for track in self.tracks.iter().filter(|t| t.kind == TrackKind::Video) {
            let mut clips: Vec<_> = self
                .clips
                .iter()
                .filter(|c| c.track_id == track.id)
                .collect();
            clips.sort_by_key(|c| c.timeline_start_ms);
            for (i, c) in clips.iter().enumerate() {
                let overlaps = clips[..i]
                    .iter()
                    .filter(|a| a.end_ms() > c.timeline_start_ms)
                    .collect::<Vec<_>>();
                let dissolve = overlaps.len() == 1
                    && c.transition_in.as_ref().is_some_and(|tr| {
                        tr.kind == "dissolve"
                            && overlaps[0].end_ms().saturating_sub(c.timeline_start_ms)
                                <= tr.duration_ms
                    });
                if !overlaps.is_empty() && !dissolve {
                    add(
                        Some(&c.id),
                        "overlap",
                        "timelineStartMs",
                        "Clips overlap on a video track",
                        "Move the clip to a separate overlay track or remove overlap",
                    );
                }
            }
        }
        for c in &self.captions {
            if !crate::effects::valid_animation(c.animation.as_ref()) {
                add(
                    Some(&c.id),
                    "animation",
                    "animation",
                    "Invalid caption animation",
                    "Use supported animation presets",
                );
            }
            if c.end_ms <= c.start_ms
                || !["bold-box", "minimal", "word-highlight", "accent-highlight"]
                    .contains(&c.style.as_str())
                || !["top", "center", "bottom"].contains(&c.position.as_str())
                || color(&c.accent_color).is_none()
                || c.x
                    .is_some_and(|v| !v.is_finite() || !(0.0..=1.).contains(&v))
                || c.y
                    .is_some_and(|v| !v.is_finite() || !(0.0..=1.).contains(&v))
                || c.font_size
                    .is_some_and(|v| !v.is_finite() || !(8.0..=300.).contains(&v))
                || c.max_width
                    .is_some_and(|v| !v.is_finite() || !(0.1..=1.).contains(&v))
            {
                add(
                    Some(&c.id),
                    "caption",
                    "captions",
                    "Invalid caption interval, style, position, or color",
                    "Use a positive interval and a supported style/position/color",
                );
            }
            let mut end = c.start_ms;
            for w in &c.words {
                if w.start_ms < end || w.end_ms <= w.start_ms || w.end_ms > c.end_ms {
                    add(
                        Some(&c.id),
                        "words",
                        "words",
                        "Word timings overlap or exceed caption bounds",
                        "Sort words and keep intervals within caption",
                    );
                }
                end = w.end_ms;
            }
        }
        e
    }
    pub fn ensure_valid(&self) -> anyhow::Result<()> {
        let e = self.validate();
        if !e.is_empty() {
            return Err(DocumentError { errors: e }.into());
        }
        Ok(())
    }
}
pub fn color(s: &str) -> Option<[u8; 4]> {
    let s = s.strip_prefix('#')?;
    if (s.len() != 6 && s.len() != 8) || !s.is_ascii() {
        return None;
    }
    let mut c = [255; 4];
    for (i, v) in c.iter_mut().enumerate().take(s.len() / 2) {
        *v = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(c)
}
