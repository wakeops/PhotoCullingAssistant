//! The egui application: welcome screen, loading progress, and the thumbnail grid.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, FontId, Id, Layout, Popup, PopupCloseBehavior, Pos2,
    Rect, RectAlign, RichText, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2,
};

use crate::analysis::Issue;
use crate::darktable;
use crate::icons;
use crate::layout::Grid;
use crate::library::{self, Library, LoadJob, Photo, Stage};
use crate::settings::Settings;
use crate::settings_ui::{SettingsDialog, Stats};
use crate::sidecar::{self, Sidecar};

const ACCENT_BLUE: Color32 = Color32::from_rgb(52, 132, 255);
const GAP: f32 = 18.0;
const MARGIN: f32 = 16.0;
const TILE_PAD: f32 = 8.0;
const CHIP_HEIGHT: f32 = 17.0;
const CHIP_ROWS: usize = 2;
const CULLED_OPACITY: f32 = 0.3;
/// Save cull changes to the app sidecar this long after the last one.
const AUTOSAVE_DELAY: Duration = Duration::from_secs(2);
/// Time per frame spent turning cached thumbnails into textures.
const TEXTURE_BUDGET: Duration = Duration::from_millis(12);
const MAX_TEXTURES: usize = 600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewOptions {
    pub hide_issues: bool,
    pub hide_culled: bool,
    pub hide_names: bool,
}

impl ViewOptions {
    fn any(&self) -> bool {
        self.hide_issues || self.hide_culled || self.hide_names
    }
}

enum Screen {
    Welcome,
    Loading(LoadJob),
    Ready(Library),
}

struct Texture {
    /// `None` when the thumbnail couldn't be decoded.
    handle: Option<TextureHandle>,
    last_used: u64,
}

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

/// Writes app-sidecar snapshots on background threads, never letting an older snapshot
/// overwrite a newer one.
#[derive(Clone, Default)]
struct Saver {
    generation: Arc<AtomicU64>,
    written: Arc<Mutex<u64>>,
    error: Arc<Mutex<Option<String>>>,
}

impl Saver {
    fn save_async(&self, folder: PathBuf, sidecar: Sidecar) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let this = self.clone();
        std::thread::spawn(move || this.save(generation, &folder, &sidecar));
    }

    fn save_now(&self, folder: PathBuf, sidecar: Sidecar) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.save(generation, &folder, &sidecar);
    }

    fn save(&self, generation: u64, folder: &std::path::Path, sidecar: &Sidecar) {
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        if *written > generation {
            return;
        }
        match sidecar::save(folder, sidecar) {
            Ok(()) => *written = generation,
            Err(e) => {
                *self.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!(
                    "Couldn't save cull decisions to the app sidecar: {e:#}"
                ));
            }
        }
    }

    fn take_error(&self) -> Option<String> {
        self.error.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// Which photos the grid shows and how they're grouped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    All,
    Bursts,
    Similar,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::All => "All",
            Tab::Bursts => "Bursts",
            Tab::Similar => "Similar",
        }
    }
}

/// One titled block of the grid (or the whole grid, untitled, in "All").
struct Section {
    title: Option<String>,
    items: Vec<usize>,
}

const SECTION_HEADER: f32 = 34.0;
const SECTION_GAP: f32 = 22.0;

/// Things the UI asks for, applied after drawing to keep borrows simple.
enum Action {
    PickFolder,
    Open(PathBuf),
    ToggleCull(usize),
    WriteDarktable,
    OpenSettings,
}

pub struct App {
    screen: Screen,
    view: ViewOptions,
    tab: Tab,
    thumb_width: f32,
    textures: HashMap<String, Texture>,
    frame: u64,
    toasts: Vec<Toast>,
    dirty_since: Option<Instant>,
    saver: Saver,
    darktable_job: Option<Receiver<darktable::Report>>,
    load_error: Option<String>,
    settings: Settings,
    /// The settings the open library was last labelled and grouped with.
    applied: Settings,
    settings_dialog: SettingsDialog,
}

