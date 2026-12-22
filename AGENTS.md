# AGENTS.md

Notes for coding agents working on Photo Culling Assistant. `README.md` covers the app for
users; this file covers how the code fits together and the rules that aren't obvious from it.

## What the app does

A Rust desktop app (eframe/egui) for culling a folder of photos. It:

- shows JPEG, PNG and Sony/Canon/Nikon RAW files as a thumbnail grid;
- labels technical problems (blurry, blown highlights, crushed shadows and so on);
- groups bursts and similar photos;
- lets the user mark photos as culled;
- writes those decisions to darktable XMP sidecars.

Results are cached in the app's own sidecar in each folder, so a photo is only processed again
when its file changes.

## Commands

CI (`.github/workflows/build-test.yml`) runs `fmt` and `clippy` once on Linux, and the tests on
Linux, Windows and macOS. Run these before committing:

```
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

- **Toolchain:** edition 2024, minimum Rust 1.88. The code uses let-chains
  (`if let … && …`).
- **Lockfile:** `Cargo.lock` is committed and every command uses `--locked`. If you change
  dependencies, update the lockfile in the same commit.
- **Dev builds:** they compile dependencies with `opt-level = 3`, so image decoding in tests
  isn't painfully slow.
- **Other workflows:** `codeql.yml` runs CodeQL on the Rust code and the workflows (no build
  needed). `.github/dependabot.yml` opens weekly update PRs for crates and actions, and
  `dependabot-auto-merge.yml` approves them and turns on GitHub auto-merge for them, so each is squash-merged once
  the checks the `main` ruleset requires pass. It triggers on `workflow_run` (when Build & Test
  is requested) so it isn't listed as a check on PRs; it therefore runs from the copy on `main`,
  and renaming the Build & Test workflow means updating its trigger. A major egui/eframe update usually fails to build
  and is left open: it needs code changes (see the egui notes below).
- **Required checks:** the `main` ruleset requires `lint`, `build (ubuntu-latest)`,
  `build (windows-latest)`, `build (macos-latest)` and CodeQL results. Renaming a job in
  `build-test.yml` changes its check name, and PRs then can't merge until the ruleset is updated.
- **Release profile:** PR CI never builds with it (thin LTO, one codegen unit, so it's slow).
  `.github/workflows/release.yml` does: it runs when a `v*.*.*` tag is pushed, tests with
  `--release`, then sets the crate version from the tag, so don't bump `Cargo.toml` by hand
  for a release.

## Layout

The library crate is `photo_culling_assistant` (`src/lib.rs`). The binary
`photo-culling-assistant` (`src/main.rs`) sets up the window and accepts an optional folder
argument.

Core modules don't use egui and all have unit tests:

| Module | Responsibility |
|---|---|
| `scan.rs` | Lists supported files directly in a folder. Not recursive; skips hidden files, including macOS `._*` files. |
| `decode.rs` | Decodes images. RAW files are never demosaiced: it finds the camera's embedded JPEG previews by searching for SOI markers and reading each one's SOF header. `Preview` picks which one: `Analysis` (smallest that's big enough) or `Largest` (for the loupe). It also reads EXIF orientation and capture time, including from CR3's CMT1/CMT2 boxes. |
| `analysis.rs` | Computes `Metrics` (sharpness, clipping, brightness, contrast), a 64-bit dHash and a 360 px JPEG thumbnail, all from a 768 px copy of the image. Also defines `Issue`, with each issue's label and colour. |
| `settings.rs` | `Settings` (quality thresholds, burst tolerances, similar sensitivity 1-10). `QualitySettings::issues` turns metrics into issues. |
| `quality.rs` | `Aspect` (sharpness, highlights, shadows, exposure, contrast) scored 0-1 against the matching tag threshold (0.5 at the threshold); `ScoreSettings` (include + weight 1-10 per aspect); `Quality` holds a photo's aspect scores and its 0-100 weighted score. |
| `bursts.rs` | Burst grouping: links neighbours in capture order by time gap and hash distance. |
| `similar.rs` | Similar grouping. Image-only: never uses capture times (the user decided this). `Signature` (a 16×16 copy) is computed from the cached thumbnail when a folder opens, so it needs no reprocessing. Pairs are aligned at offsets of up to one cell, then must be within limits on layout, colour (minus the overall shift), exposure (the shift) and contrast. Groups merge closest first with average linkage (at least half the cross pairs match), which stops look-alikes chaining into huge groups. The dHash is now used only for bursts. |
| `sidecar.rs` | The app sidecar `.photocullingassistant.json`: load, `reconcile`, atomic save, and a `.bak` copy when the file can't be read. |
| `library.rs` | Opens a folder in the background: reconcile, process files in parallel (a rayon pool capped at 8 workers), one bulk save. Then builds `Library`, which holds the photos plus burst and similar groups. `apply_settings` re-derives issues, quality scores and groups. |
| `darktable.rs` | Reads and writes darktable `<file>.<ext>.xmp`. `plan` decides what to change, `write_all` applies it. |
| `fsutil.rs` | `with_suffix`, `display_name`, `write_atomic` (write a temporary file, then rename it). |

The UI lives in `src/ui/`:

| Module | Responsibility |
|---|---|
| `mod.rs` | `App`: screens (Welcome, Loading, Ready), toolbar, eye and hamburger menus, tabs, polling background jobs, and the tab bar's ⋯ sort menu (grouped tabs only), and persistence through eframe storage (keys `"settings"` and `"group_sort"`). |
| `grid.rs` | `Tab` (All, Bursts, Similar) and `GroupSort` (order within each group: capture order, quality score or one aspect, best first, unscored last); builds the sections for a tab; draws the grid, only the visible tiles. |
| `tile.rs` | One tile: image, name, issue chips and the cull/undo button (drawn only while the pointer is over the tile). `cell_size` must stay in step with how the tile is drawn. |
| `loupe.rs` | The large view of the current photo, shown instead of the toolbar, tabs and grid while `App::loupe` is `Some`. Can be open on top of the comparison. |
| `compare.rs` | The comparison of the selected photos (up to `MAX_PHOTOS`), while `App::compare` is `Some`: tiling, captions, and the memory each image may take. |
| `photo_view.rs` | `PhotoView`, used by both of those: draws one or more `Pane`s sharing one `Zoom` (scale and centre, kept from photo to photo). `View` is the pure geometry. Shows the thumbnail until the full-size image has loaded. |
| `selection.rs` | `Selection`: the photos selected in the grid. Kept across tabs. |
| `full_images.rs` | Full-size textures: decodes on background threads (at most 2 at once). `update` keeps the current photo and its neighbours within a memory budget (loupe); `keep` keeps a fixed set (comparison). Images over the GPU's or `max_bytes` limit are shrunk. |
| `cursor.rs` | `Cursor`: the current photo, and where each `Move` takes it through the sections on screen. `App::sections` supplies those: the tab's, or one holding the compared photos. |
| `keys.rs` | `Command` and `Move`, the key bindings, and the `HELP` list shown in the menu. |
| `layout.rs` | `Grid` geometry: fitting columns, cell rectangles, visible range. |
| `textures.rs` | Texture cache with a per-frame decode budget and eviction of the least recently used textures. |
| `settings_dialog.rs` | The Settings modal. It edits a draft copy of the settings, and `show` returns new settings only when Done is pressed and something actually changed. |
| `saver.rs` | Saves the app sidecar in the background; a newer save is never overwritten by an older one. |
| `toasts.rs` and `widgets.rs` | Notifications, tab buttons and section headers. |
| `icons.rs` | Icons painted with egui shapes, plus the window icon (generated in code; it matches `assets/icon.svg`). |

## Data flow

1. **Open a folder.** `library::spawn_load` runs `scan::list` and `sidecar::load`, then
   `sidecar::reconcile`:
   - entries for files that are gone are dropped;
   - files that are new or changed, or were processed by an older `ANALYSIS_VERSION`, go into
     `to_process`.
2. **Process and save.** `process_file` runs on each file to process. It never fails: problems
   are stored in `Entry::error`, so a broken file isn't retried until it changes. The sidecar
   is then saved once, and only if something changed.
3. **Build the library.** `Library::from_sidecar` sorts photos by capture time (falling back to
   modification time), then by name, and calls `apply_settings`.
4. **Cull.** `Library::set_culled` updates both `Photo` and the sidecar entry, and records the
   change for `undo_cull`. The history lasts until another folder is opened. The UI autosaves 2 s
   after the last change, and again on exit.
5. **Write darktable sidecars.** This runs `darktable::write_all` on a background thread and
   reports the result in a toast.

## Rules to keep

- **Settings never cause reprocessing.** Thresholds and tolerances apply to stored metrics
  through `Library::apply_settings`. They're applied only when the user presses Done with
  changed settings, never while sliders move.
- **Bump `analysis::ANALYSIS_VERSION`** whenever the way a stored metric, hash or thumbnail is
  computed changes; that makes every folder reprocess. Changing a threshold default doesn't
  need a bump.
- **The sidecar format is versioned by `sidecar::FORMAT_VERSION`.** New `Entry` fields need
  `#[serde(default)]` so older sidecars still load. Entries are keyed by file name, not path,
  so a folder can be moved.
