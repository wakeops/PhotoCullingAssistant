//! Loading a viewable image for every supported file type.
//!
//! JPEG and PNG files are decoded directly. RAW files (Sony, Canon and Nikon) are never
//! demosaiced: every one of those formats carries at least one camera-rendered JPEG preview,
//! which is what the photographer saw on the camera's screen and is plenty for culling. We find
//! those embedded JPEGs by scanning for JPEG start-of-image markers, which works the same way for
//! the TIFF-based formats (ARW, SR2, SRF, CR2, NEF, NRW), Canon's ISO-BMFF CR3 and the old CIFF CRW.

use std::io::Cursor;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, metadata::Orientation};

/// The kind of file, decided by extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Jpeg,
    Png,
    Raw,
}

/// Extensions of the RAW formats we read previews from.
pub const RAW_EXTENSIONS: &[&str] = &[
    // Sony
    "arw", "srf", "sr2", // Canon
    "cr2", "cr3", "crw", // Nikon
    "nef", "nrw",
];

pub fn kind_for_path(path: &Path) -> Option<FileKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "jpe" => Some(FileKind::Jpeg),
        "png" => Some(FileKind::Png),
        e if RAW_EXTENSIONS.contains(&e) => Some(FileKind::Raw),
        _ => None,
    }
}

/// Metadata read from the file's EXIF block, where there is one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExifInfo {
    /// EXIF orientation (1-8).
    pub orientation: Option<u8>,
    /// `DateTimeOriginal` (+ `SubSecTimeOriginal`) as seconds since 1970, in the camera's local
    /// time. Only ever compared with other photos, so the missing time zone doesn't matter.
    pub capture_time: Option<f64>,
}

/// A decoded, correctly oriented image plus what EXIF told us.
pub struct Loaded {
    pub image: DynamicImage,
    pub exif: ExifInfo,
}

/// Which of a RAW file's embedded previews to decode. Other files have only one image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    /// The smallest one that's big enough to analyse.
    Analysis,
    /// The largest one, for looking at closely.
    Largest,
}

/// Previews whose long edge reaches this are big enough for analysis; we pick the smallest such
/// preview because decoding a full-size 24-60 MP JPEG costs far more and gains nothing here.
const PREFERRED_PREVIEW_EDGE: u32 = 1024;

pub fn load(path: &Path, preview: Preview) -> Result<Loaded> {
    let kind = kind_for_path(path).ok_or_else(|| anyhow!("unsupported file type"))?;
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    load_bytes(kind, &data, preview)
}

pub fn load_bytes(kind: FileKind, data: &[u8], preview: Preview) -> Result<Loaded> {
    match kind {
        FileKind::Jpeg | FileKind::Png => {
            let format = if kind == FileKind::Png {
                ImageFormat::Png
            } else {
                ImageFormat::Jpeg
            };
            let (image, orientation) = decode_with_orientation(data, format)?;
            let mut exif = read_exif_container(data).unwrap_or_default();
            exif.orientation = Some(orientation);
            Ok(Loaded { image, exif })
        }
        FileKind::Raw => {
            let exif = read_raw_exif(data).unwrap_or_default();
            let mut image = decode_embedded_preview(data, preview)?;
            if let Some(o) = exif.orientation.and_then(Orientation::from_exif) {
                image.apply_orientation(o);
            }
            Ok(Loaded { image, exif })
        }
    }
}

/// Decodes an image and applies the orientation its own metadata declares. Returns the EXIF
/// orientation number that was applied.
fn decode_with_orientation(data: &[u8], format: ImageFormat) -> Result<(DynamicImage, u8)> {
    let mut decoder = ImageReader::with_format(Cursor::new(data), format).into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok((image, orientation.to_exif()))
}

/// Every embedded JPEG whose header we could read and decode: (offset, width, height).
pub fn embedded_jpeg_candidates(data: &[u8]) -> Vec<(usize, u32, u32)> {
    memchr::memmem::find_iter(data, b"\xFF\xD8\xFF")
        .filter_map(|pos| {
            let (w, h) = jpeg_frame_size(&data[pos..])?;
            // Rule out false positives in compressed sensor data.
            ((32..=20_000).contains(&w) && (32..=20_000).contains(&h)).then_some((pos, w, h))
        })
        .collect()
}

