//! The egui application: welcome screen, loading progress, toolbar, tabs and the grid.

pub mod icons;
pub mod layout;
pub mod settings_dialog;

mod compare;
mod cursor;
mod full_images;
mod grid;
mod keys;
mod loupe;
mod photo_view;
mod saver;
mod selection;
mod textures;
mod tile;
mod toasts;
mod widgets;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Layout, Popup, PopupCloseBehavior, RectAlign, RichText, Ui, vec2};

use crate::darktable;
use crate::fsutil::display_name;
use crate::library::{self, Library, LoadJob, Photo, Stage};
use crate::quality::Aspect;
use crate::settings::Settings;
use compare::{Compare, CompareEvent};
use cursor::Cursor;
use grid::{GridOptions, GroupSort, Section, Tab, grid_ui};
use keys::{Command, Move};
use loupe::Loupe;
use saver::Saver;
use selection::Selection;
use settings_dialog::SettingsDialog;
use textures::Textures;
use tile::TileEvent;
use toasts::Toasts;
use widgets::{count_noun, tab_button};

/// Save cull changes to the app sidecar this long after the last one.
const AUTOSAVE_DELAY: Duration = Duration::from_secs(2);
/// eframe storage keys.
const SETTINGS_KEY: &str = "settings";
const GROUP_SORT_KEY: &str = "group_sort";
const ICON_BUTTON_SIZE: f32 = 30.0;

/// What the eye menu hides.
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

/// Things the UI asks for, applied after drawing to keep borrows simple.
enum Action {
    PickFolder,
    Open(PathBuf),
    ToggleCull(usize),
    /// Make this the current photo.
    Select(usize),
    ToggleSelected(usize),
    /// Select from the current photo to this one.
    SelectRange(usize),
    ClearSelection,
    OpenLoupe(usize),
    Command(Command),
    WriteDarktable,
    OpenSettings,
}

