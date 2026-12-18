//! Grouping visually similar photos anywhere in the folder, not just neighbours in time.
//!
//! Only the images are compared, never capture times. Each photo gets a [`Signature`]: a
//! 16x16 copy of the image. Two photos are compared at small offsets (up to one cell, about 6%
//! of the frame, either way), so a shot reframed slightly still lines up, and at the offset
//! that lines up best:
//!
//! - **layout**: the pattern of light and dark (correlation of the greyscale copies);
//! - **colour**: the colours, after removing any overall shift between the photos;
//! - **exposure**: that overall shift (exposure or white balance), with its own limit;
//! - **contrast**: how much the spread of grey levels differs, so a nearly empty grey frame
//!   doesn't match a busy one just because their faint patterns correlate.
//!
//! A 64-bit difference hash isn't enough here: flat, low-texture frames (sky, water, fog) all
//! hash alike, so unrelated photos matched while near-duplicates sometimes didn't.

use std::collections::HashSet;

use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView};
use rayon::prelude::*;

/// Side of the small copy that is compared.
const EDGE: usize = 16;
const CELLS: usize = EDGE * EDGE;
/// How far (in cells) one copy is shifted against the other when lining them up.
const MAX_SHIFT: isize = 1;
/// A region whose grey levels vary less than this (standard deviation, 0-255) is flat: it has
/// no pattern worth comparing, only noise.
const FLAT_STD: f32 = 2.0;

/// What similar grouping compares.
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    /// Grey level of each cell, 0-255, row by row.
    luma: [f32; CELLS],
    /// RGB of each cell, 0-1, softened with a 3x3 box blur so a slight offset matters less.
    rgb: [[f32; 3]; CELLS],
    /// Mean RGB of the whole image, 0-1: a cheap first check.
    mean: [f32; 3],
    portrait: bool,
}

/// How two signatures differ, at the offset that lines them up best.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comparison {
    /// 0 for the same pattern, 1 for unrelated, up to 2 for inverted. Two flat images have the
    /// same (empty) pattern; a flat and a patterned one are unrelated.
    pub layout: f32,
    /// Mean absolute colour difference after removing the overall shift, 0-1.
    pub colour: f32,
    /// The overall shift: mean absolute difference of the average colours, 0-1.
    pub exposure: f32,
    /// How much the contrast differs: |ln(ratio of the grey levels' standard deviations)|.
    /// 0 for the same contrast; ln 2 = 0.69 when one has twice the other's.
    pub contrast: f32,
}

impl Signature {
    /// Computed from the cached thumbnail; any size works, since it's scaled down first.
    pub fn new(image: &DynamicImage) -> Self {
        let (w, h) = image.dimensions();
        let small = image::imageops::resize(
            &image.to_rgb8(),
            EDGE as u32,
            EDGE as u32,
            FilterType::Triangle,
        );
        let mut raw = [[0f32; 3]; CELLS];
        let mut luma = [0f32; CELLS];
        for (k, p) in small.pixels().enumerate() {
            let [r, g, b] = p.0.map(f32::from);
            raw[k] = [r / 255.0, g / 255.0, b / 255.0];
            luma[k] = 0.299 * r + 0.587 * g + 0.114 * b;
        }
        let mut rgb = [[0f32; 3]; CELLS];
        let mut mean = [0f32; 3];
        for y in 0..EDGE {
            for x in 0..EDGE {
                let mut sum = [0f32; 3];
                let mut count = 0.0;
                for yy in y.saturating_sub(1)..(y + 2).min(EDGE) {
                    for xx in x.saturating_sub(1)..(x + 2).min(EDGE) {
                        for c in 0..3 {
                            sum[c] += raw[yy * EDGE + xx][c];
                        }
                        count += 1.0;
                    }
                }
                rgb[y * EDGE + x] = sum.map(|v| v / count);
                for c in 0..3 {
                    mean[c] += raw[y * EDGE + x][c] / CELLS as f32;
                }
            }
        }
        Self {
            luma,
            rgb,
            mean,
            portrait: h > w,
        }
    }

    /// Compares the two at every offset up to [`MAX_SHIFT`] and reports the best-aligned one.
    pub fn compare(&self, other: &Self) -> Comparison {
        let mut best = (f32::INFINITY, 0.0, 0, 0);
        for dy in -MAX_SHIFT..=MAX_SHIFT {
            for dx in -MAX_SHIFT..=MAX_SHIFT {
                let (layout, contrast) = self.layout_at(other, dy, dx);
                if layout < best.0 {
                    best = (layout, contrast, dy, dx);
                }
            }
        }
        let (layout, contrast, dy, dx) = best;
        let (colour, exposure) = self.colour_at(other, dy, dx);
        Comparison {
            layout,
            colour,
            exposure,
            contrast,
        }
    }

