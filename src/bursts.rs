//! Grouping consecutive, similar photos into bursts.

use std::ops::Range;

use crate::analysis::hamming;
use crate::settings::BurstSettings;

/// What grouping needs to know about a photo.
#[derive(Clone, Copy, Debug, Default)]
pub struct BurstKey {
    /// Capture time in seconds, from EXIF.
    pub time: Option<f64>,
    pub dhash: Option<u64>,
    /// Whether the photo is taller than wide, as displayed. `None` when the size is unknown.
    pub portrait: Option<bool>,
}

/// Parameters for joining neighbours into bursts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BurstParams {
    /// Frames this close together are compared leniently: subjects move between frames.
    pub gap_secs: f64,
    pub max_distance: u32,
    /// Frames up to this far apart still count when they look nearly the same.
    pub extended_gap_secs: f64,
    pub extended_max_distance: u32,
    /// Frames up to this far apart join regardless of their hashes when the camera was turned
    /// between landscape and portrait: the hash of a rotated frame can't match.
    pub flip_gap_secs: f64,
    /// Without capture times only near-identical neighbours are grouped.
    pub untimed_max_distance: u32,
}

/// Hash distance (bits) within which neighbours without capture times form a burst.
pub const UNTIMED_MAX_DISTANCE: u32 = 10;

impl BurstParams {
    pub fn new(bursts: &BurstSettings) -> Self {
        Self {
            gap_secs: bursts.max_gap_secs,
            max_distance: bursts.tolerance,
            extended_gap_secs: bursts.extended_gap_secs(),
            extended_max_distance: bursts.extended_tolerance(),
            flip_gap_secs: bursts.flip_gap_secs(),
            untimed_max_distance: UNTIMED_MAX_DISTANCE,
        }
    }
}

impl Default for BurstParams {
    fn default() -> Self {
        Self::new(&BurstSettings::default())
    }
}

/// Whether two photos adjacent in capture order belong to the same burst.
pub fn linked(a: &BurstKey, b: &BurstKey, p: &BurstParams) -> bool {
    let (Some(ha), Some(hb)) = (a.dhash, b.dhash) else {
        return false;
    };
    let distance = hamming(ha, hb);
    match (a.time, b.time) {
        (Some(ta), Some(tb)) => {
            let gap = (tb - ta).abs();
            let flipped = matches!((a.portrait, b.portrait), (Some(x), Some(y)) if x != y);
            if flipped {
                return gap <= p.flip_gap_secs;
            }
            (gap <= p.gap_secs && distance <= p.max_distance)
                || (gap <= p.extended_gap_secs && distance <= p.extended_max_distance)
        }
        _ => distance <= p.untimed_max_distance,
    }
}

/// Index ranges (into `keys`, which must be in display order) of bursts of two or more photos.
/// Burst N is `result[N - 1]`.
pub fn group(keys: &[BurstKey], params: &BurstParams) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..=keys.len() {
        let continues = i < keys.len() && linked(&keys[i - 1], &keys[i], params);
        if !continues {
            if i - start >= 2 {
                out.push(start..i);
            }
            start = i;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(time: Option<f64>, dhash: u64) -> BurstKey {
        BurstKey {
            time,
            dhash: Some(dhash),
            portrait: Some(false),
        }
    }

    fn tall(time: Option<f64>, dhash: u64) -> BurstKey {
        BurstKey {
            portrait: Some(true),
            ..k(time, dhash)
        }
    }

    #[test]
    fn groups_fast_similar_frames() {
        let keys = vec![
            k(Some(0.0), 0),
            k(Some(0.1), 0b111),           // burst 1
            k(Some(0.2), 0b1111_1111),     // still within the tight distance
            k(Some(10.0), u64::MAX),       // new scene, long after
            k(Some(20.0), 0),              // burst 2 ...
            k(Some(21.5), 0b11),           // ... loose gap, but near-identical
            k(Some(22.0), u64::MAX >> 32), // too different, even 0.5 s later
        ];
        assert_eq!(group(&keys, &BurstParams::default()), vec![0..3, 4..6]);
    }

    #[test]
    fn untimed_photos_need_near_identical_hashes() {
        let keys = vec![
            k(None, 0),
            k(None, 0b1111),
            k(None, u64::MAX),
            k(None, u64::MAX),
        ];
        assert_eq!(group(&keys, &BurstParams::default()), vec![0..2, 2..4]);
        let missing = BurstKey {
            time: None,
            dhash: None,
            portrait: None,
        };
        assert!(group(&[missing, missing], &BurstParams::default()).is_empty());
    }

    #[test]
    fn settings_change_grouping() {
        let keys = vec![k(Some(0.0), 0), k(Some(2.0), 0b1111), k(Some(9.0), 0b11)];
        // Default: 2 s is within the extended gap (3 s) and near-identical; 7 s is not.
        assert_eq!(group(&keys, &BurstParams::default()), vec![0..2]);
        let wide = BurstParams::new(&BurstSettings {
            max_gap_secs: 3.0,
            tolerance: 24,
        });
        assert_eq!(group(&keys, &wide), vec![0..3]);
        let strict = BurstParams::new(&BurstSettings {
            max_gap_secs: 0.5,
            tolerance: 2,
        });
        assert!(group(&keys, &strict).is_empty());
    }

    #[test]
    fn links_across_orientation_flips_by_time_alone() {
        let keys = vec![
            k(Some(0.0), 0),
            k(Some(0.5), 0b1),
            tall(Some(4.4), u64::MAX), // turned to portrait 3.9 s later: hash can't match
            tall(Some(5.0), u64::MAX),
            k(Some(11.0), u64::MAX), // turned back, but 6 s later
            k(Some(11.5), u64::MAX),
        ];
        assert_eq!(group(&keys, &BurstParams::default()), vec![0..4, 4..6]);
        // Without capture times a flip gets no leniency: only the hashes count.
        let untimed = vec![k(None, 0), tall(None, u64::MAX)];
        assert!(group(&untimed, &BurstParams::default()).is_empty());
        // Unknown orientation falls back to the hash rules.
        let unknown = BurstKey {
            portrait: None,
            ..k(Some(1.0), u64::MAX)
        };
        assert!(group(&[k(Some(0.0), 0), unknown], &BurstParams::default()).is_empty());
    }

    #[test]
    fn empty_and_single() {
        assert!(group(&[], &BurstParams::default()).is_empty());
        assert!(group(&[k(None, 0)], &BurstParams::default()).is_empty());
    }
}
