//! Grouping consecutive, similar photos into bursts.

use std::ops::Range;

use crate::analysis::hamming;

/// What grouping needs to know about a photo.
#[derive(Clone, Copy, Debug, Default)]
pub struct BurstKey {
    /// Capture time in seconds, from EXIF.
    pub time: Option<f64>,
    pub dhash: Option<u64>,
}

/// Frames this close together are compared leniently: subjects move between frames of a burst.
pub const TIGHT_GAP_SECS: f64 = 1.0;
pub const TIGHT_MAX_DISTANCE: u32 = 24;
/// Frames up to this far apart still count when they look nearly the same.
pub const LOOSE_GAP_SECS: f64 = 3.0;
pub const LOOSE_MAX_DISTANCE: u32 = 14;
/// Without capture times only near-identical neighbours are grouped.
pub const UNTIMED_MAX_DISTANCE: u32 = 10;

/// Whether two photos adjacent in capture order belong to the same burst.
pub fn linked(a: &BurstKey, b: &BurstKey) -> bool {
    let (Some(ha), Some(hb)) = (a.dhash, b.dhash) else {
        return false;
    };
    let distance = hamming(ha, hb);
    match (a.time, b.time) {
        (Some(ta), Some(tb)) => {
            let gap = (tb - ta).abs();
            (gap <= TIGHT_GAP_SECS && distance <= TIGHT_MAX_DISTANCE)
                || (gap <= LOOSE_GAP_SECS && distance <= LOOSE_MAX_DISTANCE)
        }
        _ => distance <= UNTIMED_MAX_DISTANCE,
    }
}

/// Index ranges (into `keys`, which must be in display order) of bursts of two or more photos.
/// Burst N is `result[N - 1]`.
pub fn group(keys: &[BurstKey]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..=keys.len() {
        let continues = i < keys.len() && linked(&keys[i - 1], &keys[i]);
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
        assert_eq!(group(&keys), vec![0..3, 4..6]);
    }

    #[test]
    fn untimed_photos_need_near_identical_hashes() {
        let keys = vec![
            k(None, 0),
            k(None, 0b1111),
            k(None, u64::MAX),
            k(None, u64::MAX),
        ];
        assert_eq!(group(&keys), vec![0..2, 2..4]);
        let missing = BurstKey {
            time: None,
            dhash: None,
        };
        assert!(group(&[missing, missing]).is_empty());
    }

    #[test]
    fn empty_and_single() {
        assert!(group(&[]).is_empty());
        assert!(group(&[k(None, 0)]).is_empty());
    }
}
