//! The Settings dialog: a tree of pages on the left, the selected page's controls on the right.

use eframe::egui::{
    self, Align, CollapsingHeader, Id, Layout, Modal, RichText, ScrollArea, Slider, Ui, vec2,
};

use crate::analysis::Issue;
use crate::settings::{BurstSettings, QualitySettings, Settings, SimilarSettings};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Sharpness,
    Exposure,
    Contrast,
    Bursts,
    Similar,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Sharpness => "Sharpness",
            Page::Exposure => "Exposure",
            Page::Contrast => "Contrast",
            Page::Bursts => "Bursts",
            Page::Similar => "Similar photos",
        }
    }
}

/// What the current settings produce for the open folder, shown next to the controls so the
/// effect of a slider is visible while dragging it.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub photos: usize,
    pub issue_counts: Vec<(Issue, usize)>,
    pub bursts: usize,
    pub burst_photos: usize,
    pub similar: usize,
    pub similar_photos: usize,
}

impl Stats {
    fn count(&self, issue: Issue) -> usize {
        self.issue_counts
            .iter()
            .find(|(i, _)| *i == issue)
            .map_or(0, |(_, n)| *n)
    }
}

#[derive(Default)]
pub struct SettingsDialog {
    pub open: bool,
    page: Page,
}

const TREE_WIDTH: f32 = 180.0;
const CONTENT_WIDTH: f32 = 470.0;
const BODY_HEIGHT: f32 = 380.0;

