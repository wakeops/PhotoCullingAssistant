<p>
    <img alt="Photo Culling Assistant" src="assets/logo-text.svg" height="150" >
</p>

---

[![GitHub Workflow Status](https://img.shields.io/github/actions/workflow/status/wakeops/photocullingassistant/build-test.yml?branch=main&style=for-the-badge)](https://github.com/wakeops/photocullingassistant/actions/workflows/build-test.yml)
[![CodeQL](https://img.shields.io/github/actions/workflow/status/wakeops/photocullingassistant/codeql.yml?branch=main&label=CodeQL&style=for-the-badge)](https://github.com/wakeops/photocullingassistant/actions/workflows/codeql.yml)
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
   - **Labels under each thumbnail** call out problems: *Blurry*, *Blown highlights*, *Crushed
     shadows*, *Underexposed*, *Overexposed*, *Low contrast*. Hover a thumbnail for the
     measurements behind them.
3. The tabs above the grid switch views:
   - **All** — every photo.
   - **Bursts** — only photos that belong to a burst, as one grid per burst under a
     "Burst N" header.
   - **Similar** — only photos that look like others in the folder, wherever they were taken
     (for example the same composition reshot ten minutes later), as one grid per group under a
     "Similar N" header.

   In **Bursts** and **Similar**, the **⋯** button at the right end of the tab bar sorts the
   photos within each group, best first: by **quality score** (see below) or by a single
   aspect (**Sharpness**, **Highlights**, **Shadows**, **Exposure**, **Contrast**). Photos that
   couldn't be measured go last. The default is capture order, and the choice is remembered
   between sessions.
4. Hover over a thumbnail and click the **red ×** in its corner to mark it for culling. Culled
   photos are dimmed, and hovering over one shows an **undo arrow** that restores it.
5. Double-click a thumbnail, or press Space, to see the photo **large**. Click it (or press
   Z) to zoom to 100% at that spot, drag to pan, and scroll to zoom. The zoom and position stay
   put as you go from photo to photo, so you can compare focus across a burst. It shows the largest
   preview the file has; some RAW files embed only a reduced-size one, so the corner of the view
   gives the size in pixels. 100% means one preview pixel per screen pixel.
6. To **compare** photos side by side, select two to eight of them and press C or **Compare**,
   at the right end of the tab bar. Ctrl+click (Cmd+click on macOS) adds or removes a photo, and
   Shift+click selects everything from the current photo to that one. The selection is kept when you change tabs.
   All the photos zoom and pan together. Each has its own cull button, and the
   shortcuts below work on the one outlined in blue. If they don't all fit in memory at full
   size, the corner of each says *reduced detail*.
7. The **eye** button (top right) hides issue labels, file names, or culled
   photos. The slider next to it sets the thumbnail size.
8. The **menu** button (☰) → **Write to sidecar** → **darktable** writes darktable XMP sidecars.
9. The **menu** button (☰) → **Settings…** opens the settings dialog (see below).

### Keyboard

Shortcuts act on the current photo, outlined in blue. Click a photo or press an arrow key to
choose one. They work in the grid, the large view and the comparison, and are also listed under
**☰ → Keyboard shortcuts**.

| Key | Action |
| --- | --- |
| ← / → | Previous / next photo |
| ↑ / ↓ | Row above / below (grid and comparison) |
| Page Up / Page Down | Previous / next group in Bursts and Similar; a page in All |
| Home / End | First / last photo |
| X or Delete | Mark for culling and go to the next photo |
| U | Restore (un-cull) |
| Ctrl+Z (Cmd+Z on macOS) | Undo the last cull or restore, made with the keyboard or the mouse, and go to that photo. Press again to go further back, as far as when the folder was opened |
| Space or Enter | Open / close the large view |
| S | Select / deselect for comparing |
| C | Compare the selected photos / close the comparison |
| Z | Switch between 100% and the whole photo (large view and comparison) |
| Esc | Close the large view or comparison, or clear the selection |

### Settings

The settings dialog has a tree of pages on the left and the selected page on the right:

- **Quality tags → Sharpness / Exposure / Contrast** — turn each label on or off and set its
  threshold with a slider.
- **Grouping → Bursts** — the maximum time between frames and how different consecutive frames
  may look.
- **Grouping → Similar photos** — how sensitive similar-photo detection is.
- **Sorting → Quality score** — which aspects make up the quality score and their weights.

Changes are only a draft until you press **Done**; **Cancel** (or Escape) discards
them. Saving changed settings re-labels and re-groups the open folder from the measurements
already stored in the app sidecar, so no photo is processed again, and nothing at all happens
if the values are the same as before. **Restore defaults** resets the current page's
draft.

Settings are remembered between sessions, in the app's data directory (`app.ron` under
`~/.local/share/photo-culling-assistant` on Linux, `%APPDATA%\photo-culling-assistant\data` on
Windows, `~/Library/Application Support/photo-culling-assistant` on macOS).

### How photos are judged

The analysis runs on the preview scaled to 768 px on its long edge. The defaults below can all
be changed in Settings:

| Label | Default rule |
| --- | --- |
| Blurry | The sharpest few tiles of a 6×6 grid have a Laplacian variance under 150. Only the best tiles count, so a sharp subject against a soft background passes. |
| Blown highlights | More than 3% of pixels have a channel at 253 or above. |
| Crushed shadows | More than 5% of pixels have every channel at 4 or below. |
| Underexposed / Overexposed | Mean brightness below 45 / above 205 (of 255). |
| Low contrast | Brightness standard deviation below 22. |

Bursts are neighbouring photos (in capture order) whose 64-bit difference hashes are close. By
default that means up to 24 bits apart when taken within 1 s of each other, or up to 14 bits
within 3 s. When the camera was turned between landscape and portrait, the hashes can't match,
so neighbours join on time alone: within 5 s by default. Photos with no capture time join only
when their hashes are at most 10 bits apart.

Similar groups compare only the images, every photo with every other one, never capture
times. Each photo's cached thumbnail is reduced to a 16×16 copy. Two photos of the same
orientation are lined up at small offsets (up to about 6% of the frame), so a slightly
reframed shot still matches. At the best fit they must be close in layout (the pattern of light
and dark), in colour (after removing any overall exposure or white-balance shift), in that
overall shift, and in contrast. Matching photos are merged closest first, and two groups merge
only when at least half the pairs between them match, so a run of look-alikes doesn't chain into
one huge group. The sensitivity (1-10, default 5) loosens every limit. A burst usually also
appears as a similar group.

### Quality score

Each photo gets a score from 0 to 100, shown in its tooltip and used for sorting groups. Every
aspect is first scored from 0 to 1 against the matching label's threshold, so a photo exactly
at a threshold gets 0.5 for that aspect:

| Aspect | Scores 1 | Scores 0 |
| --- | --- | --- |
| Sharpness | 4× the Blurry threshold or more (on a log scale) | ¼ of it or less |
| Highlights | No clipped white | Twice the Blown highlights limit or more |
| Shadows | No crushed black | Twice the Crushed shadows limit or more |
| Exposure | Brightness midway between the Underexposed and Overexposed limits | Twice as far from the middle as either limit |
| Contrast | Twice the Low contrast threshold or more | No contrast |

The score is the weighted average of the included aspects. By default all five are included,
weighted 4 (sharpness), 2 (highlights), 1 (shadows), 2 (exposure) and 1 (contrast).

These are heuristics; the defaults live in `src/settings.rs` and `src/quality.rs`.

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
  example, after you undo a cull), in which case the rejection is cleared and the photo is left
  unrated (no stars). No sidecar is created for them.

darktable reads sidecars when it imports images. For a film roll you've already imported,
enable *look for updated XMP files on startup* in darktable's storage preferences, or use
*selected image[s] → history stack → load sidecar file*.

## Project layout

```
├── src/
│   ├── main.rs        Entry point: window setup, optional folder argument
│   ├── library.rs     Folder loading: reconcile sidecar, parallel processing, one bulk save
│   ├── scan.rs        Listing supported files
│   ├── decode.rs      JPEG/PNG decoding, embedded RAW previews, EXIF orientation and time
│   ├── analysis.rs    Quality metrics, difference hash, thumbnails
│   ├── settings.rs    User settings: quality thresholds, burst tolerances, similarity sensitivity
│   ├── quality.rs     Per-aspect scores and the weighted quality score
│   ├── bursts.rs      Burst grouping
│   ├── similar.rs     Similar-photo grouping across the whole folder
│   ├── sidecar.rs     The app's `.photocullingassistant.json`
│   ├── darktable.rs   darktable XMP reading and writing
│   ├── fsutil.rs      Atomic writes and path helpers
│   └── ui/            egui front end
│       ├── mod.rs              App state, screens, toolbar, menus, tabs
│       ├── grid.rs             Tabs' sections and the virtualized grid
│       ├── tile.rs             One thumbnail tile: image, name, issue chips, cull button
│       ├── loupe.rs            The large view of one photo and its toolbar
│       ├── compare.rs          Selected photos side by side
│       ├── photo_view.rs       Zooming, panning and drawing, shared by both views
│       ├── full_images.rs      Full-size images for both views, loaded in the background
│       ├── selection.rs        The photos selected for comparing
│       ├── cursor.rs           The current photo and how the keyboard moves it
│       ├── keys.rs             Keyboard shortcuts
│       ├── layout.rs           Grid geometry: columns, tile positions, visible rows
│       ├── textures.rs         Thumbnail texture cache
│       ├── settings_dialog.rs  The Settings dialog
│       ├── widgets.rs          Tab buttons and group headers
│       ├── icons.rs            Icons painted with egui shapes, window icon
│       ├── saver.rs            Background app-sidecar saves
│       └── toasts.rs           Notifications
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

- **`.github/workflows/build-test.yml`** — checks formatting and runs clippy on Linux, and runs
  the tests on Linux, Windows and macOS, for every PR and push to `main`. A newer push cancels
  the run it replaces.
- **`.github/workflows/release.yml`** — on a `v*.*.*` tag push, re-runs the same build+test
  gate on each platform, builds release binaries stamped with the tag's version, packages them
  (`.tar.gz` for Linux and macOS, `.zip` for Windows), and attaches them to a GitHub Release
  with generated release notes.
- **`.github/workflows/codeql.yml`** — CodeQL code scanning of the Rust code and the workflows,
  on every PR, push to `main`, and weekly. Results appear under the repository's
  **Security → Code scanning**.
- **`.github/dependabot.yml`** — Dependabot update PRs every Monday for Cargo crates (compatible
  updates grouped into one PR, major updates separately) and for the GitHub Actions used here.
- **`.github/workflows/dependabot-auto-merge.yml`** — approves Dependabot PRs and turns on auto-merge for them, so
  GitHub squash-merges each one once the checks `main` requires pass; a PR that fails stays open
  for a person to look at.

## Known gaps (not yet implemented)

- **Other editors' sidecars** — only darktable is supported in *Write to sidecar* for now.
- **Installers / signed bundles** — releases are plain archives; the macOS build is an unsigned
  binary rather than an `.app`.
- **Other RAW formats** (Fujifilm, Olympus, Panasonic, DNG) — not in the supported list yet,
  although most embed previews the same way.

---

<p align="center">
    <img alt="Photo Culling Assistant Icon" src="assets/icon.svg" height="150" >
</p>
