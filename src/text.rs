use crate::{dag::ActiveCaption, schema::color};
use cosmic_text::{
    Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight,
};
use image::RgbaImage;
use std::path::Path;
pub struct TextRenderer {
    fonts: FontSystem,
    swash: SwashCache,
}
impl TextRenderer {
    pub fn new(custom_font: Option<&Path>) -> anyhow::Result<Self> {
        let mut fonts = FontSystem::new();
        fonts
            .db_mut()
            .load_font_data(include_bytes!("../assets/fonts/NotoSans-Regular.ttf").to_vec());
        fonts.db_mut().set_sans_serif_family("Noto Sans");
        if let Some(p) = custom_font {
            let before = fonts.db().faces().count();
            fonts.db_mut().load_font_file(p)?;
            anyhow::ensure!(
                fonts.db().faces().count() > before,
                "No usable font in {}",
                p.display()
            );
            let family = fonts
                .db()
                .faces()
                .last()
                .and_then(|f| f.families.first())
                .map(|f| f.0.clone());
            if let Some(f) = family {
                fonts.db_mut().set_sans_serif_family(f);
            }
        }
        Ok(Self {
            fonts,
            swash: SwashCache::new(),
        })
    }
    pub fn rasterize(
        &mut self,
        width: u32,
        height: u32,
        captions: &[ActiveCaption],
        hud: Option<(u64, u32)>,
    ) -> anyhow::Result<RgbaImage> {
        self.rasterize_with_guides(width, height, captions, hud, true)
    }
    pub fn rasterize_with_guides(
        &mut self,
        width: u32,
        height: u32,
        captions: &[ActiveCaption],
        hud: Option<(u64, u32)>,
        guides: bool,
    ) -> anyhow::Result<RgbaImage> {
        self.rasterize_with_guides_rate(
            width,
            height,
            captions,
            hud.map(|(ms, fps)| (ms, fps as f64)),
            guides,
        )
    }
    pub fn rasterize_with_guides_rate(
        &mut self,
        width: u32,
        height: u32,
        captions: &[ActiveCaption],
        hud: Option<(u64, f64)>,
        guides: bool,
    ) -> anyhow::Result<RgbaImage> {
        let mut pix = tiny_skia::Pixmap::new(width, height)
            .ok_or_else(|| anyhow::anyhow!("Invalid caption surface size"))?;
        for c in captions {
            let opacity = c.motion.opacity as f32;
            if opacity <= 0.0001 {
                continue;
            }
            let scale = c.motion.scale as f32;
            let size = (height as f32
                * (c.caption.font_size.unwrap_or(59.4) / 1080.) as f32
                * scale)
                .max(if (scale - 1.).abs() < 0.0001 {
                    9.0
                } else {
                    1.0
                });
            let line = size * 1.3;
            let safe = width as f32 * c.caption.max_width.unwrap_or(0.8) as f32 * scale;
            let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, line));
            buffer.set_size(Some(safe), None);
            let attrs = Attrs::new().family(Family::SansSerif).weight(Weight::BOLD);
            if c.caption.style == "word-highlight" && !c.caption.words.is_empty() {
                let accent = color(&c.caption.accent_color).unwrap_or([255, 46, 136, 255]);
                let words: Vec<String> = c
                    .caption
                    .words
                    .iter()
                    .map(|w| format!("{} ", w.word))
                    .collect();
                buffer.set_rich_text(
                    words.iter().enumerate().map(|(i, w)| {
                        (
                            w.as_str(),
                            attrs.clone().color(if Some(i) == c.active_word {
                                Color::rgba(accent[0], accent[1], accent[2], accent[3])
                            } else {
                                Color::rgb(255, 255, 255)
                            }),
                        )
                    }),
                    &attrs,
                    Shaping::Advanced,
                    Some(Align::Center),
                );
            } else {
                buffer.set_text(
                    &c.caption.text,
                    &attrs,
                    Shaping::Advanced,
                    Some(Align::Center),
                );
            }
            buffer.shape_until_scroll(&mut self.fonts, false);
            let lines = buffer.layout_runs().count().max(1);
            let text_h = lines as f32 * line;
            let base_h = text_h / scale.max(0.001);
            let base_center = match c.caption.position.as_str() {
                "top" => height as f32 * 0.1 + base_h * 0.5,
                "center" => height as f32 * 0.5,
                _ => height as f32 * 0.9 - base_h * 0.5,
            };
            let y = c
                .caption
                .y
                .map(|v| height as f32 * v as f32)
                .unwrap_or(base_center)
                + height as f32 * c.motion.y as f32
                - text_h * 0.5;
            let center_x = width as f32 * (c.caption.x.unwrap_or(0.5) + c.motion.x) as f32;
            let x = center_x - safe * 0.5;
            if c.caption.style == "bold-box" || c.caption.style == "word-highlight" {
                let maxw = buffer
                    .layout_runs()
                    .map(|r| r.line_w)
                    .fold(0.0_f32, f32::max);
                pill(
                    &mut pix,
                    center_x - maxw * 0.5 - size * 0.35,
                    y - size * 0.15,
                    maxw + size * 0.7,
                    text_h + size * 0.3,
                    [8, 8, 12, (230. * opacity) as u8],
                );
            }
            if c.caption.style == "minimal" {
                draw(
                    &mut pix,
                    &mut buffer,
                    &mut self.fonts,
                    &mut self.swash,
                    x + 1.5,
                    y + 1.5,
                    Color::rgba(0, 0, 0, 220),
                    opacity,
                );
            }
            draw(
                &mut pix,
                &mut buffer,
                &mut self.fonts,
                &mut self.swash,
                x,
                y,
                if c.caption.style == "accent-highlight" {
                    let c = color(&c.caption.accent_color).unwrap_or([255, 46, 136, 255]);
                    Color::rgba(c[0], c[1], c[2], c[3])
                } else {
                    Color::rgb(255, 255, 255)
                },
                opacity,
            );
        }
        if let Some((ms, fps)) = hud {
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(0, 220, 170, 160);
            if guides {
                for (x, y, w, h) in [
                    (
                        width as f32 * 0.1,
                        height as f32 * 0.1,
                        width as f32 * 0.8,
                        1.0,
                    ),
                    (
                        width as f32 * 0.1,
                        height as f32 * 0.9,
                        width as f32 * 0.8,
                        1.0,
                    ),
                    (
                        width as f32 * 0.1,
                        height as f32 * 0.1,
                        1.0,
                        height as f32 * 0.8,
                    ),
                    (
                        width as f32 * 0.9,
                        height as f32 * 0.1,
                        1.0,
                        height as f32 * 0.8,
                    ),
                ] {
                    if let Some(r) = tiny_skia::Rect::from_xywh(x, y, w, h) {
                        pix.fill_rect(r, &paint, Default::default(), None);
                    }
                }
            }
            let label = format!(
                "{:02}:{:02}:{:02}.{:03}  F{}",
                ms / 3600000,
                ms / 60000 % 60,
                ms / 1000 % 60,
                ms % 1000,
                (ms as f64 * fps / 1000.).floor() as u64
            );
            let size = (height as f32 * 0.035).max(10.0);
            let mut b = Buffer::new(&mut self.fonts, Metrics::new(size, size * 1.4));
            b.set_size(Some(width as f32), None);
            b.set_text(
                &label,
                &Attrs::new().family(Family::SansSerif),
                Shaping::Advanced,
                None,
            );
            pill(
                &mut pix,
                2.0,
                2.0,
                (label.len() as f32 * size * 0.65).min(width as f32 - 4.0),
                size * 1.5,
                [0, 0, 0, 210],
            );
            draw(
                &mut pix,
                &mut b,
                &mut self.fonts,
                &mut self.swash,
                5.0,
                3.0,
                Color::rgb(255, 255, 255),
                1.,
            );
        }
        // tiny-skia stores premultiplied RGBA; wgpu uses straight alpha textures.
        let mut raw = pix.take();
        for p in raw.chunks_exact_mut(4) {
            if p[3] > 0 {
                for i in 0..3 {
                    p[i] = (p[i] as u32 * 255 / p[3] as u32).min(255) as u8;
                }
            }
        }
        Ok(RgbaImage::from_raw(width, height, raw).unwrap())
    }
}
fn draw(
    pix: &mut tiny_skia::Pixmap,
    b: &mut Buffer,
    fonts: &mut FontSystem,
    swash: &mut SwashCache,
    x: f32,
    y: f32,
    color: Color,
    opacity: f32,
) {
    b.draw(fonts, swash, color, |dx, dy, w, h, c| {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(c.r(), c.g(), c.b(), (c.a() as f32 * opacity) as u8);
        if let Some(r) = tiny_skia::Rect::from_xywh(
            x.round() + dx as f32,
            y.round() + dy as f32,
            w as f32,
            h as f32,
        ) {
            pix.fill_rect(r, &paint, Default::default(), None);
        }
    });
}
fn pill(pix: &mut tiny_skia::Pixmap, x: f32, y: f32, w: f32, h: f32, rgba: [u8; 4]) {
    let r = (h * 0.18).min(w * 0.5);
    let mut path = tiny_skia::PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(x + w - r, y);
    path.quad_to(x + w, y, x + w, y + r);
    path.line_to(x + w, y + h - r);
    path.quad_to(x + w, y + h, x + w - r, y + h);
    path.line_to(x + r, y + h);
    path.quad_to(x, y + h, x, y + h - r);
    path.line_to(x, y + r);
    path.quad_to(x, y, x + r, y);
    path.close();
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    if let Some(path) = path.finish() {
        pix.fill_path(
            &path,
            &paint,
            tiny_skia::FillRule::Winding,
            Default::default(),
            None,
        );
    }
}
