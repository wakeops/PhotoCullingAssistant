//! The Settings dialog: a tree of pages on the left, the selected page's controls on the right.
//!
//! Edits go into a draft. Nothing in the app changes until Done is pressed, and then only
//! if the applied settings actually differ from the current ones.

use eframe::egui::{
    self, Align, CollapsingHeader, Id, Layout, Modal, RichText, ScrollArea, Slider, Ui, vec2,
};

use crate::quality::{Aspect, ScoreSettings};
use crate::settings::{BurstSettings, QualitySettings, Settings, SimilarSettings};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Sharpness,
    Exposure,
    Contrast,
    Bursts,
    Similar,
    QualityScore,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Sharpness => "Sharpness",
            Page::Exposure => "Exposure",
            Page::Contrast => "Contrast",
            Page::Bursts => "Bursts",
            Page::Similar => "Similar photos",
            Page::QualityScore => "Quality score",
        }
    }
}

#[derive(Default)]
pub struct SettingsDialog {
    open: bool,
    page: Page,
    /// The settings being edited; nothing outside the dialog sees them until they're applied.
    draft: Settings,
}

const TREE_WIDTH: f32 = 180.0;
const CONTENT_WIDTH: f32 = 470.0;
const BODY_HEIGHT: f32 = 380.0;

impl SettingsDialog {
    /// Opens the dialog with a fresh draft of `current`.
    pub fn open(&mut self, current: &Settings) {
        self.draft = current.clone();
        self.open = true;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Shows the dialog if it's open. Returns the new settings only when Done is pressed
    /// and they differ from `current`. Cancel, Escape or a click outside discards the draft.
    pub fn show(&mut self, ctx: &egui::Context, current: &Settings) -> Option<Settings> {
        if !self.open {
            return None;
        }
        let (mut apply, mut close) = (false, false);
        let response = Modal::new(Id::unique("settings_modal")).show(ctx, |ui| {
            ui.set_width(TREE_WIDTH + CONTENT_WIDTH + 24.0);
            ui.heading("Settings");
            ui.separator();
            ui.horizontal_top(|ui| {
                let left = Layout::top_down_justified(Align::Min);
                ui.allocate_ui_with_layout(vec2(TREE_WIDTH, BODY_HEIGHT), left, |ui| {
                    ui.set_min_size(vec2(TREE_WIDTH, BODY_HEIGHT));
                    tree_ui(ui, &mut self.page);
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
                        .show(ui, |ui| page_ui(ui, self.page, &mut self.draft));
                });
            });
            ui.separator();
            let changed = self.draft != *current;
            ui.horizontal(|ui| {
                if ui
                    .button("Restore defaults")
                    .on_hover_text(format!("Reset the {} settings", self.page.title()))
                    .clicked()
                {
                    restore_page(self.page, &mut self.draft);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Done").clicked() {
                        apply = true;
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    if changed {
                        ui.label(RichText::new("Unsaved changes").weak());
                    }
                });
            });
        });
        if close || response.should_close() {
            self.open = false;
        }
        (apply && self.draft != *current).then(|| self.draft.clone())
    }
}

fn tree_ui(ui: &mut Ui, page: &mut Page) {
    CollapsingHeader::new("Quality tags")
        .default_open(true)
        .show(ui, |ui| {
            for p in [Page::Sharpness, Page::Exposure, Page::Contrast] {
                ui.selectable_value(page, p, p.title());
            }
        });
    CollapsingHeader::new("Grouping")
        .default_open(true)
        .show(ui, |ui| {
            for p in [Page::Bursts, Page::Similar] {
                ui.selectable_value(page, p, p.title());
            }
        });
    CollapsingHeader::new("Sorting")
        .default_open(true)
        .show(ui, |ui| {
            ui.selectable_value(page, Page::QualityScore, Page::QualityScore.title());
        });
}

fn page_ui(ui: &mut Ui, page: Page, settings: &mut Settings) {
    ui.spacing_mut().slider_width = 220.0;
    ui.label(RichText::new(page.title()).size(18.0).strong());
    ui.add_space(6.0);
    let q = &mut settings.quality;
    match page {
        Page::Sharpness => {
            rule(
                ui,
                &mut q.blurry,
                "Blurry",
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
                 nearly identical, and up to five times this far apart when the camera was \
                 turned between landscape and portrait.",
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
                "Photos without a capture time are joined only when they look nearly identical.",
            );
        }
        Page::QualityScore => score_page_ui(ui, &mut settings.score),
        Page::Similar => {
            let s = &mut settings.similar;
            help(
                ui,
                "Similar photos are grouped wherever they appear in the folder, such as the \
                 same composition reshot later.",
            );
            ui.add_space(8.0);
            ui.add(Slider::new(&mut s.sensitivity, 1..=10).text("sensitivity"));
            help(
                ui,
                "Low: only near-duplicates are grouped. High: loosely related shots are grouped \
                 too (groups grow and can merge).",
            );
        }
    }
}

fn score_page_ui(ui: &mut Ui, score: &mut ScoreSettings) {
    help(
        ui,
        "A single 0-100 number used to sort the photos in each burst or similar group. Each \
         aspect is scored from the matching tag's threshold (a photo right at a threshold \
         gets half marks for that aspect), then the included aspects are averaged by weight.",
    );
    ui.add_space(8.0);
    let total = score.total_weight();
    for aspect in Aspect::ALL {
        let term = score.term_mut(aspect);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.checkbox(&mut term.include, RichText::new(aspect.label()).strong());
                if term.include && total > 0 {
                    let share = 100.0 * term.weight as f32 / total as f32;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("{share:.0}% of the score")).weak());
                    });
                }
            });
            ui.add_enabled_ui(term.include, |ui| {
                ui.add(Slider::new(&mut term.weight, 1..=10).text("weight"));
            });
            help(ui, aspect.scoring_help());
        });
        ui.add_space(4.0);
    }
    if total == 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "Nothing is included, so sorting by quality score keeps capture order.",
        );
    }
}

/// An issue toggle with its threshold slider and explanation.
fn rule(
    ui: &mut Ui,
    enabled: &mut bool,
    label: &str,
    help_text: &str,
    slider: impl FnOnce(&mut Ui) -> egui::Response,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.checkbox(
            enabled,
            RichText::new(format!("Flag as \"{label}\"")).strong(),
        );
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
        Page::QualityScore => settings.score = ScoreSettings::default(),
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

    #[test]
    fn opening_drafts_the_current_settings() {
        let mut current = Settings::default();
        current.similar.sensitivity = 4;
        let mut dialog = SettingsDialog::default();
        dialog.open(&current);
        assert!(dialog.open);
        assert_eq!(dialog.draft, current);
        dialog.draft.similar.sensitivity = 8;
        assert_ne!(
            dialog.draft, current,
            "editing the draft leaves the settings alone"
        );
        assert_eq!(current.similar.sensitivity, 4);
    }
}