/// Walks a JPEG's marker segments to its start-of-frame and returns the frame size, but only
/// for baseline/progressive Huffman frames. Lossless frames (SOF3, used for Canon CR2 and
/// Nikon raw sensor data) and arithmetic-coded ones are rejected: we can't decode them, and a
/// CR2's raw strips would otherwise look like the biggest preview in the file.
pub fn jpeg_frame_size(jpeg: &[u8]) -> Option<(u32, u32)> {
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    // A handful of segments (APPn, DQT, DHT…) precede the frame; give up quickly otherwise.
    for _ in 0..64 {
        while *jpeg.get(i)? == 0xFF && *jpeg.get(i + 1)? == 0xFF {
            i += 1; // fill bytes
        }
        if *jpeg.get(i)? != 0xFF {
            return None;
        }
        let marker = *jpeg.get(i + 1)?;
        let len = usize::from(u16::from_be_bytes([*jpeg.get(i + 2)?, *jpeg.get(i + 3)?]));
        if len < 2 {
            return None;
        }
        match marker {
            0xC0..=0xC2 => {
                let h = u16::from_be_bytes([*jpeg.get(i + 5)?, *jpeg.get(i + 6)?]);
                let w = u16::from_be_bytes([*jpeg.get(i + 7)?, *jpeg.get(i + 8)?]);
                return Some((u32::from(w), u32::from(h)));
            }
            // Other frame types: lossless, hierarchical, arithmetic.
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return None,
            // Start of scan or end of image before any frame header.
            0xDA | 0xD9 => return None,
            _ => i += 2 + len,
        }
    }
    None
}

/// Orders candidates: smallest preview that is at least `PREFERRED_PREVIEW_EDGE` on its long
/// edge first, then the rest from largest to smallest.
pub fn rank_candidates(mut candidates: Vec<(usize, u32, u32)>) -> Vec<(usize, u32, u32)> {
    let area = |c: &(usize, u32, u32)| u64::from(c.1) * u64::from(c.2);
    let big_enough = |c: &(usize, u32, u32)| c.1.max(c.2) >= PREFERRED_PREVIEW_EDGE;
    candidates.sort_by(|a, b| match (big_enough(a), big_enough(b)) {
        (true, true) => area(a).cmp(&area(b)),
        (false, false) => area(b).cmp(&area(a)),
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
    });
    candidates
}

fn decode_embedded_preview(data: &[u8], preview: Preview) -> Result<DynamicImage> {
    let mut candidates = embedded_jpeg_candidates(data);
    match preview {
        Preview::Analysis => candidates = rank_candidates(candidates),
        Preview::Largest => {
            candidates.sort_by_key(|&(_, w, h)| std::cmp::Reverse(u64::from(w) * u64::from(h)));
        }
    }
    if candidates.is_empty() {
        bail!("no embedded preview found");
    }
    let mut last_err = None;
    for (pos, _, _) in candidates {
        match ImageReader::with_format(Cursor::new(&data[pos..]), ImageFormat::Jpeg).decode() {
            Ok(img) => return Ok(img),
            Err(e) => last_err = Some(e),
        }
    }
    Err(anyhow!(
        "could not decode any embedded preview: {}",
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}

fn read_exif_container(data: &[u8]) -> Option<ExifInfo> {
    let exif = exif::Reader::new()
        .read_from_container(&mut Cursor::new(data))
        .ok()?;
    Some(exif_info(&exif))
}

/// Whether `data` starts with a TIFF header (either byte order).
fn is_tiff(data: &[u8]) -> bool {
    data.starts_with(b"II*\0") || data.starts_with(b"MM\0*")
}

fn read_raw_exif(data: &[u8]) -> Option<ExifInfo> {
    if is_tiff(data) {
        return parse_tiff_exif(data);
    }
    // Canon CR3 (ISO BMFF): IFD0 lives in a `CMT1` box and the EXIF IFD in a `CMT2` box, each
    // a standalone TIFF structure.
    if data.len() > 12 && &data[4..8] == b"ftyp" {
        let mut info = ExifInfo::default();
        for name in [b"CMT1", b"CMT2"] {
            if let Some(tiff) = find_bmff_box(data, name)
                && let Some(part) = parse_tiff_exif(tiff)
            {
                info.orientation = info.orientation.or(part.orientation);
                info.capture_time = info.capture_time.or(part.capture_time);
            }
        }
        return Some(info);
    }
    None
}

fn find_bmff_box<'a>(data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    for pos in memchr::memmem::find_iter(data, name) {
        if pos < 4 {
            continue;
        }
        let size = u32::from_be_bytes(data[pos - 4..pos].try_into().ok()?) as usize;
        let start = pos + 4;
        let end = (pos - 4).checked_add(size)?;
        if size > 8 && end <= data.len() {
            let body = &data[start..end];
            if is_tiff(body) {
                return Some(body);
            }
        }
    }
    None
}

