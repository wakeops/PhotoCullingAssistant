//! Per-photo analysis: technical quality metrics, a perceptual hash for burst grouping, and the
//! cached thumbnail.
//!
//! The metrics are stored in the sidecar and turned into [`Issue`]s at load time, so thresholds
//! can be tuned without re-processing anyone's photos. Bump [`ANALYSIS_VERSION`] whenever the
//! way a stored value is *computed* changes.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, RgbImage};
use serde::{Deserialize, Serialize};

/// Version of the metric/hash/thumbnail computations. Sidecar entries written by another version
/// are processed again.
pub const ANALYSIS_VERSION: u32 = 1;

/// Long edge the image is scaled to before measuring, so metrics don't depend on how large the
/// camera's embedded preview happened to be.
pub const ANALYSIS_EDGE: u32 = 768;
/// Long edge of the cached thumbnail.
pub const THUMB_EDGE: u32 = 360;
const THUMB_QUALITY: u8 = 78;
/// Sharpness is measured per tile on a `TILES` x `TILES` grid; the photo's score is the mean of
/// its `TOP_TILES` sharpest tiles, so a sharp subject against a deliberately soft background
/// still counts as sharp.
const TILES: u32 = 6;
const TOP_TILES: usize = 3;

// Thresholds that turn metrics into issues.
/// Calibrated on real camera previews: sharp photos score roughly 500-4000; the same photos
/// with a 2 px Gaussian blur at 1600 px wide (visibly soft) score roughly 50-300.
pub const BLUR_THRESHOLD: f32 = 150.0;
pub const HIGHLIGHT_CLIP_THRESHOLD: f32 = 0.03;
pub const SHADOW_CLIP_THRESHOLD: f32 = 0.05;
pub const UNDEREXPOSED_MEAN: f32 = 45.0;
pub const OVEREXPOSED_MEAN: f32 = 205.0;
pub const LOW_CONTRAST_STD: f32 = 22.0;
/// A pixel is "blown" when its brightest channel is at least this, "crushed" when its brightest
/// channel is at most `SHADOW_LEVEL`.
const HIGHLIGHT_LEVEL: u8 = 253;
const SHADOW_LEVEL: u8 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    /// Variance of the Laplacian over the sharpest tiles (higher = sharper).
    pub sharpness: f32,
    /// Fraction of pixels with a clipped highlight channel.
    pub highlight_clip: f32,
    /// Fraction of pixels that are (near) pure black.
    pub shadow_clip: f32,
    /// Mean luma, 0-255.
    pub mean_luma: f32,
    /// Standard deviation of luma, 0-255.
    pub luma_std: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Issue {
    Blurry,
    BlownHighlights,
    CrushedShadows,
    Underexposed,
    Overexposed,
    LowContrast,
}

impl Issue {
    pub fn label(self) -> &'static str {
        match self {
            Issue::Blurry => "Blurry",
            Issue::BlownHighlights => "Blown highlights",
            Issue::CrushedShadows => "Crushed shadows",
            Issue::Underexposed => "Underexposed",
            Issue::Overexposed => "Overexposed",
            Issue::LowContrast => "Low contrast",
        }
    }

    /// RGB colour used for the issue's chip.
    pub fn color(self) -> [u8; 3] {
        match self {
            Issue::Blurry => [214, 120, 30],
            Issue::BlownHighlights => [200, 60, 60],
            Issue::CrushedShadows => [120, 80, 170],
            Issue::Underexposed => [60, 90, 160],
            Issue::Overexposed => [180, 150, 30],
            Issue::LowContrast => [110, 110, 110],
        }
    }
}

impl Metrics {
    pub fn issues(&self) -> Vec<Issue> {
        let mut out = Vec::new();
        if self.sharpness < BLUR_THRESHOLD {
            out.push(Issue::Blurry);
        }
        if self.highlight_clip > HIGHLIGHT_CLIP_THRESHOLD {
            out.push(Issue::BlownHighlights);
        }
        if self.shadow_clip > SHADOW_CLIP_THRESHOLD {
            out.push(Issue::CrushedShadows);
        }
        if self.mean_luma < UNDEREXPOSED_MEAN {
            out.push(Issue::Underexposed);
        }
        if self.mean_luma > OVEREXPOSED_MEAN {
            out.push(Issue::Overexposed);
        }
        if self.luma_std < LOW_CONTRAST_STD {
            out.push(Issue::LowContrast);
        }
        out
    }

