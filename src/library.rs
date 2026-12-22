//! Opening a folder: reconcile the app sidecar, process what's missing in parallel, write the
//! sidecar back once, and produce the ordered photo list with burst groups.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use rayon::prelude::*;

use crate::analysis::{self, ANALYSIS_VERSION, Issue, Metrics};
use crate::bursts::{self, BurstKey, BurstParams};
use crate::decode::{self, Preview};
use crate::quality::Quality;
use crate::scan::{self, DiskFile};
use crate::settings::Settings;
use crate::sidecar::{self, Entry, LoadOutcome, Sidecar};
use crate::similar::{self, Signature, SimilarParams};

/// A photo as the UI sees it.
#[derive(Clone, Debug, Default)]
pub struct Photo {
    pub name: String,
    pub path: PathBuf,
    pub capture_time: Option<f64>,
    pub width: u32,
    pub height: u32,
    pub metrics: Option<Metrics>,
    pub issues: Vec<Issue>,
    /// Aspect scores and the overall quality score, when the photo could be measured.
    pub quality: Option<Quality>,
    pub error: Option<String>,
    pub culled: bool,
    /// 1-based burst number, if the photo is part of a burst.
    pub burst: Option<usize>,
    /// 1-based similar-group number, if the photo looks like others in the folder.
    pub similar: Option<usize>,
    /// Capture time and perceptual hash, for burst grouping.
    pub key: BurstKey,
    /// What similar grouping compares, computed from the cached thumbnail.
    pub signature: Option<Signature>,
}

pub struct Library {
    pub folder: PathBuf,
    pub sidecar: Sidecar,
    /// In display order (capture time, then name).
    pub photos: Vec<Photo>,
    /// Burst N covers `photos[bursts[N - 1]]`.
    pub bursts: Vec<Range<usize>>,
    /// Similar N is the photos at indices `similar[N - 1]`.
    pub similar: Vec<Vec<usize>>,
    /// Photos whose cull flag was changed since the folder was opened, oldest first.
    pub(crate) cull_history: Vec<usize>,
}

impl Library {
    /// Builds the photo list from a sidecar that already covers every file.
    pub fn from_sidecar(
        folder: PathBuf,
        sidecar: Sidecar,
        files: &[DiskFile],
        settings: &Settings,
    ) -> Self {
        // Signatures come from the cached thumbnails, decoded in parallel: a few hundred
        // milliseconds for thousands of photos, and nothing has to be processed again.
        let mut photos: Vec<(f64, Photo)> = files
            .par_iter()
            .filter_map(|f| {
                let e = sidecar.files.get(&f.name)?;
                let sort_time = e
                    .capture_time
                    .unwrap_or(f.modified_ns as f64 / 1_000_000_000.0);
                let photo = Photo {
                    name: f.name.clone(),
                    path: f.path.clone(),
                    capture_time: e.capture_time,
                    width: e.width,
                    height: e.height,
                    metrics: e.metrics,
                    issues: Vec::new(),
                    quality: None,
                    error: e.error.clone(),
                    culled: e.culled,
                    burst: None,
                    similar: None,
                    key: BurstKey {
                        time: e.capture_time,
                        dhash: e.dhash_value(),
                        portrait: (e.width > 0 && e.height > 0 && e.width != e.height)
                            .then_some(e.height > e.width),
                    },
                    signature: e
                        .thumbnail_bytes()
                        .and_then(|jpeg| image::load_from_memory(&jpeg).ok())
                        .map(|thumb| Signature::new(&thumb)),
                };
                Some((sort_time, photo))
            })
            .collect();
        photos.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
        let mut library = Self {
            folder,
            sidecar,
            photos: photos.into_iter().map(|p| p.1).collect(),
            bursts: Vec::new(),
            similar: Vec::new(),
            cull_history: Vec::new(),
        };
        library.apply_settings(settings);
        library
    }