const SETTINGS_KEY: &str = "settings";

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, SETTINGS_KEY))
            .unwrap_or_default();
        let mut app = Self {
            screen: Screen::Welcome,
            view: ViewOptions::default(),
            tab: Tab::All,
            thumb_width: 220.0,
            textures: HashMap::new(),
            frame: 0,
            toasts: Vec::new(),
            dirty_since: None,
            saver: Saver::default(),
            darktable_job: None,
            load_error: None,
            applied: settings.clone(),
            settings,
            settings_dialog: SettingsDialog::default(),
        };
        if let Some(folder) = initial {
            app.open(&cc.egui_ctx, folder);
        }
        app
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        let secs = if error { 10 } else { 5 };
        self.toasts.push(Toast {
            text: text.into(),
            error,
            until: Instant::now() + Duration::from_secs(secs),
        });
    }

    fn open(&mut self, ctx: &egui::Context, folder: PathBuf) {
        self.flush_save();
        self.textures.clear();
        self.load_error = None;
        let ctx = ctx.clone();
        self.applied = self.settings.clone();
        self.screen = Screen::Loading(library::spawn_load(
            folder,
            self.settings.clone(),
            move || ctx.request_repaint(),
        ));
    }

    fn flush_save(&mut self) {
        if self.dirty_since.take().is_some()
            && let Screen::Ready(lib) = &self.screen
        {
            self.saver
                .save_async(lib.folder.clone(), lib.sidecar.clone());
        }
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::PickFolder => {
                let mut dialog = rfd::FileDialog::new().set_title("Choose a folder of photos");
                if let Screen::Ready(lib) = &self.screen {
                    dialog = dialog.set_directory(&lib.folder);
                }
                if let Some(folder) = dialog.pick_folder() {
                    self.open(ctx, folder);
                }
            }
            Action::Open(folder) => self.open(ctx, folder),
            Action::OpenSettings => self.settings_dialog.open = true,
            Action::ToggleCull(i) => {
                if let Screen::Ready(lib) = &mut self.screen {
                    let culled = !lib.photos[i].culled;
                    lib.set_culled(i, culled);
                    self.dirty_since = Some(Instant::now());
                }
            }
            Action::WriteDarktable => {
                if self.darktable_job.is_some() {
                    return;
                }
                self.flush_save();
                if let Screen::Ready(lib) = &self.screen {
                    let photos: Vec<(PathBuf, bool)> = lib
                        .photos
                        .iter()
                        .map(|p| (p.path.clone(), p.culled))
                        .collect();
                    let (tx, rx) = channel();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(darktable::write_all(&photos));
                        ctx.request_repaint();
                    });
                    self.darktable_job = Some(rx);
                }
            }
        }
    }

    /// Picks up finished background work.
    fn poll(&mut self, ctx: &egui::Context) {
        if let Screen::Loading(job) = &self.screen {
            match job.rx.try_recv() {
                Ok(Ok(loaded)) => {
                    let lib = &loaded.library;
                    let mut msg = format!(
                        "{} photos, {} bursts. Analyzed {} new or changed, reused {} from the app sidecar",
                        lib.photos.len(),
                        lib.bursts.len(),
                        loaded.processed,
                        loaded.reused
                    );
                    if loaded.removed > 0 {
                        msg.push_str(&format!(", dropped {} missing", loaded.removed));
                    }
                    msg.push('.');
                    let warnings = loaded.warnings.clone();
                    self.screen = Screen::Ready(loaded.library);
                    self.toast(msg, false);
                    for w in warnings {
                        self.toast(w, true);
                    }
                }
                Ok(Err(e)) => {
                    self.load_error = Some(format!("Couldn't open {}: {e}", job.folder.display()));
                    self.screen = Screen::Welcome;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.load_error = Some("Loading stopped unexpectedly.".into());
                    self.screen = Screen::Welcome;
                }
            }
        }
        if let Some(rx) = &self.darktable_job
            && let Ok(report) = rx.try_recv()
        {
            self.darktable_job = None;
            let error = !report.errors.is_empty();
            let mut text = report.summary();
            for e in report.errors.iter().take(3) {
                text.push_str(&format!("\n{e}"));
            }
            self.toast(text, error);
        }
        if let Some(e) = self.saver.take_error() {
            self.toast(e, true);
        }
        if let Some(since) = self.dirty_since {
            let left = AUTOSAVE_DELAY.saturating_sub(since.elapsed());
            if left.is_zero() {
                self.flush_save();
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }

    fn dropped_folder(ctx: &egui::Context) -> Option<PathBuf> {
        ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .find_map(|p| {
                    if p.is_dir() {
                        Some(p)
                    } else {
                        p.parent().map(|d| d.to_path_buf())
                    }
                })
        })
    }

    // ---- Screens -------------------------------------------------------------------------

    fn welcome_ui(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        egui::CentralPanel::default().show(ui, |ui| {
            let h = ui.available_height();
            ui.vertical_centered(|ui| {
                ui.add_space((h / 2.0 - 120.0).max(20.0));
                ui.label(RichText::new("Photo Culling Assistant").size(30.0).strong());
                ui.add_space(28.0);
                let browse = egui::Button::new(RichText::new("Browse…").size(18.0))
                    .min_size(vec2(180.0, 44.0));
                if ui.add(browse).clicked() {
                    actions.push(Action::PickFolder);
                }
                ui.add_space(10.0);
                ui.label(RichText::new("…or drop a folder onto this window").weak());
                if let Some(e) = &self.load_error {
                    ui.add_space(18.0);
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            });
        });
    }

    fn loading_ui(ui: &mut Ui, job: &LoadJob) {
        egui::CentralPanel::default().show(ui, |ui| {
            let h = ui.available_height();
            ui.vertical_centered(|ui| {
                ui.add_space((h / 2.0 - 60.0).max(20.0));
                let name = job
                    .folder
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| job.folder.display().to_string());
                ui.label(RichText::new(name).size(20.0).strong());
                ui.add_space(14.0);
                let p = &job.progress;
                let (done, total) = (
                    p.done.load(Ordering::Relaxed),
                    p.total.load(Ordering::Relaxed),
                );
                let (text, fraction) = match p.stage() {
                    Stage::Scanning => ("Reading folder and app sidecar…".to_string(), None),
                    Stage::Analyzing if total == 0 => {
                        ("Everything is cached.".to_string(), Some(1.0))
                    }
                    Stage::Analyzing => (
                        format!("Analyzing {done} of {total} photos…"),
                        Some(done as f32 / total as f32),
                    ),
                    Stage::Saving => ("Saving app sidecar…".to_string(), Some(1.0)),
                };
                match fraction {
                    Some(f) => {
                        ui.add(
                            egui::ProgressBar::new(f)
                                .desired_width(360.0)
                                .show_percentage(),
                        );
                    }
                    None => {
                        ui.spinner();
                    }
                }
                ui.add_space(8.0);
                ui.label(text);
            });
        });
    }

    fn toolbar_ui(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Screen::Ready(lib) = &self.screen else {
            return;
        };
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Open folder…").clicked() {
                    actions.push(Action::PickFolder);
                }
                let name = lib
                    .folder
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.label(RichText::new(name).strong())
                    .on_hover_text(lib.folder.display().to_string());
                let culled = lib.photos.iter().filter(|p| p.culled).count();
                ui.label(
                    RichText::new(format!(
                        "{} photos · {} bursts · {} culled",
                        lib.photos.len(),
                        lib.bursts.len(),
                        culled
                    ))
                    .weak(),
                );
                if self.darktable_job.is_some() {
                    ui.spinner();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // Rightmost: the hamburger menu.
                    let menu = icons::icon_button(ui, 30.0, "Menu", icons::hamburger);
                    Popup::menu(&menu).align(RectAlign::BOTTOM_END).show(|ui| {
                        ui.set_min_width(170.0);
                        ui.menu_button("Write to sidecar", |ui| {
                            if ui
                                .button("darktable")
                                .on_hover_text(
                                    "Write IMG.ext.xmp files; culled photos are marked rejected",
                                )
                                .clicked()
                            {
                                actions.push(Action::WriteDarktable);
                                ui.close();
                            }
                        });
                        if ui.button("Settings…").clicked() {
                            actions.push(Action::OpenSettings);
                        }
                        ui.separator();
                        if ui.button("Open folder…").clicked() {
                            actions.push(Action::PickFolder);
                        }
                    });

                    // Left of it: the eye (view options).
                    let hidden = self.view.any();
                    let eye = icons::icon_button(ui, 30.0, "View options", |p, r, c| {
                        icons::eye(p, r, c, hidden)
                    });
                    Popup::menu(&eye)
                        .align(RectAlign::BOTTOM_END)
                        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_min_width(210.0);
                            ui.checkbox(&mut self.view.hide_issues, "Hide issue labels");
                            ui.checkbox(&mut self.view.hide_names, "Hide file names");
                            ui.checkbox(&mut self.view.hide_culled, "Hide culled photos");
                        });

                    ui.add_space(8.0);
                    ui.add(
                        egui::Slider::new(&mut self.thumb_width, 150.0..=380.0).show_value(false),
                    )
                    .on_hover_text("Thumbnail size");
                    ui.label(RichText::new("Size").weak());
                });
            });
            ui.add_space(4.0);
        });
    }

    fn tabs_ui(&mut self, ui: &mut Ui) {
        let Screen::Ready(lib) = &self.screen else {
            return;
        };
        let counts = [
            (Tab::All, lib.photos.len()),
            (Tab::Bursts, lib.bursts.len()),
            (Tab::Similar, lib.similar.len()),
        ];
        egui::Panel::top("tabs")
            .frame(
                egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (tab, count) in counts {
                        if tab_button(ui, tab.label(), count, self.tab == tab).clicked() {
                            self.tab = tab;
                        }
                    }
                });
            });
    }

    fn grid_ui(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Screen::Ready(lib) = &self.screen else {
            return;
        };
        let view = self.view;
        let tab = self.tab;
        let keep = |i: &usize| !(view.hide_culled && lib.photos[*i].culled);
        let sections: Vec<Section> = match tab {
            Tab::All => vec![Section {
                title: None,
                items: (0..lib.photos.len()).filter(keep).collect(),
            }],
            Tab::Bursts => lib
                .bursts
                .iter()
                .enumerate()
                .map(|(n, r)| Section {
                    title: Some(format!("Burst {}", n + 1)),
                    items: r.clone().filter(keep).collect(),
                })
                .filter(|s| !s.items.is_empty())
                .collect(),
            Tab::Similar => lib
                .similar
                .iter()
                .enumerate()
                .map(|(n, g)| Section {
                    title: Some(format!("Similar {}", n + 1)),
                    items: g.iter().copied().filter(keep).collect(),
                })
                .filter(|s| !s.items.is_empty())
                .collect(),
        };

        let img_h = (self.thumb_width - 2.0 * TILE_PAD) * 0.75;
        let mut cell_h = TILE_PAD + img_h + TILE_PAD;
        if !view.hide_names {
            cell_h += 16.0 + 2.0;
        }
        if !view.hide_issues {
            cell_h += CHIP_ROWS as f32 * (CHIP_HEIGHT + 3.0) + 2.0;
        }
        let cell = vec2(self.thumb_width, cell_h);

        let textures = &mut self.textures;
        let frame = self.frame;
        let visible_names = egui::CentralPanel::default().show(ui, |ui| {
            let mut visible_names = Vec::new();
            let empty = if lib.photos.is_empty() {
                Some("No supported photos in this folder.")
            } else if sections.iter().all(|s| s.items.is_empty()) {
                Some(match tab {
                    Tab::Bursts if lib.bursts.is_empty() => "No bursts in this folder.",
                    Tab::Similar if lib.similar.is_empty() => "No similar photos in this folder.",
                    _ => "Every photo here is culled and hidden.",
                })
            } else {
                None
            };
            if let Some(msg) = empty {
                ui.centered_and_justified(|ui| {
                    ui.label(RichText::new(msg).weak());
                });
                return visible_names;
            }
            egui::ScrollArea::vertical()
                .id_salt(tab)
                .auto_shrink([false, false])
                .show_viewport(ui, |ui, viewport| {
                    let content = ui.max_rect();
                    let fit = Grid::fit(content.min, ui.available_width(), cell, GAP, MARGIN);
                    let top = content.min.y + viewport.min.y;
                    let bottom = content.min.y + viewport.max.y;

                    // Lay the sections out one under another: header, then its own grid.
                    let mut y = fit.origin.y;
                    for section in &sections {
                        let header_top = y;
                        if section.title.is_some() {
                            y += SECTION_HEADER;
                        }
                        let grid = Grid {
                            origin: pos2(fit.origin.x, y),
                            ..fit
                        };
                        let height = grid.height(section.items.len());
                        y += height + SECTION_GAP;
                        if header_top > bottom || grid.origin.y + height < top {
                            continue;
                        }

                        if let Some(title) = &section.title {
                            section_header(
                                ui,
                                pos2(grid.origin.x, header_top),
                                title,
                                section.items.len(),
                            );
                        }
                        let visible = grid.visible(section.items.len(), top, bottom);
                        for pos in visible {
                            let index = section.items[pos];
                            let photo = &lib.photos[index];
                            visible_names.push((index, photo.name.clone()));
                            let tex = textures.get_mut(&photo.name).map(|t| {
                                t.last_used = frame;
                                t.handle.as_ref()
                            });
                            // Ids include the tab so the same photo can't clash across views.
                            if tile_ui(ui, grid.cell_rect(pos), photo, tex, &view, tab) {
                                actions.push(Action::ToggleCull(index));
                            }
                        }
                    }
                    ui.set_min_height(y - content.min.y - SECTION_GAP + MARGIN);
                });
            visible_names
        });
        self.load_textures(ui.ctx(), &visible_names.inner);
    }

    /// Creates textures for visible thumbnails, within a per-frame time budget, and evicts the
    /// least recently seen ones when there are too many.
    fn load_textures(&mut self, ctx: &egui::Context, visible: &[(usize, String)]) {
        let Screen::Ready(lib) = &self.screen else {
            return;
        };
        let start = Instant::now();
        let mut pending = false;
        for (index, name) in visible {
            if self.textures.contains_key(name) {
                continue;
            }
            if start.elapsed() > TEXTURE_BUDGET {
                pending = true;
                break;
            }
            let handle = lib.thumbnail_bytes(*index).and_then(|bytes| {
                let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
                    .ok()?
                    .to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let color = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                Some(ctx.load_texture(name, color, TextureOptions::LINEAR))
            });
            self.textures.insert(
                name.clone(),
                Texture {
                    handle,
                    last_used: self.frame,
                },
            );
        }
        if pending {
            ctx.request_repaint();
        }
        if self.textures.len() > MAX_TEXTURES {
            let mut ages: Vec<(u64, String)> = self
                .textures
                .iter()
                .map(|(k, t)| (t.last_used, k.clone()))
                .collect();
            ages.sort();
            let keep: HashSet<&str> = visible.iter().map(|v| v.1.as_str()).collect();
            for (_, name) in ages
                .into_iter()
                .take(self.textures.len() - MAX_TEXTURES * 3 / 4)
            {
                if !keep.contains(name.as_str()) {
                    self.textures.remove(&name);
                }
            }
        }
    }

    /// Shows the settings dialog and re-labels/re-groups the open folder when settings change.
    fn settings_ui(&mut self, ctx: &egui::Context) {
        let stats = match &self.screen {
            Screen::Ready(lib) if self.settings_dialog.open => Some(stats_for(lib)),
            _ => None,
        };
        let before = self.settings.clone();
        self.settings_dialog
            .show(ctx, &mut self.settings, stats.as_ref());
        if let Screen::Ready(lib) = &mut self.screen
            && self.applied != self.settings
        {
            lib.apply_settings(&self.settings);
            self.applied = self.settings.clone();
        }
        if before != self.settings {
            ctx.request_repaint();
        }
    }

    fn toasts_ui(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        if let Some(next) = self.toasts.iter().map(|t| t.until).min() {
            ctx.request_repaint_after(next - now);
        }
        egui::Area::new(Id::unique("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -16.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                for t in &self.toasts {
                    let fill = if t.error {
                        Color32::from_rgb(90, 30, 30)
                    } else {
                        Color32::from_rgb(36, 46, 64)
                    };
                    egui::Frame::popup(ui.style()).fill(fill).show(ui, |ui| {
                        ui.label(RichText::new(&t.text).color(Color32::from_gray(235)));
                    });
                    ui.add_space(6.0);
                }
            });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame += 1;
        let ctx = ui.ctx().clone();
        self.poll(&ctx);

        let mut actions = Vec::new();
        if let Some(folder) = Self::dropped_folder(&ctx) {
            actions.push(Action::Open(folder));
        }
        match &self.screen {
            Screen::Welcome => self.welcome_ui(ui, &mut actions),
            Screen::Loading(job) => Self::loading_ui(ui, job),
            Screen::Ready(_) => {
                self.toolbar_ui(ui, &mut actions);
                self.tabs_ui(ui);
                self.grid_ui(ui, &mut actions);
            }
        }
        self.settings_ui(&ctx);
        self.toasts_ui(&ctx);
        for action in actions {
            self.apply(&ctx, action);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, SETTINGS_KEY, &self.settings);
    }

    /// Settings are small; save them often so a crash doesn't lose a recent change.
    fn auto_save_interval(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.dirty_since.take().is_some()
            && let Screen::Ready(lib) = &self.screen
        {
            self.saver.save_now(lib.folder.clone(), lib.sidecar.clone());
        }
    }
}