impl SettingsDialog {
    /// Shows the dialog if it's open. Changes are written to `settings` immediately.
    pub fn show(&mut self, ctx: &egui::Context, settings: &mut Settings, stats: Option<&Stats>) {
        if !self.open {
            return;
        }
        let mut done = false;
        let response = Modal::new(Id::unique("settings_modal")).show(ctx, |ui| {
            ui.set_width(TREE_WIDTH + CONTENT_WIDTH + 24.0);
            ui.heading("Settings");
            ui.separator();
            ui.horizontal_top(|ui| {
                let left = Layout::top_down_justified(Align::Min);
                ui.allocate_ui_with_layout(vec2(TREE_WIDTH, BODY_HEIGHT), left, |ui| {
                    ui.set_min_size(vec2(TREE_WIDTH, BODY_HEIGHT));
                    self.tree_ui(ui);
                });
                ui.add_sized(
                    vec2(8.0, BODY_HEIGHT),
                    egui::Separator::default().vertical(),
                );
                let right = Layout::top_down(Align::Min);
                ui.allocate_ui_with_layout(vec2(CONTENT_WIDTH, BODY_HEIGHT), right, |ui| {
                    ui.set_min_size(vec2(CONTENT_WIDTH, BODY_HEIGHT));
                    ScrollArea::vertical()
                        .id_salt("settings_page")
                        .max_height(BODY_HEIGHT)
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.page_ui(ui, settings, stats));
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button("Restore defaults")
                    .on_hover_text(format!("Reset the {} settings", self.page.title()))
                    .clicked()
                {
                    restore_page(self.page, settings);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Done").clicked() {
                        done = true;
                    }
                    ui.label(RichText::new("Changes apply immediately.").weak());
                });
            });
        });
        if done || response.should_close() {
            self.open = false;
        }
    }

    fn tree_ui(&mut self, ui: &mut Ui) {
        CollapsingHeader::new("Quality tags")
            .default_open(true)
            .show(ui, |ui| {
                for page in [Page::Sharpness, Page::Exposure, Page::Contrast] {
                    tree_item(ui, &mut self.page, page);
                }
            });
        CollapsingHeader::new("Grouping")
            .default_open(true)
            .show(ui, |ui| {
                for page in [Page::Bursts, Page::Similar] {
                    tree_item(ui, &mut self.page, page);
                }
            });
    }

    fn page_ui(&mut self, ui: &mut Ui, settings: &mut Settings, stats: Option<&Stats>) {
        ui.spacing_mut().slider_width = 220.0;
        ui.label(RichText::new(self.page.title()).size(18.0).strong());
        ui.add_space(6.0);
        let q = &mut settings.quality;
        let count = |issue| stats.map(|s| (s.count(issue), s.photos));
        match self.page {
            Page::Sharpness => {
                rule(
                    ui,
                    &mut q.blurry,
                    "Blurry",
                    count(Issue::Blurry),
                    "Flags photos whose sharpest areas still have little fine detail. Only the \
                     sharpest parts of the frame count, so a sharp subject on a soft background \
                     passes. Typical sharp photos score 500-4000.",
                    |ui| {
                        ui.add(
                            Slider::new(&mut q.blur_sharpness, 20.0..=1000.0)
                                .logarithmic(true)
                                .fixed_decimals(0)
                                .text("sharpness below"),
                        )
                    },
                );
            }
            Page::Exposure => {
                rule(
                    ui,
                    &mut q.blown_highlights,
                    "Blown highlights",
                    count(Issue::BlownHighlights),
                    "Flags photos with too much pure white, where highlight detail is lost.",
                    |ui| {
                        ui.add(
                            Slider::new(&mut q.highlight_clip_pct, 0.1..=25.0)
                                .logarithmic(true)
                                .fixed_decimals(1)
                                .suffix("%")
                                .text("of pixels clipped"),
                        )
                    },
                );
                rule(
                    ui,
                    &mut q.crushed_shadows,
                    "Crushed shadows",
                    count(Issue::CrushedShadows),
                    "Flags photos with too much pure black, where shadow detail is lost.",
                    |ui| {
                        ui.add(
                            Slider::new(&mut q.shadow_clip_pct, 0.1..=25.0)
                                .logarithmic(true)
                                .fixed_decimals(1)
                                .suffix("%")
                                .text("of pixels crushed"),
                        )
                    },
                );
                rule(
                    ui,
                    &mut q.underexposed,
                    "Underexposed",
                    count(Issue::Underexposed),
                    "Flags photos whose average brightness (0-255) is too low.",
                    |ui| {
                        ui.add(
                            Slider::new(&mut q.underexposed_mean, 5.0..=128.0)
                                .fixed_decimals(0)
                                .text("mean brightness below"),
                        )
                    },
                );
                rule(
                    ui,
                    &mut q.overexposed,
                    "Overexposed",
                    count(Issue::Overexposed),
                    "Flags photos whose average brightness (0-255) is too high.",
                    |ui| {
                        ui.add(
                            Slider::new(&mut q.overexposed_mean, 128.0..=250.0)
                                .fixed_decimals(0)
                                .text("mean brightness above"),
                        )
                    },
                );
            }
            Page::Contrast => {
                rule(
                    ui,
                    &mut q.low_contrast,
                    "Low contrast",
                    count(Issue::LowContrast),
                    "Flags flat, hazy photos: the spread of brightness (standard deviation, 0-128) \
                     is small.",
                    |ui| {
                        ui.add(
                            Slider::new(&mut q.low_contrast_std, 2.0..=60.0)
                                .fixed_decimals(0)
                                .text("contrast below"),
                        )
                    },
                );
            }
            Page::Bursts => {
                let b = &mut settings.bursts;
                help(
                    ui,
                    "Bursts are runs of consecutive photos taken close together that look alike.",
                );
                ui.add_space(8.0);
                ui.add(
                    Slider::new(&mut b.max_gap_secs, 0.1..=10.0)
                        .logarithmic(true)
                        .fixed_decimals(1)
                        .suffix(" s")
                        .text("max time between frames"),
                );
                help(
                    ui,
                    "Frames up to three times this far apart still join a burst when they look \
                     nearly identical.",
                );
                ui.add_space(8.0);
                ui.add(Slider::new(&mut b.tolerance, 2..=40).text("frame difference tolerance"));
                help(
                    ui,
                    "How different consecutive frames may look. Raise it for fast action where the \
                     subject moves a lot between frames; lower it to split bursts more eagerly.",
                );
                ui.add_space(8.0);
                help(
                    ui,
                    "Photos without a capture time are joined using the Similar photos \
                     tolerance instead.",
                );
                if let Some(s) = stats {
                    result(ui, s.bursts, "burst", s.burst_photos);
                }
            }
            Page::Similar => {
                let s = &mut settings.similar;
                help(
                    ui,
                    "Similar photos are grouped wherever they appear in the folder, such as the \
                     same composition reshot later.",
                );
                ui.add_space(8.0);
                ui.add(Slider::new(&mut s.tolerance, 1..=24).text("sensitivity"));
                help(
                    ui,
                    "Low: only near-duplicates are grouped. High: loosely related shots are \
                     grouped too (groups grow and can merge).",
                );
                if let Some(s) = stats {
                    result(ui, s.similar, "group", s.similar_photos);
                }
            }
        }
    }
}