    /// Re-derives issue labels, quality scores, bursts and similar groups from the stored
    /// measurements.
    pub fn apply_settings(&mut self, settings: &Settings) {
        for p in &mut self.photos {
            p.issues = p
                .metrics
                .map(|m| settings.quality.issues(&m))
                .unwrap_or_default();
            p.quality = p
                .metrics
                .map(|m| Quality::new(&m, &settings.quality, &settings.score));
            p.burst = None;
            p.similar = None;
        }
        let keys: Vec<BurstKey> = self.photos.iter().map(|p| p.key).collect();
        self.bursts = bursts::group(&keys, &BurstParams::new(&settings.bursts));
        let signatures: Vec<Option<Signature>> =
            self.photos.iter().map(|p| p.signature.clone()).collect();
        self.similar = similar::group(
            &signatures,
            &SimilarParams::from_sensitivity(settings.similar.sensitivity),
        );
        for (i, range) in self.bursts.iter().enumerate() {
            for p in &mut self.photos[range.clone()] {
                p.burst = Some(i + 1);
            }
        }
        for (i, group) in self.similar.iter().enumerate() {
            for &p in group {
                self.photos[p].similar = Some(i + 1);
            }
        }
    }

    /// Sets a photo's cull flag, recording the change so it can be undone. Returns whether it
    /// was different before.
    pub fn set_culled(&mut self, index: usize, culled: bool) -> bool {
        let changed = self.photos[index].culled != culled;
        if changed {
            self.write_culled(index, culled);
            self.cull_history.push(index);
        }
        changed
    }

    /// Reverts the latest cull change that hasn't been undone. Returns the photo it was for.
    pub fn undo_cull(&mut self) -> Option<usize> {
        let index = self.cull_history.pop()?;
        // Only real changes are recorded, so the flag before this one was the opposite.
        self.write_culled(index, !self.photos[index].culled);
        Some(index)
    }

    /// Writes a photo's cull flag to both the list and the sidecar.
    fn write_culled(&mut self, index: usize, culled: bool) {
        let photo = &mut self.photos[index];
        photo.culled = culled;
        if let Some(e) = self.sidecar.files.get_mut(&photo.name) {
            e.culled = culled;
        }
    }

    pub fn culled_count(&self) -> usize {
        self.photos.iter().filter(|p| p.culled).count()
    }

    pub fn thumbnail_bytes(&self, index: usize) -> Option<Vec<u8>> {
        self.sidecar
            .files
            .get(&self.photos[index].name)?
            .thumbnail_bytes()
    }
}

/// Processes one file into a sidecar entry. Never fails: problems are recorded in `error`, so
/// a broken file isn't retried on every open (only when it changes).
pub fn process_file(file: &DiskFile, culled: bool) -> Entry {
    let mut entry = Entry {
        size: file.size,
        modified_ns: file.modified_ns,
        analysis_version: ANALYSIS_VERSION,
        culled,
        ..Default::default()
    };
    let result = decode::load(&file.path, Preview::Analysis).and_then(|loaded| {
        let a = analysis::analyze(&loaded.image)?;
        Ok((loaded.exif, a))
    });
    match result {
        Ok((exif, a)) => {
            entry.width = a.width;
            entry.height = a.height;
            entry.capture_time = exif.capture_time;
            entry.metrics = Some(a.metrics);
            entry.set_dhash(a.dhash);
            entry.set_thumbnail(&a.thumbnail);
        }
        Err(e) => entry.error = Some(format!("{e:#}")),
    }
    entry
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Scanning = 0,
    Analyzing = 1,
    Saving = 2,
}

#[derive(Default)]
pub struct Progress {
    stage: AtomicU8,
    pub total: AtomicUsize,
    pub done: AtomicUsize,
}

impl Progress {
    pub fn stage(&self) -> Stage {
        match self.stage.load(Ordering::Relaxed) {
            0 => Stage::Scanning,
            1 => Stage::Analyzing,
            _ => Stage::Saving,
        }
    }
    fn set_stage(&self, s: Stage) {
        self.stage.store(s as u8, Ordering::Relaxed);
    }
}