    /// One line per metric, for tooltips.
    pub fn describe(&self) -> String {
        format!(
            "Sharpness: {:.0} (blurry below {:.0})\nBlown highlights: {:.1}% of pixels\n\
             Crushed shadows: {:.1}% of pixels\nMean brightness: {:.0} / 255\nContrast (std dev): {:.0}",
            self.sharpness,
            BLUR_THRESHOLD,
            self.highlight_clip * 100.0,
            self.shadow_clip * 100.0,
            self.mean_luma,
            self.luma_std
        )
    }
}

/// Everything computed from one decoded image.
pub struct Analysis {
    pub metrics: Metrics,
    pub dhash: u64,
    /// JPEG-encoded thumbnail.
    pub thumbnail: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub fn analyze(image: &DynamicImage) -> anyhow::Result<Analysis> {
    let (width, height) = (image.width(), image.height());
    let small = if width.max(height) > ANALYSIS_EDGE {
        image.resize(ANALYSIS_EDGE, ANALYSIS_EDGE, FilterType::Triangle)
    } else {
        image.clone()
    };
    let rgb = small.to_rgb8();
    let metrics = measure(&rgb);
    let dhash = dhash(&small);
    let thumbnail = encode_thumbnail(image)?;
    Ok(Analysis {
        metrics,
        dhash,
        thumbnail,
        width,
        height,
    })
}

fn luma(p: &image::Rgb<u8>) -> f32 {
    0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])
}

pub fn measure(rgb: &RgbImage) -> Metrics {
    let n = (rgb.width() * rgb.height()).max(1) as f32;
    let (mut sum, mut sum_sq, mut blown, mut crushed) = (0f64, 0f64, 0u32, 0u32);
    let mut gray = Vec::with_capacity((rgb.width() * rgb.height()) as usize);
    for p in rgb.pixels() {
        let l = luma(p);
        gray.push(l);
        sum += f64::from(l);
        sum_sq += f64::from(l) * f64::from(l);
        let max = p[0].max(p[1]).max(p[2]);
        if max >= HIGHLIGHT_LEVEL {
            blown += 1;
        }
        if max <= SHADOW_LEVEL {
            crushed += 1;
        }
    }
    let mean = sum / f64::from(n);
    let var = (sum_sq / f64::from(n) - mean * mean).max(0.0);
    Metrics {
        sharpness: sharpness(&gray, rgb.width(), rgb.height()),
        highlight_clip: blown as f32 / n,
        shadow_clip: crushed as f32 / n,
        mean_luma: mean as f32,
        luma_std: var.sqrt() as f32,
    }
}

/// Mean of the highest per-tile variances of the 4-neighbour Laplacian.
pub fn sharpness(gray: &[f32], w: u32, h: u32) -> f32 {
    if w < 3 || h < 3 {
        return 0.0;
    }
    let (w, h) = (w as usize, h as usize);
    let tiles = TILES as usize;
    let mut stats = vec![(0f64, 0f64, 0u32); tiles * tiles];
    for y in 1..h - 1 {
        let ty = (y * tiles / h).min(tiles - 1);
        for x in 1..w - 1 {
            let c = gray[y * w + x];
            let lap = gray[(y - 1) * w + x]
                + gray[(y + 1) * w + x]
                + gray[y * w + x - 1]
                + gray[y * w + x + 1]
                - 4.0 * c;
            let tx = (x * tiles / w).min(tiles - 1);
            let s = &mut stats[ty * tiles + tx];
            s.0 += f64::from(lap);
            s.1 += f64::from(lap) * f64::from(lap);
            s.2 += 1;
        }
    }
    let mut vars: Vec<f64> = stats
        .iter()
        .filter(|s| s.2 > 0)
        .map(|&(s, sq, n)| {
            let n = f64::from(n);
            let m = s / n;
            (sq / n - m * m).max(0.0)
        })
        .collect();
    vars.sort_by(|a, b| b.total_cmp(a));
    let top: Vec<f64> = vars.into_iter().take(TOP_TILES).collect();
    if top.is_empty() {
        return 0.0;
    }
    (top.iter().sum::<f64>() / top.len() as f64) as f32
}

