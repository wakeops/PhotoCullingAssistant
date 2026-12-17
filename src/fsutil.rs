//! Small filesystem helpers shared by the sidecar writers.

use std::path::{Path, PathBuf};

/// `path` with `suffix` appended to its full file name (`a.CR3` + `.xmp` → `a.CR3.xmp`).
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The last component of `path` for display, or the whole path when it has none (`/`).
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Writes `contents` next to `path` and renames it into place, so readers never see a
/// half-written file.
pub fn write_atomic(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    let tmp = with_suffix(path, ".tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_and_names() {
        assert_eq!(
            with_suffix(Path::new("/x/IMG_1.CR3"), ".xmp"),
            PathBuf::from("/x/IMG_1.CR3.xmp")
        );
        assert_eq!(display_name(Path::new("/photos/trip")), "trip");
        assert_eq!(display_name(Path::new("/")), "/");
    }

    #[test]
    fn atomic_write_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.txt");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert!(!with_suffix(&path, ".tmp").exists());
    }
}