pub struct Loaded {
    pub library: Library,
    pub processed: usize,
    pub reused: usize,
    pub removed: usize,
    /// Problems worth telling the user about that didn't stop the load.
    pub warnings: Vec<String>,
}

impl Loaded {
    /// One line on what was found and how much work the app sidecar saved.
    pub fn summary(&self) -> String {
        let lib = &self.library;
        let mut msg = format!(
            "{} photos, {} bursts. Analyzed {} new or changed, reused {} from the app sidecar",
            lib.photos.len(),
            lib.bursts.len(),
            self.processed,
            self.reused
        );
        if self.removed > 0 {
            msg.push_str(&format!(", dropped {} missing", self.removed));
        }
        msg.push('.');
        msg
    }
}

pub struct LoadJob {
    pub folder: PathBuf,
    pub progress: Arc<Progress>,
    pub rx: Receiver<Result<Loaded, String>>,
}

/// Starts loading `folder` on a background thread. `repaint` is called as progress is made.
pub fn spawn_load(
    folder: PathBuf,
    settings: Settings,
    repaint: impl Fn() + Send + Sync + 'static,
) -> LoadJob {
    let progress = Arc::new(Progress::default());
    let (tx, rx) = channel();
    let p = progress.clone();
    let f = folder.clone();
    std::thread::spawn(move || {
        let result = load(&f, &settings, &p, &repaint).map_err(|e| format!("{e:#}"));
        let _ = tx.send(result);
        repaint();
    });
    LoadJob {
        folder,
        progress,
        rx,
    }
}

/// Caps parallelism: each worker holds a whole RAW file (often 50+ MB) in memory.
const MAX_WORKERS: usize = 8;

