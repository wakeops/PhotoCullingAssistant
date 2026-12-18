//! The quality score: one 0-100 number per photo, combined from per-aspect scores.
//!
//! Each aspect (sharpness, highlights, shadows, exposure, contrast) is scored 0-1 from the
//! photo's stored [`Metrics`], scaled by the matching issue threshold in [`QualitySettings`]:
//! a photo exactly at a tag's threshold scores 0.5 for that aspect, so the score agrees with
//! the tags. The overall score is the weighted mean of the aspects the user includes.

use serde::{Deserialize, Serialize};

use crate::analysis::Metrics;
use crate::settings::QualitySettings;

/// One measurable side of photo quality, each tied to one or two issue tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Aspect {
    Sharpness,
    Highlights,
    Shadows,
    Exposure,
    Contrast,
}

impl Aspect {
    pub const ALL: [Aspect; 5] = [
        Aspect::Sharpness,
        Aspect::Highlights,
        Aspect::Shadows,
        Aspect::Exposure,
        Aspect::Contrast,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Aspect::Sharpness => "Sharpness",
            Aspect::Highlights => "Highlights",
            Aspect::Shadows => "Shadows",
            Aspect::Exposure => "Exposure",
            Aspect::Contrast => "Contrast",
        }
    }

    /// What "best" means for this aspect, naming the tag it relates to.
    pub fn description(self) -> &'static str {
        match self {
            Aspect::Sharpness => "Sharpest first (the opposite of Blurry)",
            Aspect::Highlights => "Least clipped white first (Blown highlights)",
            Aspect::Shadows => "Least crushed black first (Crushed shadows)",
            Aspect::Exposure => {
                "Brightness closest to the middle of the Underexposed and Overexposed limits first"
            }
            Aspect::Contrast => "Most contrast first (the opposite of Low contrast)",
        }
    }

    /// What the aspect's score measures, for the settings page.
    pub fn scoring_help(self) -> &'static str {
        match self {
            Aspect::Sharpness => {
                "Fine detail in the sharpest parts of the frame, against the Blurry threshold."
            }
            Aspect::Highlights => {
                "How little pure white there is, against the Blown highlights threshold."
            }
            Aspect::Shadows => {
                "How little pure black there is, against the Crushed shadows threshold."
            }
            Aspect::Exposure => {
                "How close the average brightness is to midway between the Underexposed and \
                 Overexposed thresholds."
            }
            Aspect::Contrast => "The spread of brightness, against the Low contrast threshold.",
        }
    }

    fn index(self) -> usize {
        self as usize
    }

    /// 0 (worst) to 1 (best); 0.5 at the related tag's threshold.
    pub fn score(self, m: &Metrics, q: &QualitySettings) -> f32 {
        let s = match self {
            // Logarithmic: 4x the threshold scores 1, a quarter of it scores 0.
            Aspect::Sharpness if m.sharpness <= 0.0 => 0.0,
            Aspect::Sharpness => {
                0.5 + 0.5 * (m.sharpness / q.blur_sharpness.max(1.0)).ln() / 4f32.ln()
            }
            // No clipping scores 1, twice the threshold scores 0.
            Aspect::Highlights => 1.0 - m.highlight_clip * 100.0 / (2.0 * q.highlight_clip_pct),
            Aspect::Shadows => 1.0 - m.shadow_clip * 100.0 / (2.0 * q.shadow_clip_pct),
            // Halfway between the two limits scores 1, at either limit 0.5.
            Aspect::Exposure => {
                let mid = (q.underexposed_mean + q.overexposed_mean) / 2.0;
                let half = ((q.overexposed_mean - q.underexposed_mean) / 2.0).max(1.0);
                1.0 - (m.mean_luma - mid).abs() / half / 2.0
            }
            // Twice the threshold scores 1.
            Aspect::Contrast => m.luma_std / (2.0 * q.low_contrast_std),
        };
        if s.is_finite() {
            s.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// Whether an aspect counts towards the quality score, and how much.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Term {
    pub include: bool,
    /// Relative weight, 1-10.
    pub weight: u32,
}

impl Term {
    const fn new(weight: u32) -> Self {
        Self {
            include: true,
            weight,
        }
    }
}

/// What the quality score is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScoreSettings {
    pub sharpness: Term,
    pub highlights: Term,
    pub shadows: Term,
    pub exposure: Term,
    pub contrast: Term,
}

impl Default for ScoreSettings {
    fn default() -> Self {
        Self {
            sharpness: Term::new(4),
            highlights: Term::new(2),
            shadows: Term::new(1),
            exposure: Term::new(2),
            contrast: Term::new(1),
        }
    }
}

