//! The scrolling thumbnail grid for each tab, drawing only the tiles in view.

use eframe::egui::{self, RichText, Ui, pos2};

use serde::{Deserialize, Serialize};

use super::ViewOptions;
use super::layout::Grid;
use super::textures::Textures;
use super::tile::{cell_size, tile_ui};
use super::widgets::section_header;
use crate::library::{Library, Photo};
use crate::quality::Aspect;

const GAP: f32 = 18.0;
const MARGIN: f32 = 16.0;
const SECTION_HEADER: f32 = 34.0;
const SECTION_GAP: f32 = 22.0;

/// Which photos the grid shows and how they're grouped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    All,
    Bursts,
    Similar,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::All, Tab::Bursts, Tab::Similar];

    pub fn label(self) -> &'static str {
        match self {
            Tab::All => "All",
            Tab::Bursts => "Bursts",
            Tab::Similar => "Similar",
        }
    }

    /// Whether the tab shows groups, which can be sorted.
    pub fn is_grouped(self) -> bool {
        self != Tab::All
    }

    /// How many photos (All) or groups (Bursts, Similar) the tab has.
    pub fn count(self, lib: &Library) -> usize {
        match self {
            Tab::All => lib.photos.len(),
            Tab::Bursts => lib.bursts.len(),
            Tab::Similar => lib.similar.len(),
        }
    }
}

/// How photos are ordered within each burst or similar group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupSort {
    #[default]
    CaptureOrder,
    QualityScore,
    Aspect(Aspect),
}

impl GroupSort {
    pub fn label(self) -> &'static str {
        match self {
            GroupSort::CaptureOrder => "Capture order",
            GroupSort::QualityScore => "Quality score",
            GroupSort::Aspect(a) => a.label(),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            GroupSort::CaptureOrder => "In the order the photos were taken",
            GroupSort::QualityScore => "Highest quality score first (see Settings)",
            GroupSort::Aspect(a) => a.description(),
        }
    }

    /// Higher sorts first; `None` (no key, e.g. an unreadable photo) sorts last.
    fn key(self, photo: &Photo) -> Option<f32> {
        let quality = photo.quality.as_ref()?;
        match self {
            GroupSort::CaptureOrder => None,
            GroupSort::QualityScore => quality.score,
            GroupSort::Aspect(a) => Some(quality.aspect(a)),
        }
    }

    /// Sorts photo indices best first. Stable, so ties keep capture order.
    fn apply(self, photos: &[Photo], items: &mut [usize]) {
        if self == GroupSort::CaptureOrder {
            return;
        }
        items.sort_by(
            |&a, &b| match (self.key(&photos[a]), self.key(&photos[b])) {
                (Some(x), Some(y)) => y.total_cmp(&x),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            },
        );
    }
}

/// One titled block of the grid (or the whole grid, untitled, in "All").
struct Section {
    title: Option<String>,
    items: Vec<usize>,
}

/// The tab's photos, grouped and with each group sorted, with hidden ones left out and
/// emptied groups dropped.
fn sections(lib: &Library, tab: Tab, view: &ViewOptions, sort: GroupSort) -> Vec<Section> {
    let shown = |i: &usize| !(view.hide_culled && lib.photos[*i].culled);
    let titled = |kind: &str, n: usize, mut items: Vec<usize>| {
        sort.apply(&lib.photos, &mut items);
        Section {
            title: Some(format!("{kind} {}", n + 1)),
            items,
        }
    };
    let sections: Vec<Section> = match tab {
        Tab::All => {
            return vec![Section {
                title: None,
                items: (0..lib.photos.len()).filter(shown).collect(),
            }];
        }
        Tab::Bursts => lib
            .bursts
            .iter()
            .enumerate()
            .map(|(n, r)| titled("Burst", n, r.clone().filter(shown).collect()))
            .collect(),
        Tab::Similar => lib
            .similar
            .iter()
            .enumerate()
            .map(|(n, g)| titled("Similar", n, g.iter().copied().filter(shown).collect()))
            .collect(),
    };
    sections
        .into_iter()
        .filter(|s| !s.items.is_empty())
        .collect()
}

/// Why nothing is shown, if nothing is.
fn empty_message(lib: &Library, tab: Tab, sections: &[Section]) -> Option<&'static str> {
    if lib.photos.is_empty() {
        Some("No supported photos in this folder.")
    } else if sections.iter().all(|s| s.items.is_empty()) {
        Some(match tab {
            Tab::Bursts if lib.bursts.is_empty() => "No bursts in this folder.",
            Tab::Similar if lib.similar.is_empty() => "No similar photos in this folder.",
            _ => "Every photo here is culled and hidden.",
        })
    } else {
        None
    }
}

