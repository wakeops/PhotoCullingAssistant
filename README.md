<p align="center">
    <img alt="Photo Culling Assistant" src="assets/logo-text.svg" height="150" >
</p>

---

[![GitHub Workflow Status](https://img.shields.io/github/actions/workflow/status/wakeops/photocullingassistant/build-test.yml?branch=main&style=for-the-badge)](https://github.com/wakeops/photocullingassistant/actions/workflows/build-test.yml)
[![Latest Release](https://img.shields.io/github/v/release/wakeops/photocullingassistant?style=for-the-badge)](https://github.com/wakeops/photocullingassistant/releases/latest)
[![MIT License](https://img.shields.io/badge/License-MIT-green?style=for-the-badge)](LICENSE)

# Photo Culling Assistant

A cross-platform desktop app, written in Rust with [egui](https://github.com/emilk/egui), for the
first pass through a shoot. Point it at a folder and it shows every photo as a thumbnail, groups
burst sequences and look-alike shots together, and flags technical problems (blur, blown highlights, crushed shadows,
bad exposure, low contrast) so you can see what's wrong at a glance. Mark the rejects, then
write the decisions to darktable's sidecars.

Supported files: JPEG, PNG, and RAW from Sony (`ARW`, `SR2`, `SRF`), Canon (`CR3`, `CR2`,
`CRW`) and Nikon (`NEF`, `NRW`). RAW files aren't demosaiced: the app uses the camera-rendered
JPEG preview every one of these formats embeds, which is what you saw on the camera's screen
and is fast to read.

## Using it

1. **Browse…** to a folder (or drop one onto the window, or pass it on the command line).
2. The grid shows every photo in capture order (EXIF time, then file name).
   - A **blue border labelled "Burst N"** surrounds photos taken in quick succession that look
     alike. Bursts wrap across rows like the rest of the grid.
   - **Labels under each thumbnail** call out problems: *Blurry*, *Blown highlights*, *Crushed
     shadows*, *Underexposed*, *Overexposed*, *Low contrast*. Hover a thumbnail for the
     measurements behind them.
3. The tabs above the grid switch views:
   - **All** — every photo, with bursts outlined in place.
   - **Bursts** — only photos that belong to a burst, as one grid per burst under a
     "Burst N" header.
   - **Similar** — only photos that look like others in the folder, wherever they were taken
     (for example the same composition reshot ten minutes later), as one grid per group under a
     "Similar N" header.
4. Click the **red ×** on a thumbnail to mark it for culling. Culled photos are dimmed and the ×
   becomes an **undo arrow** that restores them.
5. The **eye** button (top right) hides group designators (the burst borders in **All**), issue labels, file names, or culled
   photos. The slider next to it sets the thumbnail size.
6. The **menu** button (☰) → **Write to sidecar** → **darktable** writes darktable XMP sidecars.

### How photos are judged

The analysis runs on the preview scaled to 768 px on its long edge:

| Label | Rule |
| --- | --- |
| Blurry | The sharpest few tiles of a 6×6 grid have a Laplacian variance under 150. Only the best tiles count, so a sharp subject against a soft background passes. |
| Blown highlights | More than 3% of pixels have a channel at 253 or above. |
| Crushed shadows | More than 5% of pixels have every channel at 4 or below. |
| Underexposed / Overexposed | Mean brightness below 45 / above 205 (of 255). |
| Low contrast | Brightness standard deviation below 22. |

Bursts are neighbouring photos (in capture order) whose 64-bit difference hashes are close: up
to 24 bits apart when taken within 1 s of each other, up to 14 bits within 3 s, and up to 10
bits when there's no capture time to go on.

Similar groups compare every photo with every other one, regardless of time: photos whose
hashes are at most 10 bits apart are grouped, and the grouping is transitive (if A looks like B
and B like C, all three are in one group). A burst usually also appears as a similar group.

These are heuristics. The thresholds live in `src/analysis.rs`, `src/bursts.rs` and `src/similar.rs`.

## Sidecar files

### The app's own sidecar

On the first successful load the app writes `.photocullingassistant.json` into the photo
folder. For every photo it stores the file's size and modification time, the cached thumbnail
(base64 JPEG), capture time, perceptual hash, the quality measurements, and the cull decision.

When the folder is opened again:

- photos whose size and modification time still match are **not processed again**;
- new or changed photos are processed, and entries for photos that no longer exist are removed;
- the sidecar is written **once, after all processing**, not per photo.

Cull decisions are saved to it a couple of seconds after you change them, and when the app
closes. If the folder isn't writable the app still works, but has to process the folder again
next time. If the file is unreadable it is copied to `.photocullingassistant.json.bak` and
rebuilt.

### darktable

**Write to sidecar → darktable** writes darktable's own sidecar, `<file name>.xmp`
(for example `IMG_0001.CR3.xmp`), next to each photo:

- **Culled** photos are marked **rejected** (`xmp:Rating="-1"`). If the photo already has a
  darktable sidecar, only its rating is changed; your edit history and other metadata are left
  untouched. If not, a minimal sidecar is created that still lets darktable apply its default
  processing on import.
- **Photos that aren't culled** are only touched if their sidecar still says rejected (for
  example, after you undo a cull), in which case the rating goes back to 1 star, darktable's
  default. No sidecar is created for them.

darktable reads sidecars when it imports images. For a film roll you've already imported,
enable *look for updated XMP files on startup* in darktable's storage preferences, or use
*selected image[s] → history stack → load sidecar file*.

## Project layout

```
├── src/
│   ├── main.rs        Entry point: window setup, optional folder argument
│   ├── app.rs         egui UI: welcome screen, progress, toolbar, tabs, drop-downs, grids
│   ├── layout.rs      Grid geometry and the outline traced around a (wrapping) burst
│   ├── icons.rs       Icons painted with egui shapes (eye, menu, cull ×, undo arrow)
│   ├── library.rs     Folder loading: reconcile sidecar, parallel processing, one bulk save
│   ├── decode.rs      JPEG/PNG decoding, embedded RAW previews, EXIF orientation and time
│   ├── analysis.rs    Quality metrics, issue thresholds, difference hash, thumbnails
│   ├── bursts.rs      Burst grouping
│   ├── similar.rs     Similar-photo grouping across the whole folder
│   ├── sidecar.rs     The app's `.photocullingassistant.json`
│   ├── darktable.rs   darktable XMP reading and writing
│   └── scan.rs        Listing supported files
└── assets/            Logo and icon
```

## Building

Requires a stable Rust toolchain (1.88 or newer).

```
cargo build --release
cargo test
```

Run it with:

```
cargo run --release -- [folder]
```

On Linux the folder picker uses the XDG desktop portal (`xdg-desktop-portal` and a backend for
your desktop, installed by default on GNOME and KDE), and the window needs X11 or Wayland with
OpenGL. No GTK development packages are needed to build.

## CI/CD

- **`.github/workflows/build-test.yml`** — checks formatting, runs clippy, builds, and runs the
  tests on Linux, Windows and macOS for every PR and push to `main`.
- **`.github/workflows/release.yml`** — on a `v*.*.*` tag push, re-runs the same build+test
  gate on each platform, builds release binaries stamped with the tag's version, packages them
  (`.tar.gz` for Linux and macOS, `.zip` for Windows), and attaches them to a GitHub Release
  with generated release notes.

## Known gaps (not yet implemented)

- **Other editors' sidecars** — only darktable is supported in *Write to sidecar* for now.
- **Full-size preview / comparison view** — culling happens from the grid; there's no loupe or
  side-by-side burst comparison yet.
- **Keyboard culling** — everything is mouse-driven.
- **Installers / signed bundles** — releases are plain archives; the macOS build is an unsigned
  binary rather than an `.app`.
- **Other RAW formats** (Fujifilm, Olympus, Panasonic, DNG) — not in the supported list yet,
  although most embed previews the same way.

---

<p align="center">
    <img alt="Photo Culling Assistant Icon" src="assets/icon.svg" height="150" >
</p>