pub fn load(
    folder: &Path,
    settings: &Settings,
    progress: &Progress,
    repaint: &(dyn Fn() + Sync),
) -> anyhow::Result<Loaded> {
    progress.set_stage(Stage::Scanning);
    let files = scan::list(folder)?;
    let (mut sidecar, outcome) = sidecar::load(folder);
    let mut warnings = Vec::new();
    if let LoadOutcome::Invalid(e) = &outcome {
        warnings.push(format!(
            "The existing app sidecar couldn't be read ({e}); a backup was kept and it will be rebuilt."
        ));
    }
    let plan = sidecar::reconcile(&mut sidecar, &files);

    progress.set_stage(Stage::Analyzing);
    progress
        .total
        .store(plan.to_process.len(), Ordering::Relaxed);
    repaint();
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(MAX_WORKERS);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .build()?;
    let previous = &sidecar.files;
    let results: Vec<(String, Entry)> = pool.install(|| {
        plan.to_process
            .par_iter()
            .map(|f| {
                let culled = previous.get(&f.name).is_some_and(|e| e.culled);
                let entry = process_file(f, culled);
                progress.done.fetch_add(1, Ordering::Relaxed);
                repaint();
                (f.name.clone(), entry)
            })
            .collect()
    });
    let processed = results.len();
    for (name, entry) in results {
        sidecar.files.insert(name, entry);
    }

    // One bulk write, and only when something changed.
    if processed > 0 || plan.removed > 0 || outcome != LoadOutcome::Loaded {
        progress.set_stage(Stage::Saving);
        repaint();
        if let Err(e) = sidecar::save(folder, &sidecar) {
            warnings.push(format!(
                "Couldn't write the app sidecar, so this folder will be processed again next time: {e:#}"
            ));
        }
    }

    Ok(Loaded {
        library: Library::from_sidecar(folder.to_path_buf(), sidecar, &files, settings),
        processed,
        reused: plan.reused,
        removed: plan.removed,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

    fn write_jpeg(path: &Path, seed: u32) {
        let img = RgbImage::from_fn(640, 480, |x, y| {
            let v = (((x / (4 + seed)) + (y / 6)) % 2 * 160 + 40) as u8;
            Rgb([v, v.wrapping_add((seed as u8).wrapping_mul(40)), v])
        });
        DynamicImage::ImageRgb8(img)
            .save_with_format(path, ImageFormat::Jpeg)
            .unwrap();
    }

    #[test]
    fn undo_reverts_real_changes_latest_first() {
        let names = ["a.jpg", "b.jpg"];
        let mut sidecar = Sidecar::default();
        let mut photos = Vec::new();
        for name in names {
            sidecar.files.insert(name.into(), Entry::default());
            photos.push(Photo {
                name: name.into(),
                ..Photo::default()
            });
        }
        let mut lib = Library {
            folder: PathBuf::new(),
            sidecar,
            photos,
            bursts: Vec::new(),
            similar: Vec::new(),
            cull_history: Vec::new(),
        };
        let culled = |lib: &Library| {
            let photos = [lib.photos[0].culled, lib.photos[1].culled];
            assert_eq!(names.map(|n| lib.sidecar.files[n].culled), photos);
            photos
        };
        assert!(lib.set_culled(0, true));
        assert!(!lib.set_culled(0, true), "no change, nothing to undo");
        assert!(lib.set_culled(1, true));
        assert!(lib.set_culled(0, false));
        assert_eq!(lib.undo_cull(), Some(0));
        assert_eq!(culled(&lib), [true, true]);
        assert_eq!(lib.undo_cull(), Some(1));
        assert_eq!(culled(&lib), [true, false]);
        assert_eq!(lib.undo_cull(), Some(0));
        assert_eq!(culled(&lib), [false, false]);
        assert_eq!(lib.undo_cull(), None);
    }

    #[test]
    fn load_processes_then_reuses_then_prunes() {
        let dir = tempfile::tempdir().unwrap();
        write_jpeg(&dir.path().join("a.jpg"), 0);
        write_jpeg(&dir.path().join("b.jpg"), 0);
        write_jpeg(&dir.path().join("c.jpg"), 9);
        std::fs::write(dir.path().join("broken.nef"), b"not a raw").unwrap();
        let load_default = || {
            load(
                dir.path(),
                &Settings::default(),
                &Progress::default(),
                &|| {},
            )
            .unwrap()
        };

        let first = load_default();
        assert_eq!((first.processed, first.reused, first.removed), (4, 0, 0));
        assert!(first.warnings.is_empty(), "{:?}", first.warnings);
        assert!(sidecar::path_for(dir.path()).exists());
        let lib = &first.library;
        assert_eq!(lib.photos.len(), 4);
        let broken = lib.photos.iter().find(|p| p.name == "broken.nef").unwrap();
        assert!(broken.error.is_some());
        // Identical a/b form a burst (no EXIF time, near-identical hash).
        let a = lib.photos.iter().position(|p| p.name == "a.jpg").unwrap();
        assert!(lib.photos[a].burst.is_some());
        assert!(lib.photos[a].similar.is_some());
        assert_eq!(
            lib.similar.len(),
            1,
            "only a/b look alike: {:?}",
            lib.similar
        );

        // Cull one, persist, reopen: nothing is processed again and the cull survives.
        let mut lib = first.library;
        lib.set_culled(a, true);
        sidecar::save(dir.path(), &lib.sidecar).unwrap();
        let second = load_default();
        assert_eq!((second.processed, second.reused, second.removed), (0, 4, 0));
        let a2 = second
            .library
            .photos
            .iter()
            .find(|p| p.name == "a.jpg")
            .unwrap();
        assert!(a2.culled);

        // Remove one and add one.
        std::fs::remove_file(dir.path().join("c.jpg")).unwrap();
        write_jpeg(&dir.path().join("d.jpg"), 3);
        let third = load_default();
        assert_eq!((third.processed, third.reused, third.removed), (1, 3, 1));
        let (s, _) = sidecar::load(dir.path());
        let names: Vec<_> = s.files.keys().cloned().collect();
        assert_eq!(names, vec!["a.jpg", "b.jpg", "broken.nef", "d.jpg"]);
        assert!(
            third.library.thumbnail_bytes(0).is_some() || third.library.photos[0].error.is_some()
        );
    }
}
