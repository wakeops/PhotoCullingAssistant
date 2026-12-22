//! The photos picked out in the grid, for comparing.

use std::collections::BTreeSet;

use crate::library::Library;

/// Library indices of the selected photos. Kept when the tab changes, so photos from different
/// groups can be compared.
#[derive(Default)]
pub struct Selection(BTreeSet<usize>);

impl Selection {
    pub fn contains(&self, photo: usize) -> bool {
        self.0.contains(&photo)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn toggle(&mut self, photo: usize) {
        if !self.0.remove(&photo) {
            self.0.insert(photo);
        }
    }

    /// A Ctrl+click on `photo`. The first one also picks up the `current` photo, as if clicking
    /// that had selected it.
    pub fn add_click(&mut self, photo: usize, current: Option<usize>) {
        if self.0.is_empty() {
            self.0.extend(current.filter(|&c| c != photo));
        }
        self.toggle(photo);
    }

    /// Selects everything from `from` to `to` in the order the photos are `shown`.
    pub fn select_range(&mut self, shown: &[usize], from: usize, to: usize) {
        let position = |photo| shown.iter().position(|&p| p == photo);
        let Some(to) = position(to) else { return };
        let from = position(from).unwrap_or(to);
        self.0 = shown[from.min(to)..=from.max(to)].iter().copied().collect();
    }

    /// The selected photos that aren't hidden, in capture order.
    pub fn visible(&self, lib: &Library, hide_culled: bool) -> Vec<usize> {
        let hidden = |&p: &usize| hide_culled && lib.photos[p].culled;
        self.0.iter().copied().filter(|p| !hidden(p)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(s: &Selection) -> Vec<usize> {
        s.0.iter().copied().collect()
    }

    #[test]
    fn ctrl_click_starts_from_the_current_photo() {
        let mut s = Selection::default();
        s.add_click(4, Some(2));
        assert_eq!(items(&s), [2, 4]);
        s.add_click(2, Some(4));
        assert_eq!(items(&s), [4]);
        s.clear();
        s.add_click(3, Some(3));
        assert_eq!(items(&s), [3]);
    }

    #[test]
    fn ranges_follow_the_order_on_screen() {
        let shown = [5, 1, 3, 2];
        let mut s = Selection::default();
        s.select_range(&shown, 3, 5);
        assert_eq!(items(&s), [1, 3, 5]);
        s.select_range(&shown, 3, 2);
        assert_eq!(items(&s), [2, 3], "replaces the last range");
        s.select_range(&shown, 9, 1);
        assert_eq!(items(&s), [1], "the anchor isn't in this tab");
    }
}