fn stats_for(lib: &Library) -> Stats {
    let issues = [
        Issue::Blurry,
        Issue::BlownHighlights,
        Issue::CrushedShadows,
        Issue::Underexposed,
        Issue::Overexposed,
        Issue::LowContrast,
    ];
    Stats {
        photos: lib.photos.len(),
        issue_counts: issues
            .iter()
            .map(|&i| {
                (
                    i,
                    lib.photos.iter().filter(|p| p.issues.contains(&i)).count(),
                )
            })
            .collect(),
        bursts: lib.bursts.len(),
        burst_photos: lib.bursts.iter().map(|r| r.len()).sum(),
        similar: lib.similar.len(),
        similar_photos: lib.similar.iter().map(Vec::len).sum(),
    }
}

/// Draws one tile. Returns `true` when its cull/restore button was clicked.
fn tile_ui(
    ui: &mut Ui,
    rect: Rect,
    photo: &Photo,
    texture: Option<Option<&TextureHandle>>,
    view: &ViewOptions,
    tab: Tab,
) -> bool {
    let painter = ui.painter().clone();
    let tile = ui.interact(rect, Id::unique(("tile", tab, &photo.name)), Sense::hover());
    let bg = if tile.hovered() {
        Color32::from_gray(50)
    } else {
        Color32::from_gray(38)
    };
    painter.rect_filled(rect, 8.0, bg);

    let fade = |c: Color32| {
        if photo.culled {
            c.gamma_multiply(CULLED_OPACITY)
        } else {
            c
        }
    };
    let img_box = Rect::from_min_size(
        rect.min + vec2(TILE_PAD, TILE_PAD),
        vec2(
            rect.width() - 2.0 * TILE_PAD,
            (rect.width() - 2.0 * TILE_PAD) * 0.75,
        ),
    );
    let img_rect = match texture {
        Some(Some(tex)) => {
            let size = tex.resolution_vec2();
            let scale = (img_box.width() / size.x).min(img_box.height() / size.y);
            let r = Rect::from_center_size(img_box.center(), size * scale);
            painter.image(
                tex.id(),
                r,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                fade(Color32::WHITE),
            );
            r
        }
        Some(None) => {
            painter.rect_filled(img_box, 4.0, Color32::from_gray(28));
            painter.text(
                img_box.center(),
                Align2::CENTER_CENTER,
                "Thumbnail unavailable",
                FontId::proportional(12.0),
                fade(Color32::from_gray(140)),
            );
            img_box
        }
        None => {
            painter.rect_filled(img_box, 4.0, Color32::from_gray(28));
            let msg = if photo.error.is_some() {
                "No preview"
            } else {
                "Loading…"
            };
            painter.text(
                img_box.center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(12.0),
                fade(Color32::from_gray(140)),
            );
            img_box
        }
    };
    ui.interact(
        img_box,
        Id::unique(("img", tab, &photo.name)),
        Sense::hover(),
    )
    .on_hover_ui(|ui| photo_tooltip(ui, photo));

    let mut y = img_box.bottom() + 4.0;
    if !view.hide_names {
        let mut job = egui::text::LayoutJob::simple_singleline(
            photo.name.clone(),
            FontId::proportional(13.0),
            fade(Color32::from_gray(210)),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(img_box.width());
        let galley = painter.layout_job(job);
        painter.galley(pos2(img_box.left(), y), galley, Color32::WHITE);
        y += 18.0;
    }
    if !view.hide_issues {
        draw_chips(
            &painter,
            photo,
            pos2(img_box.left(), y + 2.0),
            img_box.width(),
            &fade,
        );
    }

    // Cull / restore button in the image's top-right corner, always at full opacity.
    let radius = 11.0;
    let center = pos2(
        img_rect.right() - radius - 5.0,
        img_rect.top() + radius + 5.0,
    );
    let button = ui.interact(
        Rect::from_center_size(center, vec2(2.0 * radius + 4.0, 2.0 * radius + 4.0)),
        Id::unique(("cull", tab, &photo.name)),
        Sense::click(),
    );
    if photo.culled {
        icons::undo_badge(&painter, center, radius, button.hovered());
    } else {
        icons::cull_badge(&painter, center, radius, button.hovered());
    }
    let clicked = button.clicked();
    button.on_hover_text(if photo.culled {
        "Restore (un-cull)"
    } else {
        "Mark for culling"
    });
    clicked
}

fn draw_chips(
    painter: &egui::Painter,
    photo: &Photo,
    origin: Pos2,
    width: f32,
    fade: &dyn Fn(Color32) -> Color32,
) {
    let mut chips: Vec<(&str, Color32)> = photo
        .issues
        .iter()
        .map(|i: &Issue| {
            let [r, g, b] = i.color();
            (i.label(), Color32::from_rgb(r, g, b))
        })
        .collect();
    if photo.error.is_some() {
        chips.insert(0, ("Unreadable", Color32::from_gray(95)));
    }
    let font = FontId::proportional(11.0);
    let (mut x, mut row) = (origin.x, 0usize);
    for (n, (label, color)) in chips.iter().enumerate() {
        let galley = painter.layout_no_wrap(label.to_string(), font.clone(), fade(Color32::WHITE));
        let w = galley.size().x + 10.0;
        if x + w > origin.x + width && x > origin.x {
            row += 1;
            x = origin.x;
        }
        if row >= CHIP_ROWS {
            break;
        }
        // Not enough room on the last row for this chip and a "+N" after it.
        let remaining = chips.len() - n - 1;
        if row == CHIP_ROWS - 1 && remaining > 0 && x + w + 30.0 > origin.x + width {
            let more = painter.layout_no_wrap(
                format!("+{}", remaining + 1),
                font.clone(),
                fade(Color32::from_gray(200)),
            );
            painter.galley(
                pos2(x + 2.0, origin.y + row as f32 * (CHIP_HEIGHT + 3.0) + 2.0),
                more,
                Color32::WHITE,
            );
            break;
        }
        let y = origin.y + row as f32 * (CHIP_HEIGHT + 3.0);
        let r = Rect::from_min_size(pos2(x, y), vec2(w, CHIP_HEIGHT));
        painter.rect_filled(r, 4.0, fade(*color));
        painter.galley(
            pos2(r.left() + 5.0, r.center().y - galley.size().y / 2.0),
            galley,
            Color32::WHITE,
        );
        x += w + 4.0;
    }
}

fn photo_tooltip(ui: &mut Ui, photo: &Photo) {
    ui.label(RichText::new(&photo.name).strong());
    if let Some(t) = photo.capture_time {
        ui.label(format!("Taken {}", crate::decode::format_capture_time(t)));
    }
    if photo.width > 0 {
        ui.label(format!("Preview {} × {}", photo.width, photo.height));
    }
    let groups: Vec<String> = [
        photo.burst.map(|b| format!("Burst {b}")),
        photo.similar.map(|s| format!("Similar {s}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !groups.is_empty() {
        ui.label(groups.join(" · "));
    }
    if let Some(e) = &photo.error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    if let Some(m) = &photo.metrics {
        ui.separator();
        ui.label(RichText::new(m.describe()).small());
    }
}

/// A tab: label plus a count, underlined in blue when selected.
fn tab_button(ui: &mut Ui, label: &str, count: usize, selected: bool) -> egui::Response {
    let text_color = if selected {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let label_galley =
        ui.painter()
            .layout_no_wrap(label.to_string(), FontId::proportional(15.0), text_color);
    let count_galley = ui.painter().layout_no_wrap(
        count.to_string(),
        FontId::proportional(11.0),
        ui.visuals().weak_text_color(),
    );
    let pad = vec2(14.0, 9.0);
    let size = vec2(
        label_galley.size().x + 6.0 + count_galley.size().x + 10.0 + 2.0 * pad.x,
        label_galley.size().y + 2.0 * pad.y,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if response.hovered() && !selected {
        painter.rect_filled(
            rect.shrink(2.0),
            6.0,
            ui.visuals().widgets.hovered.weak_bg_fill,
        );
    }
    let text_pos = pos2(
        rect.left() + pad.x,
        rect.center().y - label_galley.size().y / 2.0,
    );
    let label_w = label_galley.size().x;
    painter.galley(text_pos, label_galley, text_color);
    let pill = Rect::from_min_size(
        pos2(text_pos.x + label_w + 6.0, rect.center().y - 8.0),
        vec2(count_galley.size().x + 10.0, 16.0),
    );
    painter.rect_filled(
        pill,
        8.0,
        Color32::from_gray(if selected { 70 } else { 50 }),
    );
    painter.galley(
        pill.center() - count_galley.size() / 2.0,
        count_galley,
        Color32::WHITE,
    );
    if selected {
        let line = Rect::from_min_max(
            pos2(rect.left() + 6.0, rect.bottom() - 3.0),
            pos2(rect.right() - 6.0, rect.bottom()),
        );
        painter.rect_filled(line, 1.5, ACCENT_BLUE);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "Burst 3  · 5 photos" above a group's grid.
fn section_header(ui: &Ui, left_top: Pos2, title: &str, count: usize) {
    let painter = ui.painter();
    let title_galley = painter.layout_no_wrap(
        title.to_string(),
        FontId::proportional(17.0),
        ui.visuals().strong_text_color(),
    );
    let y = left_top.y + (SECTION_HEADER - 6.0 - title_galley.size().y) / 2.0;
    let title_w = title_galley.size().x;
    painter.galley(pos2(left_top.x, y), title_galley, Color32::WHITE);
    let count_galley = painter.layout_no_wrap(
        format!("{count} photo{}", if count == 1 { "" } else { "s" }),
        FontId::proportional(13.0),
        ui.visuals().weak_text_color(),
    );
    painter.galley(
        pos2(left_top.x + title_w + 10.0, y + 3.0),
        count_galley,
        Color32::WHITE,
    );
}
