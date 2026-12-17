//! Listing the supported photos in a folder.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::decode::kind_for_path;

#[derive(Clone, Debug)]
pub struct DiskFile {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    /// Modification time in nanoseconds since 1970 (0 if the filesystem can't tell us).
    pub modified_ns: u64,
}

/// Supported photos directly inside `folder` (not recursive), sorted by name. Hidden files are
/// skipped, which also skips macOS `._*` resource-fork files.
pub fn list(folder: &Path) -> std::io::Result<Vec<DiskFile>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if kind_for_path(&path).is_none() {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let modified_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        out.push(DiskFile {
            name,
            path,
            size: meta.len(),
            modified_ns,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_only_supported_visible_files() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "b.JPG",
            "a.cr3",
            "c.nef",
            "d.arw",
            "e.png",
            "notes.txt",
            "a.cr3.xmp",
            "._a.jpg",
            ".photocullingassistant.json",
        ] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        std::fs::create_dir(dir.path().join("sub.jpg")).unwrap();
        let names: Vec<_> = list(dir.path())
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(names, vec!["a.cr3", "b.JPG", "c.nef", "d.arw", "e.png"]);
    }
}