- **Settings structs use `#[serde(default)]`**, so settings saved by an older version keep
  loading when fields are added.
- **darktable behaviour is deliberate:**
  - culled → `xmp:Rating="-1"` (rejected);
  - un-culled with an existing rating of -1 → `0` (unrated, not 1 star);
  - an un-culled photo with no XMP gets no XMP created.
  - Existing XMPs are edited in place with regexes so their edit history is kept; never
    regenerate them.
  - Do not add "restore the previous rating": this was considered and declined.
- **All file writes the app makes are atomic** (`fsutil::write_atomic`).
- **Tile ids** include the tab (`id_salt`) because the same photo can appear in more than one
  view.
- **Sorting applies within groups only.** Group order (Burst 1, 2, …) and the All tab stay in
  capture order. Sorting is stable, so ties keep capture order.
- **The All tab shows no burst borders or labels.** Groups are shown only in the Bursts and
  Similar tabs, as one titled grid per group.

- **Keyboard commands act only on a photo the user can see** (in the current tab and not
  hidden), except undo, which shows a toast if its photo isn't in view. Only moves repeat while a key is held, so a held X never culls a run of photos.
- **Selecting is only for comparing.** Culling always acts on the current photo, never on the
  whole selection.
- **Full-size images are never cached on disk**; they're decoded again when needed.

