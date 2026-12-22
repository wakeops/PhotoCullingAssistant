//! The current photo, which keyboard shortcuts act on, and how it moves through a tab.

use super::grid::Section;
use super::keys::Move;

/// The current photo plus what the grid last looked like, which moving by rows depends on.
#[derive(Clone, Copy, Debug)]
pub struct Cursor {
    /// Index of the current photo in the library. It may not be in the tab being shown.
    pub photo: Option<usize>,
    /// The grid should scroll the current photo into view.
    pub reveal: bool,
    pub cols: usize,
    /// Whole rows that fit on screen.
    pub page_rows: usize,
    /// The first photo on screen: where the keyboard starts when there's no current photo.
    pub first_visible: Option<usize>,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            photo: None,
            reveal: false,
            cols: 1,
            page_rows: 1,
            first_visible: None,
        }
    }
}

/// Where a photo is in a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub section: usize,
    pub item: usize,
}

pub fn find(sections: &[Section], photo: usize) -> Option<Place> {
    sections.iter().enumerate().find_map(|(section, s)| {
        let item = s.items.iter().position(|&i| i == photo)?;
        Some(Place { section, item })
    })
}

impl Cursor {
    /// Makes `photo` current and scrolls the grid to it.
    pub fn go_to(&mut self, photo: usize) {
        self.photo = Some(photo);
        self.reveal = true;
    }

    /// The current photo, if the tab shows it.
    pub fn shown(&self, sections: &[Section]) -> Option<usize> {
        self.photo.filter(|&p| find(sections, p).is_some())
    }

    /// The photo to go to for `step`: the current one when there's nowhere further to go, or
    /// `None` only when the tab is empty.
    pub fn target(&self, sections: &[Section], step: Move) -> Option<usize> {
        let first = sections.iter().find_map(|s| s.items.first().copied())?;
        let last = sections
            .iter()
            .rev()
            .find_map(|s| s.items.last().copied())?;
        match step {
            Move::First => return Some(first),
            Move::Last => return Some(last),
            _ => {}
        }
        let Some(photo) = self.photo else {
            let start = self.first_visible.filter(|&p| find(sections, p).is_some());
            return Some(start.unwrap_or(first));
        };
        let Some(at) = find(sections, photo) else {
            // It's hidden or not in this tab: go to its nearest neighbour in capture order.
            let all = sections.iter().flat_map(|s| s.items.iter().copied());
            return Some(match step {
                Move::Previous | Move::Up | Move::PageUp => {
                    all.filter(|&i| i < photo).max().unwrap_or(first)
                }
                _ => all.filter(|&i| i > photo).min().unwrap_or(last),
            });
        };
        let grouped = sections[at.section].title.is_some();
        Some(match step {
            Move::Previous => before(sections, at).unwrap_or(photo),
            Move::Next => after(sections, at).unwrap_or(photo),
            Move::Up => self.row_up(sections, at),
            Move::Down => self.row_down(sections, at),
            Move::PageUp if grouped => sections[at.section.saturating_sub(1)].items[0],
            Move::PageDown if grouped => sections.get(at.section + 1).map_or(photo, |s| s.items[0]),
            Move::PageUp => {
                let rows = self.page_rows.min(at.item / self.cols);
                sections[at.section].items[at.item - rows * self.cols]
            }
            Move::PageDown => {
                let items = &sections[at.section].items;
                items[(at.item + self.page_rows * self.cols).min(items.len() - 1)]
            }
            Move::First | Move::Last => unreachable!("handled above"),
        })
    }

    /// Where to go after culling the current photo. `None` when culling hides it and nothing
    /// else is left in the tab.
    pub fn after_cull(&self, sections: &[Section], hides: bool) -> Option<usize> {
        let next = self.target(sections, Move::Next);
        if !hides || next != self.photo {
            return next;
        }
        self.target(sections, Move::Previous)
            .filter(|&p| Some(p) != self.photo)
    }

    fn row_up(&self, sections: &[Section], at: Place) -> usize {
        if at.item >= self.cols {
            return sections[at.section].items[at.item - self.cols];
        }
        match at.section.checked_sub(1) {
            None => sections[at.section].items[at.item],
            Some(above) => {
                // Same column in the last row of the group above.
                let items = &sections[above].items;
                let last_row = (items.len() - 1) / self.cols * self.cols;
                items[(last_row + at.item).min(items.len() - 1)]
            }
        }
    }

