//! The application's own sidecar file, stored in the photo folder.
//!
//! It caches everything derived from a photo (thumbnail, metrics, perceptual hash, capture time)
//! together with the photo's size and modification time, so reopening a folder only processes
//! photos that are new or changed. It also stores the cull decisions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};

use crate::analysis::{ANALYSIS_VERSION, Metrics};
use crate::scan::DiskFile;

pub const SIDECAR_NAME: &str = ".photocullingassistant.json";
pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Sidecar {
    pub format_version: u32,
    pub app: String,
    /// Keyed by file name (not path), so the folder can be moved or renamed.
    pub files: BTreeMap<String, Entry>,
}

impl Default for Sidecar {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            app: concat!("PhotoCullingAssistant ", env!("CARGO_PKG_VERSION")).to_string(),
            files: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub size: u64,
    pub modified_ns: u64,
    pub analysis_version: u32,
    /// Size of the decoded (embedded preview) image.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub capture_time: Option<f64>,
    /// 64-bit difference hash as 16 hex digits.
    #[serde(default)]
    pub dhash: Option<String>,
    #[serde(default)]
    pub metrics: Option<Metrics>,
    /// Base64 JPEG thumbnail.
    #[serde(default)]
    pub thumbnail: Option<String>,
    /// Why the photo couldn't be processed, if it couldn't.
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub culled: bool,
}

impl Entry {
    pub fn matches(&self, file: &DiskFile) -> bool {
        self.size == file.size
            && self.modified_ns == file.modified_ns
            && self.analysis_version == ANALYSIS_VERSION
    }

    pub fn dhash_value(&self) -> Option<u64> {
        u64::from_str_radix(self.dhash.as_deref()?, 16).ok()
    }

    pub fn set_dhash(&mut self, hash: u64) {
        self.dhash = Some(format!("{hash:016x}"));
    }

    pub fn thumbnail_bytes(&self) -> Option<Vec<u8>> {
        BASE64.decode(self.thumbnail.as_deref()?).ok()
    }

    pub fn set_thumbnail(&mut self, jpeg: &[u8]) {
        self.thumbnail = Some(BASE64.encode(jpeg));
    }
}

pub fn path_for(folder: &Path) -> PathBuf {
    folder.join(SIDECAR_NAME)
}

/// How reading the existing sidecar went.
#[derive(Debug, PartialEq)]
pub enum LoadOutcome {
    Loaded,
    Missing,
    /// Unreadable or from an incompatible version; a backup was kept if possible.
    Invalid(String),
}

pub fn load(folder: &Path) -> (Sidecar, LoadOutcome) {
    let path = path_for(folder);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (Sidecar::default(), LoadOutcome::Missing);
        }
        Err(e) => return (Sidecar::default(), LoadOutcome::Invalid(e.to_string())),
    };
    match serde_json::from_str::<Sidecar>(&text) {
        Ok(s) if s.format_version == FORMAT_VERSION => (s, LoadOutcome::Loaded),
        Ok(s) => {
            backup(&path);
            (
                Sidecar::default(),
                LoadOutcome::Invalid(format!("unsupported format version {}", s.format_version)),
            )
        }
        Err(e) => {
            backup(&path);
            (Sidecar::default(), LoadOutcome::Invalid(e.to_string()))
        }
    }
}

/// Keeps a copy of a sidecar we're about to replace, so cull decisions in it aren't lost.
fn backup(path: &Path) {
    let mut bak = path.as_os_str().to_owned();
    bak.push(".bak");
    let _ = std::fs::copy(path, PathBuf::from(bak));
}

/// Writes the sidecar atomically (temporary file + rename).
pub fn save(folder: &Path, sidecar: &Sidecar) -> Result<()> {
    let path = path_for(folder);
    let tmp = folder.join(format!("{SIDECAR_NAME}.tmp"));
    let json = serde_json::to_vec(sidecar)?;
    std::fs::write(&tmp, json).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// What needs doing to bring a sidecar in line with the folder's contents.
#[derive(Debug)]
pub struct Plan {
    /// Files that are new, changed, or were processed by an older analysis version.
    pub to_process: Vec<DiskFile>,
    /// Entries removed because their file is gone.
    pub removed: usize,
    /// Entries kept as they are.
    pub reused: usize,
}

/// Drops entries for files that no longer exist and lists the files that need processing.
/// Changed files keep their entry (and so their cull decision) until it's replaced.
pub fn reconcile(sidecar: &mut Sidecar, files: &[DiskFile]) -> Plan {
    let present: std::collections::HashSet<&str> = files.iter().map(|f| f.name.as_str()).collect();
    let before = sidecar.files.len();
    sidecar
        .files
        .retain(|name, _| present.contains(name.as_str()));
    let removed = before - sidecar.files.len();
    let to_process: Vec<DiskFile> = files
        .iter()
        .filter(|f| !sidecar.files.get(&f.name).is_some_and(|e| e.matches(f)))
        .cloned()
        .collect();
    Plan {
        reused: files.len() - to_process.len(),
        to_process,
        removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64, modified_ns: u64) -> DiskFile {
        DiskFile {
            name: name.into(),
            path: PathBuf::from(name),
            size,
            modified_ns,
        }
    }

    fn entry(size: u64, modified_ns: u64, culled: bool) -> Entry {
        Entry {
            size,
            modified_ns,
            analysis_version: ANALYSIS_VERSION,
            culled,
            ..Default::default()
        }
    }

    #[test]
    fn reconcile_adds_removes_and_detects_changes() {
        let mut s = Sidecar::default();
        s.files.insert("same.jpg".into(), entry(10, 1, true));
        s.files.insert("changed.jpg".into(), entry(10, 1, true));
        s.files.insert("gone.jpg".into(), entry(10, 1, false));
        let mut old = entry(10, 1, false);
        old.analysis_version = 0;
        s.files.insert("old.jpg".into(), old);

        let files = vec![
            file("same.jpg", 10, 1),
            file("changed.jpg", 11, 2),
            file("new.jpg", 5, 5),
            file("old.jpg", 10, 1),
        ];
        let plan = reconcile(&mut s, &files);
        let names: Vec<_> = plan.to_process.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["changed.jpg", "new.jpg", "old.jpg"]);
        assert_eq!(plan.removed, 1);
        assert_eq!(plan.reused, 1);
        assert!(!s.files.contains_key("gone.jpg"));
        assert!(
            s.files["changed.jpg"].culled,
            "cull decision survives until reprocessed"
        );
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()).1, LoadOutcome::Missing);

        let mut s = Sidecar::default();
        let mut e = entry(1, 2, true);
        e.set_dhash(0xdead_beef_0000_0001);
        e.set_thumbnail(&[1, 2, 3]);
        e.capture_time = Some(12.5);
        s.files.insert("x.jpg".into(), e);
        save(dir.path(), &s).unwrap();

        let (loaded, outcome) = load(dir.path());
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(loaded, s);
        let e = &loaded.files["x.jpg"];
        assert_eq!(e.dhash_value(), Some(0xdead_beef_0000_0001));
        assert_eq!(e.thumbnail_bytes(), Some(vec![1, 2, 3]));
        assert!(!dir.path().join(format!("{SIDECAR_NAME}.tmp")).exists());
    }

    #[test]
    fn corrupt_sidecar_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(path_for(dir.path()), "{ not json").unwrap();
        let (s, outcome) = load(dir.path());
        assert!(matches!(outcome, LoadOutcome::Invalid(_)));
        assert!(s.files.is_empty());
        assert!(dir.path().join(format!("{SIDECAR_NAME}.bak")).exists());
    }
}