    /// Index pairs of the overlapping cells when `other` is offset by (`dy`, `dx`): cell
    /// (y, x) of `self` against cell (y - dy, x - dx) of `other`.
    fn overlap(dy: isize, dx: isize) -> impl Iterator<Item = (usize, usize)> {
        let range = |d: isize| (d.max(0) as usize)..(EDGE as isize + d.min(0)) as usize;
        range(dy).flat_map(move |y| {
            range(dx).map(move |x| {
                let (yo, xo) = ((y as isize - dy) as usize, (x as isize - dx) as usize);
                (y * EDGE + x, yo * EDGE + xo)
            })
        })
    }

    /// (layout, contrast) at the given offset: see [`Comparison`].
    fn layout_at(&self, other: &Self, dy: isize, dx: isize) -> (f32, f32) {
        let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) =
            (0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
        for (i, j) in Self::overlap(dy, dx) {
            let (a, b) = (self.luma[i], other.luma[j]);
            n += 1.0;
            sa += a;
            sb += b;
            saa += a * a;
            sbb += b * b;
            sab += a * b;
        }
        let va = (saa - sa * sa / n).max(0.0);
        let vb = (sbb - sb * sb / n).max(0.0);
        let (stda, stdb) = ((va / n).sqrt(), (vb / n).sqrt());
        let contrast = (stda.max(FLAT_STD) / stdb.max(FLAT_STD)).ln().abs();
        let layout = match (stda < FLAT_STD, stdb < FLAT_STD) {
            (true, true) => 0.0,
            (true, false) | (false, true) => 1.0,
            (false, false) => 1.0 - (sab - sa * sb / n) / (va * vb).sqrt(),
        };
        (layout, contrast)
    }

    /// (colour, exposure) at the given offset: see [`Comparison`].
    fn colour_at(&self, other: &Self, dy: isize, dx: isize) -> (f32, f32) {
        let mut n = 0f32;
        let mut offset = [0f32; 3];
        for (i, j) in Self::overlap(dy, dx) {
            n += 1.0;
            for c in 0..3 {
                offset[c] += self.rgb[i][c] - other.rgb[j][c];
            }
        }
        let offset = offset.map(|v| v / n);
        let mut colour = 0f32;
        for (i, j) in Self::overlap(dy, dx) {
            for c in 0..3 {
                colour += (self.rgb[i][c] - other.rgb[j][c] - offset[c]).abs();
            }
        }
        let exposure = offset.iter().map(|v| v.abs()).sum::<f32>() / 3.0;
        (colour / (n * 3.0), exposure)
    }
}

/// How close two signatures must be to count as similar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimilarParams {
    pub max_layout: f32,
    pub max_colour: f32,
    pub max_exposure: f32,
    pub max_contrast: f32,
}

impl SimilarParams {
    /// Sensitivity 1-10; 5 is the default. Each step loosens every limit.
    pub fn from_sensitivity(sensitivity: u32) -> Self {
        // Calibrated on a real folder (1600 photos): at 5, very few pairs of photos shot hours
        // apart matched, while frames shot moments apart did, even when reframed slightly.
        let steps = sensitivity.clamp(1, 10) as i32 - 5;
        Self {
            max_layout: 0.18 * 1.12f32.powi(steps),
            max_colour: 0.04 * 1.07f32.powi(steps),
            max_exposure: 0.05 * 1.1f32.powi(steps),
            max_contrast: 0.25 * 1.15f32.powi(steps),
        }
    }

    /// How close a matching pair is (0 identical, 1 at a limit), or `None` if it doesn't match.
    pub fn closeness(&self, a: &Signature, b: &Signature) -> Option<f32> {
        if a.portrait != b.portrait {
            return None;
        }
        // Cheap rejection: cropping one cell off an edge moves the average colours only a
        // little, so whole-image averages this far apart can't be within the exposure limit.
        let mean_gap = (0..3).map(|c| (a.mean[c] - b.mean[c]).abs()).sum::<f32>() / 3.0;
        if mean_gap > self.max_exposure + 0.1 {
            return None;
        }
        let d = a.compare(b);
        let score = (d.layout / self.max_layout)
            .max(d.colour / self.max_colour)
            .max(d.exposure / self.max_exposure)
            .max(d.contrast / self.max_contrast);
        (score <= 1.0).then_some(score)
    }

    pub fn matches(&self, a: &Signature, b: &Signature) -> bool {
        self.closeness(a, b).is_some()
    }
}