    fn row_down(&self, sections: &[Section], at: Place) -> usize {
        let items = &sections[at.section].items;
        let last = items.len() - 1;
        if at.item / self.cols < last / self.cols {
            return items[(at.item + self.cols).min(last)];
        }
        sections.get(at.section + 1).map_or(items[at.item], |s| {
            s.items[(at.item % self.cols).min(s.items.len() - 1)]
        })
    }
}

/// The photo before `at`, going on into the previous group.
pub fn before(sections: &[Section], at: Place) -> Option<usize> {
    match at.item.checked_sub(1) {
        Some(item) => Some(sections[at.section].items[item]),
        None => sections[..at.section].last()?.items.last().copied(),
    }
}

/// The photo after `at`, going on into the next group.
pub fn after(sections: &[Section], at: Place) -> Option<usize> {
    sections[at.section]
        .items
        .get(at.item + 1)
        .or_else(|| sections.get(at.section + 1)?.items.first())
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(items: &[&[usize]]) -> Vec<Section> {
        items
            .iter()
            .map(|i| Section {
                title: Some("Burst".into()),
                items: i.to_vec(),
            })
            .collect()
    }

    fn all(count: usize) -> Vec<Section> {
        vec![Section {
            title: None,
            items: (0..count).collect(),
        }]
    }

    fn at(photo: usize) -> Cursor {
        Cursor {
            photo: Some(photo),
            cols: 3,
            page_rows: 2,
            ..Cursor::default()
        }
    }

    #[test]
    fn steps_cross_groups_and_stop_at_the_ends() {
        let s = groups(&[&[2, 0, 1], &[5, 6]]);
        assert_eq!(at(1).target(&s, Move::Next), Some(5));
        assert_eq!(at(5).target(&s, Move::Previous), Some(1));
        assert_eq!(at(2).target(&s, Move::Previous), Some(2));
        assert_eq!(at(6).target(&s, Move::Next), Some(6));
        assert_eq!(at(6).target(&s, Move::First), Some(2));
        assert_eq!(at(2).target(&s, Move::Last), Some(6));
        assert_eq!(at(0).target(&s, Move::PageDown), Some(5));
        assert_eq!(at(6).target(&s, Move::PageDown), Some(6));
        assert_eq!(at(6).target(&s, Move::PageUp), Some(2));
    }

    #[test]
    fn rows_keep_the_column_where_they_can() {
        // Rows: 0 1 2 / 3 4, then 5 6 7 / 8.
        let s = groups(&[&[0, 1, 2, 3, 4], &[5, 6, 7, 8]]);
        assert_eq!(at(1).target(&s, Move::Down), Some(4));
        assert_eq!(at(2).target(&s, Move::Down), Some(4), "short last row");
        assert_eq!(at(4).target(&s, Move::Down), Some(6));
        assert_eq!(at(8).target(&s, Move::Down), Some(8));
        assert_eq!(at(6).target(&s, Move::Up), Some(4));
        assert_eq!(at(7).target(&s, Move::Up), Some(4));
        assert_eq!(at(1).target(&s, Move::Up), Some(1));
    }

    #[test]
    fn pages_in_the_all_tab() {
        let s = all(20);
        assert_eq!(at(1).target(&s, Move::PageDown), Some(7));
        assert_eq!(at(18).target(&s, Move::PageDown), Some(19));
        assert_eq!(at(7).target(&s, Move::PageUp), Some(1));
        assert_eq!(at(4).target(&s, Move::PageUp), Some(1));
    }

    #[test]
    fn starts_on_screen_and_recovers_from_a_hidden_photo() {
        let mut c = Cursor {
            first_visible: Some(4),
            ..Cursor::default()
        };
        assert_eq!(c.target(&all(9), Move::Next), Some(4));
        assert_eq!(c.target(&all(3), Move::Next), Some(0));
        assert_eq!(c.target(&all(0), Move::Next), None);
        c.photo = Some(5);
        let s = groups(&[&[1, 2], &[7, 8]]);
        assert_eq!(c.shown(&s), None);
        assert_eq!(c.target(&s, Move::Next), Some(7));
        assert_eq!(c.target(&s, Move::Previous), Some(2));
    }

    #[test]
    fn culling_advances() {
        let s = all(3);
        assert_eq!(at(0).after_cull(&s, false), Some(1));
        assert_eq!(at(2).after_cull(&s, false), Some(2));
        assert_eq!(at(2).after_cull(&s, true), Some(1));
        assert_eq!(at(0).after_cull(&all(1), true), None);
    }
}
