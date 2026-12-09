use image::RgbaImage;
use std::{collections::HashMap, sync::Arc};
struct Raster {
    image: Arc<RgbaImage>,
    used: u64,
}
#[derive(Default)]
pub struct SvgRenderer {
    trees: HashMap<String, resvg::usvg::Tree>,
    rasters: HashMap<String, Raster>,
    tick: u64,
    pub rasterizations: u64,
}
impl SvgRenderer {
    pub fn rasterize(
        &mut self,
        markup: &str,
        canvas: (u32, u32),
        scale: f64,
    ) -> anyhow::Result<Arc<RgbaImage>> {
        let hash = blake3::hash(markup.as_bytes()).to_hex().to_string();
        if !self.trees.contains_key(&hash) {
            let mut opts = resvg::usvg::Options::default();
            opts.font_family = "Noto Sans".into();
            let font = resvg::usvg::FontdbResolver::new(|| {
                let mut db = resvg::usvg::fontdb::Database::new();
                db.load_font_data(include_bytes!("../assets/fonts/NotoSans-Regular.ttf").to_vec());
                db.set_sans_serif_family("Noto Sans");
                db
            });
            let resolvers = resvg::usvg::Resolvers {
                font: &font,
                ..Default::default()
            };
            let tree = resvg::usvg::Tree::from_str(markup, &opts, &resolvers)?;
            if self.trees.len() >= 64 {
                self.trees.clear();
            }
            self.trees.insert(hash.clone(), tree);
        }
        let tree = &self.trees[&hash];
        let size = tree.size();
        let fit = (canvas.0 as f64 / size.width() as f64)
            .min(canvas.1 as f64 / size.height() as f64)
            * scale;
        let w = (size.width() as f64 * fit).round().max(1.0) as u32;
        let h = (size.height() as f64 * fit).round().max(1.0) as u32;
        anyhow::ensure!(
            w <= 8192 && h <= 8192,
            "SVG raster exceeds 8192 pixels; reduce scale"
        );
        let key = format!("{hash}:{w}:{h}");
        self.tick += 1;
        if let Some(r) = self.rasters.get_mut(&key) {
            r.used = self.tick;
            return Ok(r.image.clone());
        }
        let mut pix = resvg::tiny_skia::Pixmap::new(w, h)
            .ok_or_else(|| anyhow::anyhow!("Invalid SVG raster dimensions"))?;
        resvg::render(
            tree,
            resvg::tiny_skia::Transform::from_scale(
                w as f32 / size.width(),
                h as f32 / size.height(),
            ),
            &mut pix.as_mut(),
        );
        let mut bytes = pix.take();
        for p in bytes.chunks_exact_mut(4) {
            if p[3] > 0 {
                for i in 0..3 {
                    p[i] = (p[i] as u32 * 255 / p[3] as u32).min(255) as u8;
                }
            }
        }
        let image = Arc::new(RgbaImage::from_raw(w, h, bytes).unwrap());
        while self.rasters.values().map(|r| r.image.len()).sum::<usize>() + image.len()
            > 64 * 1024 * 1024
            && !self.rasters.is_empty()
        {
            let oldest = self
                .rasters
                .iter()
                .min_by_key(|(_, r)| r.used)
                .unwrap()
                .0
                .clone();
            self.rasters.remove(&oldest);
        }
        self.rasters.insert(
            key,
            Raster {
                image: image.clone(),
                used: self.tick,
            },
        );
        self.rasterizations += 1;
        Ok(image)
    }
}