/// Groups of two or more similar photos, as indices into `signatures` (which must be in
/// display order). Groups are ordered by their first member, and members within a group are in
/// display order. Similar N is `result[N - 1]`.
///
/// Matching pairs are merged closest first, and two groups merge only when at least half of
/// the pairs between them match (average linkage). Merging on any single match (single
/// linkage) chains look-alikes into huge groups: A~B, B~C, C~D ... until a ferry shot ends up
/// with a flock of birds.
pub fn group(signatures: &[Option<Signature>], params: &SimilarParams) -> Vec<Vec<usize>> {
    let n = signatures.len();
    // All matching pairs, closest first. O(n^2) comparisons, in parallel; the cheap average
    // colour check skips most of them.
    let mut pairs: Vec<(f32, usize, usize)> = (0..n)
        .into_par_iter()
        .flat_map_iter(|i| {
            let a = signatures[i].as_ref();
            signatures
                .iter()
                .enumerate()
                .skip(i + 1)
                .filter_map(move |(j, b)| Some((params.closeness(a?, b.as_ref()?)?, i, j)))
        })
        .collect();
    pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then((x.1, x.2).cmp(&(y.1, y.2))));
    let matching: HashSet<(usize, usize)> = pairs.iter().map(|&(_, i, j)| (i, j)).collect();
    merge(n, pairs.into_iter().map(|(_, i, j)| (i, j)), |i, j| {
        matching.contains(&(i.min(j), i.max(j)))
    })
}

