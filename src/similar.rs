//! Grouping visually similar photos anywhere in the folder, not just neighbours in time.

use crate::analysis::hamming;

/// Groups of two or more similar photos (hashes at most `max_distance` bits apart), as indices into `hashes` (which must be in display
/// order). Similarity is transitive (single linkage): A~B and B~C puts all three together.
/// Groups are ordered by their first member, and members within a group are in display order.
/// Similar N is `result[N - 1]`.
pub fn group(hashes: &[Option<u64>], max_distance: u32) -> Vec<Vec<usize>> {
    let n = hashes.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    // O(n²) popcounts: ~12M comparisons for 5000 photos, a few milliseconds.
    for i in 0..n {
        let Some(a) = hashes[i] else { continue };
        for (j, b) in hashes.iter().enumerate().skip(i + 1) {
            let Some(b) = *b else { continue };
            if hamming(a, b) <= max_distance {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                if ri != rj {
                    // Keep the smaller index as root so roots are each group's first member.
                    parent[ri.max(rj)] = ri.min(rj);
                }
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut slot = vec![usize::MAX; n];
    for i in 0..n {
        let root = find(&mut parent, i);
        if slot[root] == usize::MAX {
            slot[root] = groups.len();
            groups.push(Vec::new());
        }
        groups[slot[root]].push(i);
    }
    groups.retain(|g| g.len() >= 2);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_across_the_whole_folder() {
        let hashes = vec![
            Some(0),                     // A
            Some(u64::MAX),              // B
            None,                        // no hash: never grouped
            Some(0b1111),                // A again, far from the first in time
            Some(u64::MAX >> 3),         // B again
            Some(0xFFFF_0000_0000_0000), // alone
        ];
        assert_eq!(group(&hashes, 10), vec![vec![0, 3], vec![1, 4]]);
    }

    #[test]
    fn similarity_is_transitive() {
        // 0 and 2 are 16 bits apart, but both are within 8 of 1.
        let hashes = vec![Some(0), Some(0xFF), Some(0xFFFF)];
        assert_eq!(group(&hashes, 10), vec![vec![0, 1, 2]]);
        // Stricter: nothing is within 7 bits of anything else.
        assert!(group(&hashes, 7).is_empty());
    }

    #[test]
    fn nothing_to_group() {
        assert!(group(&[], 10).is_empty());
        assert!(group(&[Some(0)], 10).is_empty());
        assert!(group(&[Some(0), Some(u64::MAX)], 10).is_empty());
    }
}