/// Reads EXIF from a bare TIFF structure, keeping whatever parses when part of it is broken
/// (RAW makers' IFDs often are).
fn parse_tiff_exif(tiff: &[u8]) -> Option<ExifInfo> {
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    let exif = match reader.read_raw(tiff.to_vec()) {
        Ok(e) => e,
        Err(e) => e.distill_partial_result(|_| {}).ok()?,
    };
    Some(exif_info(&exif))
}

const TAG_ORIENTATION: u16 = 0x0112;
const TAG_DATE_TIME: u16 = 0x0132;
const TAG_DATE_TIME_ORIGINAL: u16 = 0x9003;
const TAG_SUBSEC_TIME_ORIGINAL: u16 = 0x9291;

/// Fields are matched by tag number rather than `exif::Tag` because CR3 stores EXIF-IFD tags in
/// a TIFF structure of their own, where the parser files them under the primary IFD's context.
fn exif_info(exif: &exif::Exif) -> ExifInfo {
    let mut orientation = None;
    let mut original = None;
    let mut fallback = None;
    let mut subsec = None;
    for field in exif.fields() {
        if field.ifd_num != exif::In::PRIMARY {
            continue;
        }
        match field.tag.number() {
            TAG_ORIENTATION => {
                orientation = field
                    .value
                    .get_uint(0)
                    .and_then(|v| u8::try_from(v).ok())
                    .filter(|v| (1..=8).contains(v));
            }
            TAG_DATE_TIME_ORIGINAL => original = ascii(&field.value),
            TAG_DATE_TIME => fallback = ascii(&field.value),
            TAG_SUBSEC_TIME_ORIGINAL => subsec = ascii(&field.value),
            _ => {}
        }
    }
    let capture_time = original
        .or(fallback)
        .and_then(|s| parse_exif_datetime(&s, subsec.as_deref()));
    ExifInfo {
        orientation,
        capture_time,
    }
}

fn ascii(value: &exif::Value) -> Option<String> {
    match value {
        exif::Value::Ascii(parts) => parts
            .first()
            .map(|p| String::from_utf8_lossy(p).trim().to_string()),
        _ => None,
    }
}