pub struct App {
    screen: Screen,
    view: ViewOptions,
    tab: Tab,
    /// Order of photos within each group in the Bursts and Similar tabs.
    group_sort: GroupSort,
    thumb_width: f32,
    cursor: Cursor,
    /// The large view of the current photo, while it's open.
    loupe: Option<Loupe>,
    selection: Selection,
    /// The comparison of the selected photos, while it's open. The loupe can be open on top.
    compare: Option<Compare>,
    textures: Textures,
    toasts: Toasts,
    /// When the most recent unsaved cull change was made.
    dirty_since: Option<Instant>,
    saver: Saver,
    darktable_job: Option<Receiver<darktable::Report>>,
    /// Shown on the welcome screen after a folder failed to open.
    load_error: Option<String>,
    settings: Settings,
    settings_dialog: SettingsDialog,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, SETTINGS_KEY))
            .unwrap_or_default();
        let group_sort: GroupSort = cc
            .storage
            .and_then(|s| eframe::get_value(s, GROUP_SORT_KEY))
            .unwrap_or_default();
        let mut app = Self {
            screen: Screen::Welcome,
            view: ViewOptions::default(),
            tab: Tab::All,
            group_sort,
            thumb_width: 220.0,
            cursor: Cursor::default(),
            loupe: None,
            selection: Selection::default(),
            compare: None,
            textures: Textures::default(),
            toasts: Toasts::default(),
            dirty_since: None,
            saver: Saver::default(),
            darktable_job: None,
            load_error: None,
            settings,
            settings_dialog: SettingsDialog::default(),
        };
        if let Some(folder) = initial {
            app.open(&cc.egui_ctx, folder);
        }
        app
    }

    fn open(&mut self, ctx: &egui::Context, folder: PathBuf) {
        self.flush_save();
        self.textures.clear();
        self.cursor = Cursor::default();
        self.loupe = None;
        self.selection.clear();
        self.compare = None;
        self.load_error = None;
        let ctx = ctx.clone();
        self.screen = Screen::Loading(library::spawn_load(
            folder,
            self.settings.clone(),
            move || ctx.request_repaint(),
        ));
    }

    /// Starts saving pending cull changes, if there are any.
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
            Action::OpenSettings => self.settings_dialog.open(&self.settings),
            Action::ToggleCull(i) => {
                if let Screen::Ready(lib) = &mut self.screen {
                    lib.set_culled(i, !lib.photos[i].culled);
                    self.dirty_since = Some(Instant::now());
                }
            }
            Action::Select(i) => {
                self.cursor.photo = Some(i);
                // In the comparison a click only changes which photo is current.
                if self.compare.is_none() {
                    self.selection.clear();
                }
            }
            Action::ToggleSelected(i) => {
                if let Screen::Ready(lib) = &self.screen {
                    let current = self.cursor.shown(&self.sections(lib));
                    self.selection.add_click(i, current);
                    self.cursor.photo = Some(i);
                }
            }
            Action::SelectRange(i) => {
                if let Screen::Ready(lib) = &self.screen {
                    let sections = self.sections(lib);
                    let shown: Vec<usize> = sections.into_iter().flat_map(|s| s.items).collect();
                    let from = *self.cursor.photo.get_or_insert(i);
                    self.selection.select_range(&shown, from, i);
                }
            }
            Action::ClearSelection => self.selection.clear(),
            Action::OpenLoupe(i) => {
                self.cursor.photo = Some(i);
                self.loupe = Some(Loupe::default());
            }
            Action::Command(command) => self.run(command),
            Action::WriteDarktable => self.write_darktable(ctx),
        }
    }

    /// The photos on screen, which the current photo moves through: the ones being compared, or
    /// else the tab's.
    fn sections(&self, lib: &Library) -> Vec<Section> {
        if self.compare.is_some() {
            return vec![Section {
                title: None,
                items: self.selection.visible(lib, self.view.hide_culled),
            }];
        }
        grid::sections(lib, self.tab, &self.view, self.group_sort)
    }

    /// Carries out a command from the keyboard or a button.
    fn run(&mut self, command: Command) {
        // Take the library out so `self` can be borrowed alongside it.
        match std::mem::replace(&mut self.screen, Screen::Welcome) {
            Screen::Ready(mut lib) => {
                self.run_on(&mut lib, command);
                self.screen = Screen::Ready(lib);
            }
            other => self.screen = other,
        }
    }

    fn run_on(&mut self, lib: &mut Library, command: Command) {
        let sections = self.sections(lib);
        let shown = self.cursor.shown(&sections);
        // Never act on a photo that can't be seen: hidden, or not in this tab.
        let photo = if self.loupe.is_some() {
            self.cursor.photo
        } else {
            shown
        };
        match command {
            // The loupe has no rows.
            Command::Move(Move::Up | Move::Down) if self.loupe.is_some() => {}
            Command::Move(step) => {
                if let Some(target) = self.cursor.target(&sections, step) {
                    self.cursor.go_to(target);
                }
            }
            Command::Cull => {
                let Some(photo) = photo else { return };
                if lib.set_culled(photo, true) {
                    self.dirty_since = Some(Instant::now());
                }
                let hides = self.view.hide_culled;
                match self.cursor.after_cull(&sections, hides) {
                    Some(next) => self.cursor.go_to(next),
                    None => {
                        self.cursor.photo = None;
                        self.loupe = None;
                        self.compare = None;
                    }
                }
            }
            Command::Restore => {
                if let Some(photo) = photo
                    && lib.set_culled(photo, false)
                {
                    self.dirty_since = Some(Instant::now());
                }
            }
            Command::Undo => {
                let Some(photo) = lib.undo_cull() else { return };
                self.dirty_since = Some(Instant::now());
                // The change may have hidden or revealed the photo.
                let sections = self.sections(lib);
                if cursor::find(&sections, photo).is_some() {
                    self.cursor.go_to(photo);
                } else {
                    // It can't be shown here, so say what happened instead.
                    let Photo { name, culled, .. } = &lib.photos[photo];
                    let state = if *culled {
                        "culled again"
                    } else {
                        "no longer culled"
                    };
                    self.toasts.info(format!("Undone: {name} is {state}."));
                }
            }
            Command::ToggleLoupe if self.loupe.is_none() => {
                if let Some(photo) = shown.or_else(|| self.cursor.target(&sections, Move::Next)) {
                    self.cursor.go_to(photo);
                    self.loupe = Some(Loupe::default());
                    if let Some(compare) = &mut self.compare {
                        compare.release_images();
                    }
                }
            }
            Command::ToggleLoupe => self.close_view(),
            Command::ToggleSelected => {
                // Deselecting a photo being compared would make it vanish.
                if self.compare.is_none()
                    && let Some(photo) = photo
                {
                    self.selection.toggle(photo);
                }
            }
            Command::ToggleCompare if self.compare.is_none() => {
                self.open_compare(lib);
            }
            Command::ToggleCompare | Command::Close => self.close_view(),
            Command::ToggleZoom => {
                if let Some(loupe) = &mut self.loupe {
                    loupe.toggle_zoom();
                } else if let Some(compare) = &mut self.compare {
                    compare.toggle_zoom();
                }
            }
        }
    }

    fn open_compare(&mut self, lib: &Library) {
        let photos = self.selection.visible(lib, self.view.hide_culled);
        match photos.len() {
            0 | 1 => self.toasts.info(
                "Select two or more photos to compare: Ctrl+click them (Cmd on macOS), or press S.",
            ),
            2..=compare::MAX_PHOTOS => {
                if !self.cursor.photo.is_some_and(|p| photos.contains(&p)) {
                    self.cursor.photo = photos.first().copied();
                }
                self.loupe = None;
                self.compare = Some(Compare::new(photos.len()));
            }
            n => self.toasts.info(format!(
                "{n} photos are selected. Up to {} can be compared at once.",
                compare::MAX_PHOTOS
            )),
        }
    }

    /// Closes whatever is on top: the loupe, the comparison, or else the selection.
    fn close_view(&mut self) {
        if self.loupe.take().is_some() || self.compare.take().is_some() {
            self.cursor.reveal = true;
        } else {
            self.selection.clear();
        }
    }

    fn write_darktable(&mut self, ctx: &egui::Context) {
        if self.darktable_job.is_some() {
            return;
        }
        self.flush_save();
        let Screen::Ready(lib) = &self.screen else {
            return;
        };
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

    /// Picks up finished background work.
    fn poll(&mut self, ctx: &egui::Context) {
        self.poll_load(ctx);
        if let Some(rx) = &self.darktable_job
            && let Ok(report) = rx.try_recv()
        {
            self.darktable_job = None;
            let mut text = report.summary();
            for e in report.errors.iter().take(3) {
                text.push('\n');
                text.push_str(e);
            }
            if report.errors.is_empty() {
                self.toasts.info(text);
            } else {
                self.toasts.error(text);
            }
        }
        if let Some(e) = self.saver.take_error() {
            self.toasts.error(e);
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

    fn poll_load(&mut self, ctx: &egui::Context) {
        let Screen::Loading(job) = &self.screen else {
            return;
        };
        match job.rx.try_recv() {
            Ok(Ok(loaded)) => {
                self.toasts.info(loaded.summary());
                for w in &loaded.warnings {
                    self.toasts.error(w.clone());
                }
                self.screen = Screen::Ready(loaded.library);
            }
            Ok(Err(e)) => {
                self.load_error = Some(format!("Couldn't open {}: {e}", job.folder.display()));
                self.screen = Screen::Welcome;
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => {
                self.load_error = Some("Loading stopped unexpectedly.".into());
                self.screen = Screen::Welcome;
            }
        }
    }

    /// A folder dropped onto the window, or the folder of a dropped file.
    fn dropped_folder(ctx: &egui::Context) -> Option<PathBuf> {
        ctx.input(|i| {
            i.raw.dropped_files.iter().find_map(|f| {
                let p = f.path();
                if p.as_os_str().is_empty() {
                    None
                } else if p.is_dir() {
                    Some(p.to_path_buf())
                } else {
                    p.parent().map(|d| d.to_path_buf())
                }
            })
        })
    }

    // ---- Screens -------------------------------------------------------------------------

    fn welcome_ui(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        centered_panel(ui, 120.0, |ui| {
            ui.label(RichText::new("Photo Culling Assistant").size(30.0).strong());
            ui.add_space(28.0);
            let browse =
                egui::Button::new(RichText::new("Browse…").size(18.0)).min_size(vec2(180.0, 44.0));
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
    }

    fn loading_ui(ui: &mut Ui, job: &LoadJob) {
        centered_panel(ui, 60.0, |ui| {
            ui.label(RichText::new(display_name(&job.folder)).size(20.0).strong());
            ui.add_space(14.0);
            let p = &job.progress;
            let (done, total) = (
                p.done.load(Ordering::Relaxed),
                p.total.load(Ordering::Relaxed),
            );
            let (text, fraction) = match p.stage() {
                Stage::Scanning => ("Reading folder and app sidecar…".to_string(), None),
                Stage::Analyzing if total == 0 => ("Everything is cached.".to_string(), Some(1.0)),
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
    }

    fn toolbar_ui(&mut self, ui: &mut Ui, lib: &Library, actions: &mut Vec<Action>) {
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Open folder…").clicked() {
                    actions.push(Action::PickFolder);
                }
                ui.label(RichText::new(display_name(&lib.folder)).strong())
                    .on_hover_text(lib.folder.display().to_string());
                let stats = [
                    count_noun(lib.photos.len(), "photo", "photos"),
                    count_noun(lib.bursts.len(), "burst", "bursts"),
                    format!("{} culled", lib.culled_count()),
                ];
                ui.label(RichText::new(stats.join(" · ")).weak());
                if self.darktable_job.is_some() {
                    ui.spinner();
                }

                // Right to left: menu, eye, size slider.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.main_menu_ui(ui, actions);
                    self.view_menu_ui(ui);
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

    /// The hamburger menu.
    fn main_menu_ui(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let menu = icons::icon_button(ui, ICON_BUTTON_SIZE, "Menu", icons::hamburger);
        Popup::menu(&menu).align(RectAlign::BOTTOM_END).show(|ui| {
            ui.set_min_width(170.0);
            ui.menu_button("Write to sidecar", |ui| {
                if ui
                    .button("darktable")
                    .on_hover_text("Write IMG.ext.xmp files; culled photos are marked rejected")
                    .clicked()
                {
                    actions.push(Action::WriteDarktable);
                    ui.close();
                }
            });
            if ui.button("Settings…").clicked() {
                actions.push(Action::OpenSettings);
            }
            ui.menu_button("Keyboard shortcuts", |ui| {
                egui::Grid::new("shortcuts")
                    .spacing(vec2(18.0, 6.0))
                    .show(ui, |ui| {
                        for (key, what) in keys::HELP {
                            ui.label(RichText::new(*key).strong());
                            ui.label(*what);
                            ui.end_row();
                        }
                    });
            });
            ui.separator();
            if ui.button("Open folder…").clicked() {
                actions.push(Action::PickFolder);
            }
        });
    }

    /// The eye menu: what to hide.
    fn view_menu_ui(&mut self, ui: &mut Ui) {
        let hidden = self.view.any();
        let eye = icons::icon_button(ui, ICON_BUTTON_SIZE, "View options", |p, r, c| {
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
    }

    fn tabs_ui(&mut self, ui: &mut Ui, lib: &Library, actions: &mut Vec<Action>) {
        egui::Panel::top("tabs")
            .frame(
                egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for tab in Tab::ALL {
                        let selected = self.tab == tab;
                        if tab_button(ui, tab.label(), tab.count(lib), selected).clicked() {
                            self.tab = tab;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.tab.is_grouped() {
                            self.sort_menu_ui(ui);
                        }
                        self.selection_ui(ui, lib, actions);
                    });
                });
            });
    }

    /// How many photos are selected and what can be done with them.
    fn selection_ui(&self, ui: &mut Ui, lib: &Library, actions: &mut Vec<Action>) {
        let count = self.selection.visible(lib, self.view.hide_culled).len();
        if count == 0 {
            return;
        }
        ui.add_space(4.0);
        if ui.button("Clear").on_hover_text("Deselect (Esc)").clicked() {
            actions.push(Action::ClearSelection);
        }
        let compare = ui.add_enabled(count >= 2, egui::Button::new("Compare"));
        if compare
            .on_hover_text("Show the selected photos side by side (C)")
            .on_disabled_hover_text("Select at least one more photo to compare")
            .clicked()
        {
            actions.push(Action::Command(Command::ToggleCompare));
        }
        ui.label(format!("{count} selected"));
    }

    /// The three-dot menu at the end of the tab bar: how to order each group's photos.
    fn sort_menu_ui(&mut self, ui: &mut Ui) {
        let button = icons::icon_button(
            ui,
            ICON_BUTTON_SIZE,
            "Sort photos in each group",
            icons::more,
        );
        if self.group_sort != GroupSort::CaptureOrder {
            ui.label(
                RichText::new(format!(
                    "Sorted by {}",
                    self.group_sort.label().to_lowercase()
                ))
                .weak(),
            );
        }
        Popup::menu(&button)
            .align(RectAlign::BOTTOM_END)
            .show(|ui| {
                ui.set_min_width(200.0);
                ui.label(RichText::new("Sort each group by").weak());
                let options = [GroupSort::CaptureOrder, GroupSort::QualityScore]
                    .into_iter()
                    .chain(Aspect::ALL.map(GroupSort::Aspect));
                for (n, option) in options.enumerate() {
                    // Capture order, then the score, then the individual aspects.
                    if n == 1 || n == 2 {
                        ui.separator();
                    }
                    if ui
                        .radio_value(&mut self.group_sort, option, option.label())
                        .on_hover_text(option.description())
                        .clicked()
                    {
                        ui.close();
                    }
                }
            });
    }

    fn library_ui(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        // Take the library out so the panels can borrow it alongside `&mut self`.
        let Screen::Ready(lib) = std::mem::replace(&mut self.screen, Screen::Welcome) else {
            unreachable!("library_ui is only called on the Ready screen");
        };
        let sections = self.sections(&lib);
        if let (Some(loupe), Some(photo)) = (&mut self.loupe, self.cursor.photo) {
            let shown = loupe::Shown {
                photo,
                selected: self.selection.contains(photo),
                hide_issues: self.view.hide_issues,
            };
            let commands = loupe.ui(ui, &lib, &mut self.textures, &sections, shown);
            actions.extend(commands.into_iter().map(Action::Command));
        } else if self.compare.is_some() {
            self.compare_ui(ui, &lib, &sections[0].items, actions);
        } else {
            self.toolbar_ui(ui, &lib, actions);
            self.tabs_ui(ui, &lib, actions);
            // The panels may have changed the tab or what's hidden.
            let sections = self.sections(&lib);
            let events = grid_ui(
                ui,
                &lib,
                &sections,
                &mut self.textures,
                &mut self.cursor,
                &GridOptions {
                    tab: self.tab,
                    view: &self.view,
                    thumb_width: self.thumb_width,
                    selection: &self.selection,
                },
            );
            actions.extend(events.into_iter().map(|(i, event)| match event {
                TileEvent::ToggleCull => Action::ToggleCull(i),
                TileEvent::Select => Action::Select(i),
                TileEvent::ToggleSelected => Action::ToggleSelected(i),
                TileEvent::SelectRange => Action::SelectRange(i),
                TileEvent::Open => Action::OpenLoupe(i),
            }));
        }
        self.screen = Screen::Ready(lib);
    }

    fn compare_ui(
        &mut self,
        ui: &mut Ui,
        lib: &Library,
        photos: &[usize],
        actions: &mut Vec<Action>,
    ) {
        let Some(compare) = &mut self.compare else {
            return;
        };
        // Culling the current photo with its button can hide it; move on to one still shown.
        if let Some(current) = self.cursor.photo
            && !photos.contains(&current)
        {
            let next = photos.iter().find(|&&p| p > current).or(photos.last());
            self.cursor.photo = next.copied();
        }
        let events = compare.ui(
            ui,
            lib,
            &mut self.textures,
            photos,
            &mut self.cursor,
            self.view.hide_issues,
        );
        actions.extend(events.into_iter().map(|event| match event {
            CompareEvent::Command(command) => Action::Command(command),
            CompareEvent::Select(i) => Action::Select(i),
            CompareEvent::ToggleCull(i) => Action::ToggleCull(i),
        }));
        if photos.is_empty() {
            // Every one has been culled and hidden.
            actions.push(Action::Command(Command::Close));
        }
    }

    /// Shows the settings dialog. The open folder is re-labelled and re-grouped only when
    /// changed settings are applied.
    fn settings_ui(&mut self, ctx: &egui::Context) {
        if let Some(applied) = self.settings_dialog.show(ctx, &self.settings) {
            self.settings = applied;
            if let Screen::Ready(lib) = &mut self.screen {
                lib.apply_settings(&self.settings);
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.textures.next_frame();
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        if !self.settings_dialog.is_open() {
            for command in keys::pressed(&ctx) {
                self.run(command);
            }
        }

        let mut actions = Vec::new();
        if let Some(folder) = Self::dropped_folder(&ctx) {
            actions.push(Action::Open(folder));
        }
        match &self.screen {
            Screen::Welcome => self.welcome_ui(ui, &mut actions),
            Screen::Loading(job) => Self::loading_ui(ui, job),
            Screen::Ready(_) => self.library_ui(ui, &mut actions),
        }
        self.settings_ui(&ctx);
        self.toasts.show(&ctx);
        for action in actions {
            self.apply(&ctx, action);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, SETTINGS_KEY, &self.settings);
        eframe::set_value(storage, GROUP_SORT_KEY, &self.group_sort);
    }

    /// Settings are small; save them often so a crash doesn't lose a recent change.
    fn auto_save_interval(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.dirty_since.take().is_some()
            && let Screen::Ready(lib) = &self.screen
        {
            self.saver.save_now(&lib.folder, &lib.sidecar);
        }
    }
}

/// A central panel with its content centred horizontally and placed a little above the
/// middle (`lift` is how far above it the content starts).
fn centered_panel(ui: &mut Ui, lift: f32, content: impl FnOnce(&mut Ui)) {
    egui::CentralPanel::default().show(ui, |ui| {
        let h = ui.available_height();
        ui.vertical_centered(|ui| {
            ui.add_space((h / 2.0 - lift).max(20.0));
            content(ui);
        });
    });
}