/// Average-linkage merging of `n` items over candidate `pairs` (closest first).
fn merge(
    n: usize,
    pairs: impl Iterator<Item = (usize, usize)>,
    matches: impl Fn(usize, usize) -> bool,
) -> Vec<Vec<usize>> {
    // Each photo starts in its own group; `of[i]` is the group photo `i` is in.
    let mut members: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    let mut of: Vec<usize> = (0..n).collect();
    for (i, j) in pairs {
        let (a, b) = (of[i], of[j]);
        if a == b {
            continue;
        }
        let matching = members[a]
            .iter()
            .flat_map(|&x| members[b].iter().map(move |&y| (x, y)))
            .filter(|&(x, y)| matches(x, y))
            .count();
        if matching * 2 < members[a].len() * members[b].len() {
            continue;
        }
        let (keep, gone) = (a.min(b), a.max(b));
        let moved = std::mem::take(&mut members[gone]);
        for &x in &moved {
            of[x] = keep;
        }
        members[keep].extend(moved);
    }
    // A group's slot is its smallest member, so slot order is order of first member.
    members
        .into_iter()
        .filter(|g| g.len() >= 2)
        .map(|mut g| {
            g.sort_unstable();
            g
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    /// A horizon scene: sky above `horizon` (0-1 of the height), water below, and a dark
    /// "boat" at `boat_x`.
    fn scene(w: u32, h: u32, horizon: f32, boat_x: f32, sky: [u8; 3]) -> Option<Signature> {
        let img = RgbImage::from_fn(w, h, |x, y| {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            if (fx - boat_x).abs() < 0.08 && (fy - horizon - 0.15).abs() < 0.04 {
                Rgb([20, 20, 20])
            } else if fy < horizon {
                Rgb(sky)
            } else {
                Rgb([sky[0] / 2, sky[1] / 2, sky[2] / 2 + 30])
            }
        });
        Some(Signature::new(&DynamicImage::ImageRgb8(img)))
    }

    fn checker(w: u32, h: u32, cell: u32) -> Option<Signature> {
        let img = RgbImage::from_fn(w, h, |x, y| {
            let v = if (x / cell + y / cell).is_multiple_of(2) {
                40
            } else {
                200
            };
            Rgb([v, v, v])
        });
        Some(Signature::new(&DynamicImage::ImageRgb8(img)))
    }

    #[test]
    fn groups_across_the_whole_folder() {
        let grey = [170, 170, 175];
        let sigs = vec![
            scene(360, 240, 0.40, 0.30, grey),           // A
            checker(360, 240, 30),                       // B
            None,                                        // no signature: never grouped
            scene(360, 240, 0.40, 0.31, grey),           // A again, the boat moved slightly
            checker(360, 240, 30),                       // B again
            scene(240, 360, 0.40, 0.30, grey),           // portrait: never matches landscape
            scene(360, 240, 0.40, 0.30, [90, 110, 160]), // A's layout, other colours
        ];
        assert_eq!(
            group(&sigs, &SimilarParams::from_sensitivity(5)),
            vec![vec![0, 3], vec![1, 4]]
        );
    }

    #[test]
    fn layout_colour_and_exposure_all_count() {
        let grey = [170, 170, 175];
        let a = scene(360, 240, 0.40, 0.30, grey).unwrap();
        let same = a.compare(&a);
        assert!(same.layout.abs() < 1e-4 && same.colour < 1e-6 && same.exposure < 1e-6);
        let p = SimilarParams::from_sensitivity(5);

        // The boat moved a little: a match.
        assert!(p.matches(&a, &scene(360, 240, 0.40, 0.33, grey).unwrap()));
        // Reframed: the horizon moved by most of a cell. Lining the copies up finds it.
        let reframed = scene(360, 240, 0.45, 0.35, grey).unwrap();
        assert!(a.layout_at(&reframed, 0, 0).0 > a.compare(&reframed).layout);
        assert!(p.matches(&a, &reframed));
        // A different composition: no match.
        assert!(!p.matches(&a, &scene(360, 240, 0.70, 0.70, grey).unwrap()));
        // Same layout, but the whole frame is a different colour: no match.
        let blue = scene(360, 240, 0.40, 0.30, [90, 110, 160]).unwrap();
        let d = a.compare(&blue);
        assert!(d.layout < 0.05, "same layout: {d:?}");
        assert!(
            d.exposure > p.max_exposure,
            "different overall colour: {d:?}"
        );
        assert!(!p.matches(&a, &blue));
        // Slightly darker overall: the shift is measured as exposure, not as colour.
        let darker = scene(360, 240, 0.40, 0.30, [160, 160, 165]).unwrap();
        let d = a.compare(&darker);
        assert!(d.colour < 0.01 && d.exposure > 0.02, "{d:?}");
        assert!(p.matches(&a, &darker));
        // A faint version of the same scene: the pattern correlates, the contrast doesn't.
        let faint = scene(360, 240, 0.40, 0.30, [120, 120, 125]).unwrap();
        let d = a.compare(&faint);
        assert!(d.layout < 0.05 && d.contrast > 0.0, "{d:?}");
    }

    #[test]
    fn flat_images_match_only_flat_images_of_the_same_colour() {
        let flat = |c: [u8; 3]| {
            Signature::new(&DynamicImage::ImageRgb8(RgbImage::from_pixel(
                60,
                40,
                Rgb(c),
            )))
        };
        let grey = flat([128, 128, 128]);
        let p = SimilarParams::from_sensitivity(5);
        assert!(p.matches(&grey, &flat([129, 128, 128])));
        assert!(!p.matches(&grey, &flat([60, 90, 160])));
        let patterned = checker(60, 40, 10).unwrap();
        assert_eq!(grey.compare(&patterned).layout, 1.0);
        assert!(!SimilarParams::from_sensitivity(10).matches(&grey, &patterned));
    }

    #[test]
    fn groups_merge_only_when_most_pairs_match() {
        // A chain 0~1~2~3~4: each photo matches only its neighbours.
        let chain = |i: usize, j: usize| i.abs_diff(j) == 1;
        let pairs = || (0..4).map(|i| (i, i + 1));
        // {0,1} and 2 share one of two pairs: half, so they merge. {0,1,2} and 3 share one of
        // three: they don't, and 3 pairs up with 4 instead.
        assert_eq!(merge(5, pairs(), chain), vec![vec![0, 1, 2], vec![3, 4]]);
        // When everything matches everything, one group.
        assert_eq!(
            merge(4, pairs().take(3), |_, _| true),
            vec![vec![0, 1, 2, 3]]
        );
        // Groups are ordered by first member, members in order, whatever the merge order.
        assert_eq!(
            merge(4, [(2, 3), (0, 2), (1, 3)].into_iter(), |_, _| true),
            vec![vec![0, 1, 2, 3]]
        );
        assert_eq!(
            merge(4, [(1, 3), (0, 2)].into_iter(), |_, _| true),
            vec![vec![0, 2], vec![1, 3]]
        );
    }

    #[test]
    fn sensitivity_loosens_every_limit() {
        let low = SimilarParams::from_sensitivity(1);
        let mid = SimilarParams::from_sensitivity(5);
        let high = SimilarParams::from_sensitivity(10);
        assert!(low.max_layout < mid.max_layout && mid.max_layout < high.max_layout);
        assert!(low.max_colour < mid.max_colour && mid.max_colour < high.max_colour);
        assert!(low.max_exposure < mid.max_exposure && mid.max_exposure < high.max_exposure);
        assert!(low.max_contrast < mid.max_contrast && mid.max_contrast < high.max_contrast);
        assert_eq!(SimilarParams::from_sensitivity(0), low);
        assert_eq!(SimilarParams::from_sensitivity(99), high);
    }

    #[test]
    fn nothing_to_group() {
        let p = SimilarParams::from_sensitivity(5);
        assert!(group(&[], &p).is_empty());
        assert!(group(&[checker(100, 80, 10)], &p).is_empty());
        assert!(
            group(
                &[
                    checker(100, 80, 10),
                    scene(100, 80, 0.5, 0.5, [200, 200, 200])
                ],
                &p
            )
            .is_empty()
        );
    }
}