/// Parses `YYYY:MM:DD HH:MM:SS` (plus optional sub-second digits) to seconds since 1970.
pub fn parse_exif_datetime(s: &str, subsec: Option<&str>) -> Option<f64> {
    let s = s.trim_end_matches('\0').trim();
    if s.len() < 19 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if y == 0 || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60
    {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    let mut t = (days * 86_400 + h * 3_600 + mi * 60 + sec) as f64;
    if let Some(sub) = subsec {
        let digits: String = sub
            .trim()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if !digits.is_empty()
            && let Ok(v) = digits.parse::<u64>()
        {
            t += v as f64 / 10f64.powi(digits.len() as i32);
        }
    }
    Some(t)
}

/// Formats seconds since 1970 (as produced by [`parse_exif_datetime`]) as
/// `YYYY-MM-DD HH:MM:SS.ss`.
pub fn format_capture_time(t: f64) -> String {
    let secs = t.floor() as i64;
    let frac = t - secs as f64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    let s = format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    );
    let hundredths = (frac * 100.0).round() as i64;
    if hundredths > 0 && hundredths < 100 {
        format!("{s}.{hundredths:02}")
    } else {
        s
    }
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn jpeg_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| Rgb([(x % 256) as u8, (y % 256) as u8, 90]));
        let mut out = Vec::new();
        DynamicImage::ImageRgb8(img)
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)
            .unwrap();
        out
    }

    #[test]
    fn kinds_by_extension() {
        assert_eq!(kind_for_path(Path::new("a.JPG")), Some(FileKind::Jpeg));
        assert_eq!(kind_for_path(Path::new("a.png")), Some(FileKind::Png));
        for ext in ["ARW", "cr2", "CR3", "nef", "NRW", "sr2", "srf", "crw"] {
            assert_eq!(
                kind_for_path(Path::new(&format!("x.{ext}"))),
                Some(FileKind::Raw)
            );
        }
        assert_eq!(kind_for_path(Path::new("a.xmp")), None);
        assert_eq!(kind_for_path(Path::new("noext")), None);
    }

    #[test]
    fn exif_datetime_parsing() {
        assert_eq!(parse_exif_datetime("1970:01:01 00:00:00", None), Some(0.0));
        assert_eq!(
            parse_exif_datetime("2000:03:01 00:00:01", None),
            Some(951_868_801.0)
        );
        let t = parse_exif_datetime("2024:05:01 13:22:10", Some("25")).unwrap();
        assert!((t.fract() - 0.25).abs() < 1e-6);
        assert_eq!(parse_exif_datetime("    :  :     :  :  ", None), None);
        assert_eq!(parse_exif_datetime("garbage", None), None);
        assert_eq!(format_capture_time(t), "2024-05-01 13:22:10.25");
        assert_eq!(format_capture_time(0.0), "1970-01-01 00:00:00");
    }

    #[test]
    fn finds_largest_useful_preview_in_fake_raw() {
        // A fake RAW: TIFF-ish header, a tiny thumbnail, noise, a big preview, and a fake marker.
        let mut raw = b"II*\0\x08\0\0\0".to_vec();
        raw.extend(vec![0u8; 100]);
        raw.extend(jpeg_bytes(160, 120));
        raw.extend(b"\xFF\xD8\xFF\x00garbage-not-a-jpeg");
        // A lossless (SOF3) "raw strip" that is bigger than everything else.
        raw.extend(
            b"\xFF\xD8\xFF\xC4\x00\x04\x00\x00\xFF\xC3\x00\x0B\x0E\x11\x00\x1A\x00\x01\x01\x11\x00",
        );
        raw.extend(vec![7u8; 5000]);
        raw.extend(jpeg_bytes(1200, 800));
        raw.extend(jpeg_bytes(2400, 1600));
        let ranked = rank_candidates(embedded_jpeg_candidates(&raw));
        let dims: Vec<_> = ranked.iter().map(|c| (c.1, c.2)).collect();
        assert_eq!(dims, vec![(1200, 800), (2400, 1600), (160, 120)]);

        let size = |preview| {
            let image = load_bytes(FileKind::Raw, &raw, preview).unwrap().image;
            (image.width(), image.height())
        };
        assert_eq!(size(Preview::Analysis), (1200, 800));
        assert_eq!(size(Preview::Largest), (2400, 1600));
    }

    #[test]
    fn raw_without_preview_is_an_error() {
        assert!(load_bytes(FileKind::Raw, &[0u8; 4096], Preview::Analysis).is_err());
    }

    #[test]
    fn decodes_plain_jpeg_and_png() {
        let j = load_bytes(FileKind::Jpeg, &jpeg_bytes(64, 48), Preview::Analysis).unwrap();
        assert_eq!((j.image.width(), j.image.height()), (64, 48));
        let mut png = Vec::new();
        DynamicImage::ImageRgb8(RgbImage::new(10, 20))
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        let p = load_bytes(FileKind::Png, &png, Preview::Largest).unwrap();
        assert_eq!((p.image.width(), p.image.height()), (10, 20));
    }
}