/// Draws the grid in the central panel. Returns the photos whose cull button was clicked.
pub fn grid_ui(
    ui: &mut Ui,
    lib: &Library,
    textures: &mut Textures,
    tab: Tab,
    view: &ViewOptions,
    sort: GroupSort,
    thumb_width: f32,
) -> Vec<usize> {
    let sections = sections(lib, tab, view, sort);
    let cell = cell_size(thumb_width, view);
    let mut toggled = Vec::new();
    let mut visible = Vec::new();
    egui::CentralPanel::default().show(ui, |ui| {
        if let Some(msg) = empty_message(lib, tab, &sections) {
            ui.centered_and_justified(|ui| ui.label(RichText::new(msg).weak()));
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt(tab)
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let content = ui.max_rect();
                let fit = Grid::fit(content.min, ui.available_width(), cell, GAP, MARGIN);
                let top = content.min.y + viewport.min.y;
                let bottom = content.min.y + viewport.max.y;

                // Sections go one under another: header, then its own grid.
                let mut y = fit.origin.y;
                for section in &sections {
                    let header_top = y;
                    if section.title.is_some() {
                        y += SECTION_HEADER;
                    }
                    let grid = Grid {
                        origin: pos2(fit.origin.x, y),
                        ..fit
                    };
                    let count = section.items.len();
                    let height = grid.height(count);
                    y += height + SECTION_GAP;
                    if header_top > bottom || grid.origin.y + height < top {
                        continue;
                    }
                    if let Some(title) = &section.title {
                        let at = pos2(grid.origin.x, header_top);
                        section_header(ui, at, SECTION_HEADER, title, count);
                    }
                    for pos in grid.visible(count, top, bottom) {
                        let index = section.items[pos];
                        let photo = &lib.photos[index];
                        visible.push(index);
                        let thumb = textures.get(&photo.name);
                        if tile_ui(ui, grid.cell_rect(pos), photo, thumb, view, tab) {
                            toggled.push(index);
                        }
                    }
                }
                ui.set_min_height(y - content.min.y - SECTION_GAP + MARGIN);
            });
    });
    textures.load(ui.ctx(), lib, &visible);
    toggled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Photo;
    use crate::sidecar::Sidecar;

    fn library(culled: &[bool]) -> Library {
        let photos = culled
            .iter()
            .enumerate()
            .map(|(i, &culled)| Photo {
                name: format!("{i}.jpg"),
                culled,
                ..Photo::default()
            })
            .collect();
        Library {
            folder: Default::default(),
            sidecar: Sidecar::default(),
            photos,
            bursts: vec![0..2, 2..4],
            similar: vec![vec![0, 3]],
        }
    }

    #[test]
    fn sections_follow_the_tab_and_hide_culled() {
        let lib = library(&[false, false, true, true]);
        let mut view = ViewOptions::default();
        let all = sections(&lib, Tab::All, &view, GroupSort::CaptureOrder);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].items, vec![0, 1, 2, 3]);
        assert!(all[0].title.is_none());

        view.hide_culled = true;
        let bursts = sections(&lib, Tab::Bursts, &view, GroupSort::CaptureOrder);
        assert_eq!(bursts.len(), 1, "the all-culled burst is dropped");
        assert_eq!(bursts[0].title.as_deref(), Some("Burst 1"));
        let similar = sections(&lib, Tab::Similar, &view, GroupSort::CaptureOrder);
        assert_eq!(similar[0].items, vec![0]);
        assert_eq!(similar[0].title.as_deref(), Some("Similar 1"));
    }

    #[test]
    fn empty_messages() {
        let mut lib = library(&[true, true]);
        lib.bursts.clear();
        lib.similar.clear();
        let view = ViewOptions {
            hide_culled: true,
            ..Default::default()
        };
        let msg = |tab| empty_message(&lib, tab, &sections(&lib, tab, &view, GroupSort::default()));
        assert_eq!(
            msg(Tab::All),
            Some("Every photo here is culled and hidden.")
        );
        assert_eq!(msg(Tab::Bursts), Some("No bursts in this folder."));
        assert_eq!(msg(Tab::Similar), Some("No similar photos in this folder."));
    }

    #[test]
    fn groups_sort_best_first_and_unscored_last() {
        use crate::quality::Quality;
        let mut lib = library(&[false; 4]);
        let q = crate::settings::QualitySettings::default();
        let s = crate::quality::ScoreSettings::default();
        let sharpness = [Some(40.0), Some(900.0), None, Some(300.0)];
        for (p, sharp) in lib.photos.iter_mut().zip(sharpness) {
            p.quality = sharp.map(|sharpness| {
                let m = crate::analysis::Metrics {
                    sharpness,
                    mean_luma: 125.0,
                    luma_std: 50.0,
                    ..Default::default()
                };
                Quality::new(&m, &q, &s)
            });
        }
        lib.bursts = std::iter::once(0..4).collect();
        let view = ViewOptions::default();
        let order = |sort| sections(&lib, Tab::Bursts, &view, sort)[0].items.clone();
        assert_eq!(order(GroupSort::CaptureOrder), vec![0, 1, 2, 3]);
        assert_eq!(
            order(GroupSort::Aspect(Aspect::Sharpness)),
            vec![1, 3, 0, 2]
        );
        assert_eq!(order(GroupSort::QualityScore), vec![1, 3, 0, 2]);
        // Every photo has perfect highlights: a tie keeps capture order, unscored last.
        assert_eq!(
            order(GroupSort::Aspect(Aspect::Highlights)),
            vec![0, 1, 3, 2]
        );
        // The All tab is never sorted.
        let all = sections(&lib, Tab::All, &view, GroupSort::QualityScore);
        assert_eq!(all[0].items, vec![0, 1, 2, 3]);
    }
}