impl ScoreSettings {
    pub fn term(&self, aspect: Aspect) -> &Term {
        match aspect {
            Aspect::Sharpness => &self.sharpness,
            Aspect::Highlights => &self.highlights,
            Aspect::Shadows => &self.shadows,
            Aspect::Exposure => &self.exposure,
            Aspect::Contrast => &self.contrast,
        }
    }

    pub fn term_mut(&mut self, aspect: Aspect) -> &mut Term {
        match aspect {
            Aspect::Sharpness => &mut self.sharpness,
            Aspect::Highlights => &mut self.highlights,
            Aspect::Shadows => &mut self.shadows,
            Aspect::Exposure => &mut self.exposure,
            Aspect::Contrast => &mut self.contrast,
        }
    }

    /// Sum of the included weights; 0 when nothing is included.
    pub fn total_weight(&self) -> u32 {
        Aspect::ALL
            .iter()
            .map(|&a| self.term(a))
            .filter(|t| t.include)
            .map(|t| t.weight)
            .sum()
    }
}

/// A photo's aspect scores and overall quality score.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quality {
    aspects: [f32; Aspect::ALL.len()],
    /// 0-100, or `None` when no aspect is included in the score.
    pub score: Option<f32>,
}

impl Quality {
    pub fn new(m: &Metrics, q: &QualitySettings, s: &ScoreSettings) -> Self {
        let aspects = Aspect::ALL.map(|a| a.score(m, q));
        let total = s.total_weight();
        let score = (total > 0).then(|| {
            let sum: f32 = Aspect::ALL
                .iter()
                .map(|&a| (a, s.term(a)))
                .filter(|(_, t)| t.include)
                .map(|(a, t)| t.weight as f32 * aspects[a.index()])
                .sum();
            100.0 * sum / total as f32
        });
        Self { aspects, score }
    }

    /// The aspect's 0-1 score.
    pub fn aspect(&self, aspect: Aspect) -> f32 {
        self.aspects[aspect.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> Metrics {
        Metrics {
            sharpness: 150.0,
            highlight_clip: 0.0,
            shadow_clip: 0.10,
            mean_luma: 125.0,
            luma_std: 44.0,
        }
    }

    #[test]
    fn aspects_score_half_at_the_tag_threshold() {
        let q = QualitySettings::default();
        let m = Metrics {
            sharpness: q.blur_sharpness,
            highlight_clip: q.highlight_clip_pct / 100.0,
            shadow_clip: q.shadow_clip_pct / 100.0,
            mean_luma: q.underexposed_mean,
            luma_std: q.low_contrast_std,
        };
        for a in Aspect::ALL {
            assert!((a.score(&m, &q) - 0.5).abs() < 1e-5, "{a:?}");
        }
        let over = Metrics {
            mean_luma: q.overexposed_mean,
            ..m
        };
        assert!((Aspect::Exposure.score(&over, &q) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn aspects_are_clamped_and_ordered() {
        let q = QualitySettings::default();
        let m = metrics();
        assert_eq!(Aspect::Highlights.score(&m, &q), 1.0);
        assert_eq!(
            Aspect::Shadows.score(&m, &q),
            0.0,
            "twice the threshold or more"
        );
        assert_eq!(
            Aspect::Exposure.score(&m, &q),
            1.0,
            "mid-way between the limits"
        );
        assert_eq!(Aspect::Contrast.score(&m, &q), 1.0);
        let sharper = Metrics {
            sharpness: 600.0,
            ..m
        };
        assert_eq!(Aspect::Sharpness.score(&sharper, &q), 1.0);
        let zero = Metrics {
            sharpness: 0.0,
            ..m
        };
        assert_eq!(Aspect::Sharpness.score(&zero, &q), 0.0);
    }

    #[test]
    fn score_is_the_weighted_mean_of_included_aspects() {
        let q = QualitySettings::default();
        let m = metrics();
        // Aspects: sharpness 0.5, highlights 1, shadows 0, exposure 1, contrast 1.
        let mut s = ScoreSettings::default();
        let expected = 100.0 * (4.0 * 0.5 + 2.0 + 0.0 + 2.0 + 1.0) / 10.0;
        assert!((Quality::new(&m, &q, &s).score.unwrap() - expected).abs() < 1e-3);

        s.shadows.include = false;
        s.sharpness.weight = 1;
        let expected = 100.0 * (0.5 + 2.0 + 2.0 + 1.0) / 6.0;
        assert!((Quality::new(&m, &q, &s).score.unwrap() - expected).abs() < 1e-3);

        for a in Aspect::ALL {
            s.term_mut(a).include = false;
        }
        let quality = Quality::new(&m, &q, &s);
        assert_eq!(quality.score, None);
        assert_eq!(
            quality.aspect(Aspect::Highlights),
            1.0,
            "aspects are still known"
        );
    }
}
