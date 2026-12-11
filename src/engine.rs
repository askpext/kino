use crate::{
    codec::{ffmpeg_pipe::FfmpegBackend, VideoDecoder},
    dag,
    gpu::{Gpu, LayerInput},
    schema::{color, AssetKind, Timeline},
    text::TextRenderer,
};
use image::RgbaImage;
use std::{collections::HashMap, path::Path, sync::Arc};
pub struct Engine {
    pub gpu: Gpu,
    pub codec: FfmpegBackend,
    pub text: TextRenderer,
    images: HashMap<String, Arc<RgbaImage>>,
    pub encoders: Vec<String>,
    pub export_crf: u8,
    pub font_key: String,
    pub svg: crate::svg::SvgRenderer,
}
impl Engine {
    pub fn clear_caches(&mut self) {
        self.codec = FfmpegBackend::new();
        self.images.clear();
        self.svg = Default::default();
        self.gpu.clear_texture_cache();
    }
    pub fn new(font: Option<&Path>) -> anyhow::Result<Self> {
        Self::with_options(font, None, None)
    }
    pub fn with_options(
        font: Option<&Path>,
        gpu: Option<&str>,
        encoder: Option<&str>,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            svg: Default::default(),
            gpu: Gpu::with_selection(gpu)?,
            codec: FfmpegBackend::new(),
            text: TextRenderer::new(font)?,
            images: HashMap::new(),
            export_crf: 18,
            encoders: FfmpegBackend::select_encoders(encoder.unwrap_or("auto"))?,
            font_key: blake3::hash(&if let Some(p) = font {
                std::fs::read(p)?
            } else {
                include_bytes!("../assets/fonts/NotoSans-Regular.ttf").to_vec()
            })
            .to_hex()
            .to_string(),
        })
    }
    pub fn info(&self) -> serde_json::Value {
        serde_json::json!({"name":"KINO","version":env!("CARGO_PKG_VERSION"),"adapters":self.gpu.adapters,"selectedAdapter":self.gpu.adapters[self.gpu.selected_adapter],"selectedEncoder":self.encoders.first(),"adapterName":self.gpu.adapter_info.name,"backend":format!("{:?}",self.gpu.adapter_info.backend),"encoders":self.encoders,"cacheHits":self.codec.cache_hits,"decodedFrames":self.codec.decoded_frames,"decoderSpawns":self.codec.decoder_spawns})
    }
    pub fn frame(
        &mut self,
        t: &Timeline,
        at: u64,
        scale: f64,
        hud: bool,
    ) -> anyhow::Result<RgbaImage> {
        self.frame_with_timecode(t, at, scale, hud, hud)
    }
    fn frame_with_timecode(
        &mut self,
        t: &Timeline,
        at: u64,
        scale: f64,
        timecode: bool,
        guides: bool,
    ) -> anyhow::Result<RgbaImage> {
        anyhow::ensure!(
            scale.is_finite() && scale > 0.0 && scale <= 2.0,
            "scale must be in (0, 2]"
        );
        let w = (t.canvas.width as f64 * scale).round().max(1.0) as u32;
        let h = (t.canvas.height as f64 * scale).round().max(1.0) as u32;
        anyhow::ensure!(w <= 8192 && h <= 8192, "Preview exceeds 8192 pixels");
        let plan = dag::evaluate(t, at);
        self.codec.protected_scopes = plan.layers.iter().map(|l| l.clip_id.clone()).collect();
        let mut images = vec![];
        for l in &plan.layers {
            if let Some(markup) = &l.svg_markup {
                images.push(self.svg.rasterize(markup, (w, h), l.scale)?);
                continue;
            }
            let a = t
                .assets
                .iter()
                .find(|a| a.id == l.asset_id)
                .ok_or_else(|| anyhow::anyhow!("Missing asset {}", l.asset_id))?;
            let path = t.asset_path(a);
            let img = if a.kind == AssetKind::Svg {
                let markup = if let Some(s) = &a.svg_markup {
                    s.clone()
                } else {
                    std::fs::read_to_string(&path)?
                };
                self.svg.rasterize(&markup, (w, h), l.scale)?
            } else if a.kind == AssetKind::Image {
                let meta = std::fs::metadata(&path)?;
                let key = format!(
                    "{}:{:?}:{}:{w}:{h}",
                    path.display(),
                    meta.modified()?,
                    meta.len()
                );
                if let Some(img) = self.images.get(&key) {
                    img.clone()
                } else {
                    let img = image::open(&path)?.thumbnail(w, h).to_rgba8();
                    if self.images.values().map(|i| i.len()).sum::<usize>() + img.len()
                        > 64 * 1024 * 1024
                    {
                        self.images.clear();
                    }
                    let img = Arc::new(img);
                    self.images.insert(key, img.clone());
                    img
                }
            } else {
                self.codec.clip_scope = l.clip_id.clone();
                self.codec.target_fps = Some(t.canvas.fps.round() as u32);
                self.codec.target_exact_fps = Some(t.canvas.fps);
                self.codec.decode_frame(
                    &path,
                    l.source_time_ms.saturating_sub(a.source_offset_ms),
                    (w, h),
                )?
            };
            images.push(img);
        }
        let overlay = if !plan.captions.is_empty() || timecode {
            Some(self.text.rasterize_with_guides_rate(
                w,
                h,
                &plan.captions,
                if timecode {
                    Some((at, t.canvas.fps))
                } else {
                    None
                },
                guides,
            )?)
        } else {
            None
        };
        let mut layers: Vec<_> = plan
            .layers
            .iter()
            .zip(images.iter())
            .map(|(l, img)| {
                let (size, uv_rect) = if let Some(v) = &l.viewport {
                    let rw = w as f64 * v.width * v.scale;
                    let rh = h as f64 * v.height * v.scale;
                    let crop_w = 1. - v.crop[0] - v.crop[2];
                    let crop_h = 1. - v.crop[1] - v.crop[3];
                    let source_aspect =
                        img.width() as f64 * crop_w / (img.height() as f64 * crop_h);
                    let (width, height) = if v.fit == "contain" {
                        (rw.min(rh * source_aspect), rh.min(rw / source_aspect))
                    } else {
                        (rw, rh)
                    };
                    let aspect = width / height;
                    let cw = (aspect / source_aspect).min(1.);
                    let ch = (source_aspect / aspect).min(1.);
                    let zw = cw / l.scale;
                    let zh = ch / l.scale;
                    (
                        Some((width as f32, height as f32)),
                        [
                            (v.crop[0] + ((1. - cw) * 0.5 + (cw - zw) * v.anchor_x) * crop_w)
                                as f32,
                            (v.crop[1] + ((1. - ch) * 0.5 + (ch - zh) * v.anchor_y) * crop_h)
                                as f32,
                            (zw * crop_w) as f32,
                            (zh * crop_h) as f32,
                        ],
                    )
                } else {
                    (None, [0., 0., 1., 1.])
                };
                LayerInput {
                    size,
                    uv_rect,
                    mask_rect: l
                        .mask
                        .as_ref()
                        .map(|m| [m.x as f32, m.y as f32, m.width as f32, m.height as f32])
                        .unwrap_or([0.5, 0.5, 1., 1.]),
                    mask_params: l
                        .mask
                        .as_ref()
                        .map(|m| {
                            [
                                if m.kind == "ellipse" { 2. } else { 1. },
                                m.feather as f32,
                                if m.invert { 1. } else { 0. },
                                0.,
                            ]
                        })
                        .unwrap_or([0.; 4]),
                    key_color: l
                        .chroma_key
                        .as_ref()
                        .map(|k| {
                            let c = crate::schema::color(&k.color).unwrap();
                            [
                                c[0] as f32 / 255.,
                                c[1] as f32 / 255.,
                                c[2] as f32 / 255.,
                                1.,
                            ]
                        })
                        .unwrap_or([0.; 4]),
                    key_params: l
                        .chroma_key
                        .as_ref()
                        .map(|k| [k.tolerance as f32, k.softness as f32, k.spill as f32, 0.])
                        .unwrap_or([0.; 4]),
                    image: img,
                    x: l.x as f32,
                    y: l.y as f32,
                    scale: l.scale as f32,
                    rotation_deg: l.rotation_deg as f32,
                    opacity: l.opacity as f32,
                    radius: (l.style.corner_radius_px * scale) as f32,
                    brightness: l.style.brightness as f32,
                    contrast: l.style.contrast as f32,
                    saturation: l.style.saturation as f32,
                }
            })
            .collect();
        if let Some(overlay) = &overlay {
            layers.push(LayerInput::plain(overlay));
        }
        self.gpu.composite(
            w,
            h,
            color(&t.canvas.background).unwrap_or([0, 0, 0, 255]),
            &layers,
        )
    }
    pub fn contact_sheet(
        &mut self,
        t: &Timeline,
        from: u64,
        to: u64,
        count: u32,
        cols: u32,
        scale: f64,
        hud: bool,
    ) -> anyhow::Result<RgbaImage> {
        anyhow::ensure!(
            from <= to && count > 0 && count <= 256 && cols > 0 && cols <= count,
            "Use from <= to, count 1..256, cols 1..count"
        );
        let rows = count.div_ceil(cols);
        let w = (t.canvas.width as f64 * scale).round().max(1.0) as u32;
        let h = (t.canvas.height as f64 * scale).round().max(1.0) as u32;
        anyhow::ensure!(
            w.checked_mul(cols).is_some_and(|v| v <= 16384)
                && h.checked_mul(rows).is_some_and(|v| v <= 16384)
                && w as u64 * h as u64 * rows as u64 * cols as u64 <= 64 * 1024 * 1024,
            "Contact sheet is too large; reduce scale/count"
        );
        let mut sheet = RgbaImage::new(w * cols, h * rows);
        let to = to.min(t.duration_ms().saturating_sub(1));
        anyhow::ensure!(from <= to, "Contact sheet starts beyond the timeline");
        for i in 0..count {
            let at = from
                + ((to - from) as u128 * i as u128 / count.saturating_sub(1).max(1) as u128) as u64;
            let img = self.frame_with_timecode(t, at, scale, true, hud)?;
            image::imageops::replace(
                &mut sheet,
                &img,
                ((i % cols) * w) as i64,
                ((i / cols) * h) as i64,
            );
        }
        Ok(sheet)
    }
}