/// 64-bit difference hash: compares horizontally adjacent pixels of a 9x8 grayscale thumbnail.
pub fn dhash(image: &DynamicImage) -> u64 {
    let small: GrayImage = image::imageops::resize(&image.to_luma8(), 9, 8, FilterType::Triangle);
    let mut hash = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            let left = small.get_pixel(x, y)[0];
            let right = small.get_pixel(x + 1, y)[0];
            hash = (hash << 1) | u64::from(left > right);
        }
    }
    hash
}

pub fn hamming(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

fn encode_thumbnail(image: &DynamicImage) -> anyhow::Result<Vec<u8>> {
    let thumb = if image.width().max(image.height()) > THUMB_EDGE {
        image.resize(THUMB_EDGE, THUMB_EDGE, FilterType::CatmullRom)
    } else {
        image.clone()
    };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(Cursor::new(&mut out), THUMB_QUALITY)
        .encode_image(&thumb.to_rgb8())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    /// A "scene" with plenty of hard edges at several scales.
    fn sharp_scene(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            let check = ((x / 8) + (y / 8)) % 2 == 0;
            let stripe = (x / 3) % 2 == 0;
            let v: u8 = match (check, stripe) {
                (true, true) => 200,
                (true, false) => 150,
                (false, true) => 90,
                (false, false) => 40,
            };
            Rgb([v, v, v])
        })
    }

    #[test]
    fn sharp_vs_blurred() {
        let sharp = sharp_scene(768, 512);
        let blurred = image::imageops::blur(&sharp, 3.0);
        let s = measure(&sharp);
        let b = measure(&blurred);
        assert!(s.sharpness > BLUR_THRESHOLD, "sharp scored {}", s.sharpness);
        assert!(
            b.sharpness < BLUR_THRESHOLD,
            "blurred scored {}",
            b.sharpness
        );
        assert!(!s.issues().contains(&Issue::Blurry));
        assert!(b.issues().contains(&Issue::Blurry));
    }

    #[test]
    fn sharp_subject_on_soft_background_is_not_blurry() {
        let mut img = image::imageops::blur(&sharp_scene(768, 512), 4.0);
        let subject = sharp_scene(200, 200);
        image::imageops::replace(&mut img, &subject, 280, 150);
        assert!(!measure(&img).issues().contains(&Issue::Blurry));
    }

    #[test]
    fn exposure_problems() {
        let white = RgbImage::from_pixel(100, 100, Rgb([255, 255, 255]));
        let m = measure(&white);
        assert!(m.issues().contains(&Issue::BlownHighlights));
        assert!(m.issues().contains(&Issue::Overexposed));

        let black = RgbImage::from_pixel(100, 100, Rgb([0, 0, 0]));
        let m = measure(&black);
        assert!(m.issues().contains(&Issue::CrushedShadows));
        assert!(m.issues().contains(&Issue::Underexposed));

        let flat = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        assert!(measure(&flat).issues().contains(&Issue::LowContrast));

        let good = sharp_scene(400, 300);
        assert!(measure(&good).issues().is_empty(), "{:?}", measure(&good));
    }

    #[test]
    fn dhash_similarity() {
        let scene = sharp_scene(300, 200);
        let a = DynamicImage::ImageRgb8(scene.clone());
        let mut brighter = scene;
        for p in brighter.pixels_mut() {
            p.0 = p.0.map(|c| c.saturating_add(20));
        }
        let brighter = DynamicImage::ImageRgb8(brighter);
        let other = DynamicImage::ImageRgb8(RgbImage::from_fn(300, 200, |x, _| {
            let v = (255 - x * 255 / 300) as u8;
            Rgb([v, v, v])
        }));
        assert!(hamming(dhash(&a), dhash(&brighter)) <= 4);
        assert!(hamming(dhash(&a), dhash(&other)) > 16);
    }

    #[test]
    fn thumbnail_is_bounded_jpeg() {
        let a = analyze(&DynamicImage::ImageRgb8(sharp_scene(1600, 900))).unwrap();
        let t = image::load_from_memory(&a.thumbnail).unwrap();
        assert_eq!(t.width(), THUMB_EDGE);
        assert!(t.height() < THUMB_EDGE);
        assert_eq!((a.width, a.height), (1600, 900));
    }
}
