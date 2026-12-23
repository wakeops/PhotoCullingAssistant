//! GPU textures for the cached thumbnails, created lazily and evicted when unused.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::library::Library;

/// Time per frame spent turning cached thumbnails into textures.
const BUDGET: Duration = Duration::from_millis(12);
/// Evict down to three quarters of this once it's exceeded.
const MAX_TEXTURES: usize = 600;

/// What a tile has to show for its image.
#[derive(Clone, Copy)]
pub enum Thumb<'a> {
    Ready(&'a egui::TextureHandle),
    /// The cached thumbnail couldn't be decoded.
    Broken,
    /// Not loaded yet.
    Pending,
}

impl Thumb<'_> {
    pub fn texture(self) -> Option<TextureHandle> {
        match self {
            Thumb::Ready(texture) => Some(texture.clone()),
            Thumb::Broken | Thumb::Pending => None,
        }
    }
}

struct Entry {
    handle: Option<TextureHandle>,
    last_used: u64,
}

/// Textures keyed by file name.
#[derive(Default)]
pub struct Textures {
    entries: HashMap<String, Entry>,
    frame: u64,
}

impl Textures {
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Call once per frame, before [`get`](Self::get).
    pub fn next_frame(&mut self) {
        self.frame += 1;
    }

    /// The texture for `name`, marking it as used this frame.
    pub fn get(&mut self, name: &str) -> Thumb<'_> {
        match self.entries.get_mut(name) {
            Some(e) => {
                e.last_used = self.frame;
                e.handle.as_ref().map_or(Thumb::Broken, Thumb::Ready)
            }
            None => Thumb::Pending,
        }
    }

    /// Creates textures for the `visible` photo indices within a per-frame time budget (asking
    /// for another frame if it runs out), then evicts the least recently used ones if there
    /// are too many.
    pub fn load(&mut self, ctx: &egui::Context, lib: &Library, visible: &[usize]) {
        let start = Instant::now();
        for &index in visible {
            let name = &lib.photos[index].name;
            if self.entries.contains_key(name) {
                continue;
            }
            if start.elapsed() > BUDGET {
                ctx.request_repaint();
                break;
            }
            let handle = lib
                .thumbnail_bytes(index)
                .and_then(|bytes| decode(ctx, name, &bytes));
            self.entries.insert(
                name.clone(),
                Entry {
                    handle,
                    last_used: self.frame,
                },
            );
        }
        if self.entries.len() > MAX_TEXTURES {
            let keep: HashSet<&str> = visible
                .iter()
                .map(|&i| lib.photos[i].name.as_str())
                .collect();
            self.evict(MAX_TEXTURES * 3 / 4, &keep);
        }
    }

    fn evict(&mut self, target: usize, keep: &HashSet<&str>) {
        let mut ages: Vec<(u64, String)> = self
            .entries
            .iter()
            .filter(|(k, _)| !keep.contains(k.as_str()))
            .map(|(k, e)| (e.last_used, k.clone()))
            .collect();
        ages.sort_unstable();
        let excess = self.entries.len().saturating_sub(target);
        for (_, name) in ages.into_iter().take(excess) {
            self.entries.remove(&name);
        }
    }
}

fn decode(ctx: &egui::Context, name: &str, jpeg: &[u8]) -> Option<TextureHandle> {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(name, color, TextureOptions::LINEAR))
}
