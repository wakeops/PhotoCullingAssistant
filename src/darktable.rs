//! Writing darktable XMP sidecars.
//!
//! darktable keeps one sidecar per image named after the full file name plus `.xmp`
//! (`IMG_0001.CR3.xmp`) and records "rejected" as `xmp:Rating="-1"`. Existing sidecars can hold a
//! whole edit history, so they are never regenerated: only the rating is changed in place.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// Rating darktable gives newly imported images by default; used when un-rejecting.
pub const DEFAULT_RATING: i32 = 1;
pub const REJECTED_RATING: i32 = -1;

const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";

static RATING_ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(\bxmp:Rating\s*=\s*)(["'])\s*(-?\d+)\s*(["'])"#).unwrap());
static RATING_ELEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(<xmp:Rating>)\s*(-?\d+)\s*(</xmp:Rating>)").unwrap());
static DESCRIPTION_OPEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<rdf:Description\b").unwrap());

pub fn xmp_path(photo: &Path) -> PathBuf {
    let mut name = photo.as_os_str().to_owned();
    name.push(".xmp");
    PathBuf::from(name)
}

/// The `xmp:Rating` an XMP document declares, if any.
pub fn read_rating(xmp: &str) -> Option<i32> {
    RATING_ATTR
        .captures(xmp)
        .and_then(|c| c[3].parse().ok())
        .or_else(|| RATING_ELEM.captures(xmp).and_then(|c| c[2].parse().ok()))
}

/// The document with its rating set to `rating`, or `None` if it has nowhere to put one.
pub fn set_rating(xmp: &str, rating: i32) -> Option<String> {
    if RATING_ATTR.is_match(xmp) {
        return Some(
            RATING_ATTR
                .replace(xmp, |c: &regex::Captures| {
                    format!("{}{}{}{}", &c[1], &c[2], rating, &c[4])
                })
                .into_owned(),
        );
    }
    if RATING_ELEM.is_match(xmp) {
        return Some(
            RATING_ELEM
                .replace(xmp, |c: &regex::Captures| {
                    format!("{}{}{}", &c[1], rating, &c[3])
                })
                .into_owned(),
        );
    }
    let m = DESCRIPTION_OPEN.find(xmp)?;
    let ns = if xmp.contains("xmlns:xmp=") {
        String::new()
    } else {
        format!(" xmlns:xmp=\"{XMP_NS}\"")
    };
    let mut out = String::with_capacity(xmp.len() + 64);
    out.push_str(&xmp[..m.end()]);
    out.push_str(&format!("{ns} xmp:Rating=\"{rating}\""));
    out.push_str(&xmp[m.end()..]);
    Some(out)
}

/// A minimal sidecar darktable will pick up on import. `auto_presets_applied="0"` lets darktable
/// still apply its default processing when it imports the image.
pub fn new_xmp(file_name: &str, rating: i32) -> String {
    let name = xml_escape(file_name);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="XMP Core 4.4.0-Exiv2">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="{XMP_NS}"
    xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/"
    xmlns:darktable="http://darktable.sf.net/"
    xmp:Rating="{rating}"
    xmpMM:DerivedFrom="{name}"
    darktable:xmp_version="5"
    darktable:auto_presets_applied="0"
    darktable:history_end="0"/>
 </rdf:RDF>
</x:xmpmeta>
"#
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// What should happen to one photo's sidecar.
#[derive(Debug, PartialEq)]
pub enum Change {
    Unchanged,
    Write(String),
}

/// Culled photos are rejected. Photos that aren't culled only get touched if their sidecar
/// still says rejected (e.g. after an undo), and photos with no sidecar don't get one.
pub fn plan(existing: Option<&str>, file_name: &str, culled: bool) -> Result<Change, String> {
    match (existing, culled) {
        (None, true) => Ok(Change::Write(new_xmp(file_name, REJECTED_RATING))),
        (None, false) => Ok(Change::Unchanged),
        (Some(xmp), true) => {
            if read_rating(xmp) == Some(REJECTED_RATING) {
                Ok(Change::Unchanged)
            } else {
                set_rating(xmp, REJECTED_RATING)
                    .map(Change::Write)
                    .ok_or_else(|| "existing XMP has no rdf:Description".to_string())
            }
        }
        (Some(xmp), false) => {
            if read_rating(xmp) == Some(REJECTED_RATING) {
                set_rating(xmp, DEFAULT_RATING)
                    .map(Change::Write)
                    .ok_or_else(|| "existing XMP has no rdf:Description".to_string())
            } else {
                Ok(Change::Unchanged)
            }
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub rejected: usize,
    pub restored: usize,
    pub unchanged: usize,
    pub errors: Vec<String>,
}

impl Report {
    pub fn summary(&self) -> String {
        let mut s = format!(
            "darktable sidecars: {} marked rejected, {} un-rejected, {} unchanged",
            self.rejected, self.restored, self.unchanged
        );
        if !self.errors.is_empty() {
            s.push_str(&format!(", {} failed", self.errors.len()));
        }
        s
    }
}

/// Writes darktable sidecars for `(photo path, culled)` pairs.
pub fn write_all(photos: &[(PathBuf, bool)]) -> Report {
    let mut report = Report::default();
    for (path, culled) in photos {
        let xmp = xmp_path(path);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let existing = match std::fs::read_to_string(&xmp) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                report.errors.push(format!("{}: {e}", xmp.display()));
                continue;
            }
        };
        match plan(existing.as_deref(), &name, *culled) {
            Ok(Change::Unchanged) => report.unchanged += 1,
            Ok(Change::Write(text)) => match write_atomic(&xmp, &text) {
                Ok(()) if *culled => report.rejected += 1,
                Ok(()) => report.restored += 1,
                Err(e) => report.errors.push(format!("{}: {e}", xmp.display())),
            },
            Err(e) => report.errors.push(format!("{}: {e}", xmp.display())),
        }
    }
    report
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARKTABLE_XMP: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="XMP Core 4.4.0-Exiv2">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:darktable="http://darktable.sf.net/"
    xmp:Rating="3"
    darktable:history_end="2">
   <darktable:history>
    <rdf:Seq>
     <rdf:li darktable:operation="exposure" darktable:enabled="1"/>
    </rdf:Seq>
   </darktable:history>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    #[test]
    fn xmp_path_appends_extension() {
        assert_eq!(
            xmp_path(Path::new("/p/IMG_1.CR3")),
            PathBuf::from("/p/IMG_1.CR3.xmp")
        );
    }

    #[test]
    fn new_xmp_is_rejected() {
        let x = new_xmp("a&b.NEF", REJECTED_RATING);
        assert_eq!(read_rating(&x), Some(-1));
        assert!(x.contains(r#"xmpMM:DerivedFrom="a&amp;b.NEF""#));
    }

    #[test]
    fn rejecting_keeps_history() {
        let Change::Write(out) = plan(Some(DARKTABLE_XMP), "x.CR3", true).unwrap() else {
            panic!("expected a write");
        };
        assert_eq!(read_rating(&out), Some(-1));
        assert_eq!(
            out.replace(r#"xmp:Rating="-1""#, r#"xmp:Rating="3""#),
            DARKTABLE_XMP
        );
    }

    #[test]
    fn unculled_only_touches_rejected_sidecars() {
        assert_eq!(plan(None, "x", false).unwrap(), Change::Unchanged);
        assert_eq!(
            plan(Some(DARKTABLE_XMP), "x", false).unwrap(),
            Change::Unchanged
        );
        let rejected = set_rating(DARKTABLE_XMP, -1).unwrap();
        assert_eq!(plan(Some(&rejected), "x", true).unwrap(), Change::Unchanged);
        let Change::Write(out) = plan(Some(&rejected), "x", false).unwrap() else {
            panic!("expected a write");
        };
        assert_eq!(read_rating(&out), Some(DEFAULT_RATING));
    }

    #[test]
    fn element_form_and_missing_rating() {
        let elem = "<rdf:Description rdf:about=\"\"><xmp:Rating> 2 </xmp:Rating></rdf:Description>";
        assert_eq!(read_rating(elem), Some(2));
        assert_eq!(read_rating(&set_rating(elem, -1).unwrap()), Some(-1));

        let none = "<x><rdf:Description rdf:about=\"\"/></x>";
        let out = set_rating(none, -1).unwrap();
        assert_eq!(read_rating(&out), Some(-1));
        assert!(out.contains("xmlns:xmp="));
        assert!(set_rating("<nothing/>", -1).is_none());
        assert!(plan(Some("<nothing/>"), "x", true).is_err());
    }

    #[test]
    fn write_all_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.CR3");
        let b = dir.path().join("b.NEF");
        let c = dir.path().join("c.ARW");
        std::fs::write(xmp_path(&b), DARKTABLE_XMP).unwrap();
        std::fs::write(xmp_path(&c), set_rating(DARKTABLE_XMP, -1).unwrap()).unwrap();
        let report = write_all(&[(a.clone(), true), (b.clone(), true), (c.clone(), false)]);
        assert_eq!(
            report,
            Report {
                rejected: 2,
                restored: 1,
                unchanged: 0,
                errors: vec![]
            }
        );
        for (p, rating) in [(a, -1), (b, -1), (c, 1)] {
            let text = std::fs::read_to_string(xmp_path(&p)).unwrap();
            assert_eq!(read_rating(&text), Some(rating));
        }
        let again = write_all(&[(dir.path().join("d.jpg"), false)]);
        assert_eq!(again.unchanged, 1);
        assert!(!xmp_path(&dir.path().join("d.jpg")).exists());
    }
}
