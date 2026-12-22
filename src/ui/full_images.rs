//! Full-size images for the loupe, decoded on background threads.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, ColorImage, TextureFilter, TextureHandle, TextureOptions, Vec2, vec2};
use image::imageops::FilterType;

use crate::decode::{self, Preview};

/// Decodes running at once. Stepping quickly past photos leaves theirs running, so this also
/// bounds the memory they use.
const MAX_DECODES: usize = 2;
/// Neighbours are loaded ahead only while everything fits in this many bytes.
const MEMORY_BUDGET: usize = 768 << 20;

pub struct FullImage {
    pub texture: TextureHandle,
    /// Size of the decoded image. The texture is smaller if the GPU can't hold it.
    pub size: Vec2,
}

pub enum Full<'a> {
    Loading,
    Ready(&'a FullImage),
    Failed(&'a str),
}

enum Slot {
    Loading,
    Ready(FullImage),
    Failed(String),
}

struct Decoded {
    pixels: ColorImage,
    size: Vec2,
}

pub struct FullImages {
    slots: HashMap<PathBuf, Slot>,
    decoding: usize,
    tx: Sender<(PathBuf, Result<Decoded, String>)>,
    rx: Receiver<(PathBuf, Result<Decoded, String>)>,
}

impl Default for FullImages {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            slots: HashMap::new(),
            decoding: 0,
            tx,
            rx,
        }
    }
}

impl FullImages {
    /// Keeps `current` loaded and, once it is, as many of `neighbours` (most useful first) as
    /// fit in memory. Everything else is dropped. Call every frame.
    pub fn update(&mut self, ctx: &egui::Context, current: &Path, neighbours: &[&Path]) {
        while let Ok((path, result)) = self.rx.try_recv() {
            self.decoding -= 1;
            // Skip results for photos that have been stepped past.
            if let Some(slot @ Slot::Loading) = self.slots.get_mut(&path) {
                *slot = match result {
                    Ok(d) => Slot::Ready(FullImage {
                        texture: upload(ctx, &path, d.pixels),
                        size: d.size,
                    }),
                    Err(e) => Slot::Failed(e),
                };
            }
        }

        let fit = match self.slots.get(current) {
            Some(Slot::Ready(full)) => {
                (MEMORY_BUDGET / full.texture.byte_size().max(1)).saturating_sub(1)
            }
            _ => neighbours.len(),
        };
        let neighbours = &neighbours[..neighbours.len().min(fit)];
        self.slots
            .retain(|path, _| path == current || neighbours.contains(&path.as_path()));

        self.start(ctx, current);
        if !matches!(self.slots.get(current), None | Some(Slot::Loading)) {
            for path in neighbours {
                self.start(ctx, path);
            }
        }
    }

    pub fn get(&self, path: &Path) -> Full<'_> {
        match self.slots.get(path) {
            Some(Slot::Ready(full)) => Full::Ready(full),
            Some(Slot::Failed(e)) => Full::Failed(e),
            Some(Slot::Loading) | None => Full::Loading,
        }
    }

    fn start(&mut self, ctx: &egui::Context, path: &Path) {
        if self.decoding >= MAX_DECODES || self.slots.contains_key(path) {
            return;
        }
        self.slots.insert(path.to_path_buf(), Slot::Loading);
        self.decoding += 1;
        let max_side = ctx.input(|i| i.max_texture_side);
        let (ctx, tx, path) = (ctx.clone(), self.tx.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            // A result must always be sent, or the photo would stay "loading" for good.
            let result = catch_unwind(AssertUnwindSafe(|| decode(&path, max_side)))
                .unwrap_or_else(|_| Err("the image decoder crashed".into()));
            let _ = tx.send((path, result));
            ctx.request_repaint();
        });
    }
}

fn decode(path: &Path, max_side: usize) -> Result<Decoded, String> {
    let mut image = decode::load(path, Preview::Largest)
        .map_err(|e| format!("{e:#}"))?
        .image;
    let size = vec2(image.width() as f32, image.height() as f32);
    let max_side = u32::try_from(max_side).unwrap_or(u32::MAX);
    if image.width().max(image.height()) > max_side {
        image = image.resize(max_side, max_side, FilterType::Triangle);
    }
    let resolution = [image.width() as usize, image.height() as usize];
    let pixels = if image.color().has_alpha() {
        ColorImage::from_rgba_unmultiplied(resolution, &image.into_rgba8())
    } else {
        ColorImage::from_rgb(resolution, &image.into_rgb8())
    };
    Ok(Decoded { pixels, size })
}

fn upload(ctx: &egui::Context, path: &Path, pixels: ColorImage) -> TextureHandle {
    // Mipmaps keep a large photo from shimmering when it's scaled down to fit the window.
    let options = TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
    ctx.load_texture(path.to_string_lossy(), pixels, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn settle(images: &mut FullImages, ctx: &egui::Context, current: &Path, near: &[&Path]) {
        let start = Instant::now();
        loop {
            images.update(ctx, current, near);
            if images.decoding == 0 {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "decoding hung");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn loads_neighbours_and_drops_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| dir.path().join(name);
        let (a, b, bad) = (file("a.png"), file("b.png"), file("bad.png"));
        image::RgbImage::new(3000, 20).save(&a).unwrap();
        image::RgbaImage::new(30, 20).save(&b).unwrap();
        std::fs::write(&bad, b"not an image").unwrap();

        let ctx = egui::Context::default();
        let mut images = FullImages::default();
        settle(&mut images, &ctx, &a, &[&b]);
        let Full::Ready(full) = images.get(&a) else {
            panic!("a should be loaded");
        };
        assert_eq!(full.size, vec2(3000.0, 20.0));
        // egui's default limit is 2048.
        assert_eq!(full.texture.resolution()[0], 2048);
        assert!(matches!(images.get(&b), Full::Ready(_)));

        settle(&mut images, &ctx, &bad, &[&b]);
        assert!(matches!(images.get(&bad), Full::Failed(_)));
        assert!(matches!(images.get(&b), Full::Ready(_)));
        assert!(!images.slots.contains_key(&a));
    }
}