fn tree_item(ui: &mut Ui, current: &mut Page, page: Page) {
    ui.selectable_value(current, page, page.title());
}

/// An issue toggle with its threshold slider and explanation.
fn rule(
    ui: &mut Ui,
    enabled: &mut bool,
    label: &str,
    count: Option<(usize, usize)>,
    help_text: &str,
    slider: impl FnOnce(&mut Ui) -> egui::Response,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.checkbox(
                enabled,
                RichText::new(format!("Flag as \"{label}\"")).strong(),
            );
            if let Some((n, total)) = count {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let text = if *enabled {
                        format!("{n} of {total} photos")
                    } else {
                        "off".to_string()
                    };
                    ui.label(RichText::new(text).weak());
                });
            }
        });
        ui.add_enabled_ui(*enabled, |ui| {
            slider(ui);
        });
        help(ui, help_text);
    });
    ui.add_space(6.0);
}

fn help(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).weak().size(12.0));
}

fn result(ui: &mut Ui, groups: usize, noun: &str, photos: usize) {
    ui.add_space(12.0);
    ui.label(
        RichText::new(format!(
            "In this folder: {groups} {noun}{} covering {photos} photo{}",
            if groups == 1 { "" } else { "s" },
            if photos == 1 { "" } else { "s" },
        ))
        .strong(),
    );
}

fn restore_page(page: Page, settings: &mut Settings) {
    let d = QualitySettings::default();
    let q = &mut settings.quality;
    match page {
        Page::Sharpness => {
            q.blurry = d.blurry;
            q.blur_sharpness = d.blur_sharpness;
        }
        Page::Exposure => {
            q.blown_highlights = d.blown_highlights;
            q.highlight_clip_pct = d.highlight_clip_pct;
            q.crushed_shadows = d.crushed_shadows;
            q.shadow_clip_pct = d.shadow_clip_pct;
            q.underexposed = d.underexposed;
            q.underexposed_mean = d.underexposed_mean;
            q.overexposed = d.overexposed;
            q.overexposed_mean = d.overexposed_mean;
        }
        Page::Contrast => {
            q.low_contrast = d.low_contrast;
            q.low_contrast_std = d.low_contrast_std;
        }
        Page::Bursts => settings.bursts = BurstSettings::default(),
        Page::Similar => settings.similar = SimilarSettings::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_resets_only_that_page() {
        let mut s = Settings::default();
        s.quality.blur_sharpness = 1.0;
        s.quality.low_contrast = false;
        s.bursts.tolerance = 3;
        restore_page(Page::Sharpness, &mut s);
        assert_eq!(s.quality.blur_sharpness, 150.0);
        assert!(!s.quality.low_contrast);
        assert_eq!(s.bursts.tolerance, 3);
        restore_page(Page::Bursts, &mut s);
        assert_eq!(s.bursts, BurstSettings::default());
    }
}
