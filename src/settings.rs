//! User-adjustable settings, remembered between sessions (via eframe's storage).
//!
//! Every setting here works on stored measurements, so changing one re-labels and re-groups
//! photos instantly without processing anything again.

use serde::{Deserialize, Serialize};

use crate::analysis::{Issue, Metrics};
use crate::quality::ScoreSettings;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub quality: QualitySettings,
    pub bursts: BurstSettings,
    pub similar: SimilarSettings,
    pub score: ScoreSettings,
}

/// When each issue label is shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QualitySettings {
    pub blurry: bool,
    /// Flag as blurry below this sharpness score.
    pub blur_sharpness: f32,
    pub blown_highlights: bool,
    /// Flag when more than this percentage of pixels is clipped white.
    pub highlight_clip_pct: f32,
    pub crushed_shadows: bool,
    /// Flag when more than this percentage of pixels is crushed black.
    pub shadow_clip_pct: f32,
    pub underexposed: bool,
    /// Flag when mean brightness (0-255) is below this.
    pub underexposed_mean: f32,
    pub overexposed: bool,
    /// Flag when mean brightness (0-255) is above this.
    pub overexposed_mean: f32,
    pub low_contrast: bool,
    /// Flag when the brightness standard deviation is below this.
    pub low_contrast_std: f32,
}

impl Default for QualitySettings {
    fn default() -> Self {
        Self {
            blurry: true,
            blur_sharpness: 150.0,
            blown_highlights: true,
            highlight_clip_pct: 3.0,
            crushed_shadows: true,
            shadow_clip_pct: 5.0,
            underexposed: true,
            underexposed_mean: 45.0,
            overexposed: true,
            overexposed_mean: 205.0,
            low_contrast: true,
            low_contrast_std: 22.0,
        }
    }
}

impl QualitySettings {
    pub fn issues(&self, m: &Metrics) -> Vec<Issue> {
        let checks = [
            (
                self.blurry && m.sharpness < self.blur_sharpness,
                Issue::Blurry,
            ),
            (
                self.blown_highlights && m.highlight_clip * 100.0 > self.highlight_clip_pct,
                Issue::BlownHighlights,
            ),
            (
                self.crushed_shadows && m.shadow_clip * 100.0 > self.shadow_clip_pct,
                Issue::CrushedShadows,
            ),
            (
                self.underexposed && m.mean_luma < self.underexposed_mean,
                Issue::Underexposed,
            ),
            (
                self.overexposed && m.mean_luma > self.overexposed_mean,
                Issue::Overexposed,
            ),
            (
                self.low_contrast && m.luma_std < self.low_contrast_std,
                Issue::LowContrast,
            ),
        ];
        checks
            .into_iter()
            .filter_map(|(hit, issue)| hit.then_some(issue))
            .collect()
    }
}

/// How consecutive photos are joined into bursts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BurstSettings {
    /// Frames at most this many seconds apart may be one burst.
    pub max_gap_secs: f64,
    /// How different (in hash bits, 0-64) such frames may look. Higher is more lenient.
    pub tolerance: u32,
}

impl Default for BurstSettings {
    fn default() -> Self {
        Self {
            max_gap_secs: 1.0,
            tolerance: 24,
        }
    }
}

impl BurstSettings {
    /// Frames up to three times the gap apart still join when they look nearly the same
    /// (about 60% of the tolerance), which bridges short pauses within a sequence.
    pub fn extended_gap_secs(&self) -> f64 {
        self.max_gap_secs * 3.0
    }

    pub fn extended_tolerance(&self) -> u32 {
        self.tolerance * 7 / 12
    }

    /// Frames up to five times the gap apart join, whatever they look like, when the camera
    /// was turned between landscape and portrait.
    pub fn flip_gap_secs(&self) -> f64 {
        self.max_gap_secs * 5.0
    }
}

/// How photos are matched in the Similar view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SimilarSettings {
    /// 1-10: how alike two photos must look to be grouped. Higher is more sensitive: more,
    /// looser matches. (Replaces an older `tolerance` in hash bits, which is ignored.)
    pub sensitivity: u32,
}

impl Default for SimilarSettings {
    fn default() -> Self {
        Self { sensitivity: 5 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"quality":{"blur_sharpness":80.0}}"#).unwrap();
        assert_eq!(s.quality.blur_sharpness, 80.0);
        assert!(s.quality.blurry);
        assert_eq!(s.bursts, BurstSettings::default());
        assert_eq!(s.similar.sensitivity, 5);
    }

    #[test]
    fn old_similar_tolerance_is_ignored() {
        let s: Settings = serde_json::from_str(r#"{"similar":{"tolerance":6}}"#).unwrap();
        assert_eq!(s.similar, SimilarSettings::default());
    }

    #[test]
    fn thresholds_and_toggles() {
        let m = Metrics {
            sharpness: 100.0,
            highlight_clip: 0.04,
            shadow_clip: 0.0,
            mean_luma: 120.0,
            luma_std: 50.0,
        };
        let mut q = QualitySettings::default();
        assert_eq!(q.issues(&m), vec![Issue::Blurry, Issue::BlownHighlights]);
        q.blur_sharpness = 90.0;
        q.highlight_clip_pct = 5.0;
        assert!(q.issues(&m).is_empty());
        q.blur_sharpness = 150.0;
        q.blurry = false;
        assert!(q.issues(&m).is_empty());
    }
}