## egui notes

The app uses egui/eframe 0.38. Its API differs from many examples online:

- the app implements `App::ui(&mut self, ui, frame)`;
- panels are shown with `egui::Panel::top(..).show(ui, ..)` and
  `CentralPanel::default().show(ui, ..)`;
- menus use `Popup::menu(&response)`;
- use `Id::unique`, not the deprecated `Id::new`;
- use `ctx.global_style()` and `TextureHandle::resolution_vec2()`.

When a widget sits on top of another, the lower one's `hovered()` can be false; use
`contains_pointer()` when you mean "the pointer is inside this rectangle".

The default fonts lack many symbols (including arrows such as ← and ▶), which show up as
empty boxes. Use words or paint an icon in `icons.rs`.

The UI follows an action pattern: drawing code pushes `Action`s, which are applied after the
frame is drawn. This keeps borrows simple; add new UI commands the same way.

## Testing

- **Unit tests** sit next to the code in each module. Tests that touch the filesystem use
  `tempfile`. `library::tests` runs a full open, reopen and prune cycle on generated JPEGs.
- **Calibration:** the default blur threshold (150) was calibrated on real camera previews.
  If you change how sharpness is measured, recalibrate it with real RAW files and bump
  `ANALYSIS_VERSION`.
- **Checking the UI in a headless Linux environment:** run the release binary under Xvfb with
  `LIBGL_ALWAYS_SOFTWARE=1` (it needs `libxkbcommon-x11-0`). Drive it with `xdotool` and take
  screenshots with ImageMagick's `import`. There's no window manager, so run
  `xdotool windowfocus` on the window first or it gets no key presses. Pass a folder path as the first argument to skip the
  folder picker.

## Repository conventions

- Commit to a feature branch and open a pull request to `main`; don't push to `main` directly.
- Keep `README.md` up to date (its project layout section especially) when you add modules or
  change user-visible behaviour.
- The licence is MIT (`LICENSE`).
