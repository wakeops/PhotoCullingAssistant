//! Keyboard shortcuts: which key does what.

use eframe::egui::{self, Event, Key, Modifiers, Popup};

/// Where to move the current photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Previous,
    Next,
    Up,
    Down,
    /// The previous group, or a screenful up in the ungrouped All tab.
    PageUp,
    PageDown,
    First,
    Last,
}

/// What a shortcut (or the matching button) does, to the current photo unless it says otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Move(Move),
    /// Mark it for culling and go to the next one.
    Cull,
    Restore,
    /// Undo the latest cull or restore, whichever photo it was for.
    Undo,
    ToggleLoupe,
    /// Select or deselect it, for comparing.
    ToggleSelected,
    /// Open or close the comparison of the selected photos.
    ToggleCompare,
    /// Close the loupe or the comparison, or else clear the selection.
    Close,
    /// Switch the loupe or comparison between whole photos and 100%.
    ToggleZoom,
}

const UNDO_KEYS: &str = if MAC { "Cmd+Z" } else { "Ctrl+Z" };
const SELECT_CLICK: &str = if MAC { "Cmd+click" } else { "Ctrl+click" };
const MAC: bool = cfg!(target_os = "macos");

/// Keys and what they do, for the menu.
pub const HELP: &[(&str, &str)] = &[
    ("Left / Right", "Previous / next photo"),
    ("Up / Down", "Row above / below (grid and comparison)"),
    (
        "Page Up / Page Down",
        "Previous / next group, or page in All",
    ),
    ("Home / End", "First / last photo"),
    ("X or Delete", "Cull and go to the next photo"),
    ("U", "Restore (un-cull)"),
    (UNDO_KEYS, "Undo the last cull or restore"),
    ("Space or Enter", "Open / close the large view"),
    ("S", "Select / deselect for comparing"),
    (
        SELECT_CLICK,
        "Select / deselect; Shift+click selects a range",
    ),
    ("C", "Compare the selected photos / close"),
    ("Z", "Zoom to 100% / fit (large view and comparison)"),
    ("Esc", "Close the view, or clear the selection"),
];

fn command(key: Key, modifiers: Modifiers, repeat: bool) -> Option<Command> {
    // `command` is Cmd on macOS and Ctrl elsewhere.
    if key == Key::Z && modifiers.command && !modifiers.shift && !modifiers.alt {
        return (!repeat).then_some(Command::Undo);
    }
    if modifiers.any() {
        return None;
    }
    let command = match key {
        Key::ArrowLeft => Command::Move(Move::Previous),
        Key::ArrowRight => Command::Move(Move::Next),
        Key::ArrowUp => Command::Move(Move::Up),
        Key::ArrowDown => Command::Move(Move::Down),
        Key::PageUp => Command::Move(Move::PageUp),
        Key::PageDown => Command::Move(Move::PageDown),
        Key::Home => Command::Move(Move::First),
        Key::End => Command::Move(Move::Last),
        Key::X | Key::Delete => Command::Cull,
        Key::U => Command::Restore,
        Key::Space | Key::Enter => Command::ToggleLoupe,
        Key::Z => Command::ToggleZoom,
        Key::S => Command::ToggleSelected,
        Key::C => Command::ToggleCompare,
        Key::Escape => Command::Close,
        _ => return None,
    };
    // Holding a key down only moves: a held X must not cull one photo after another.
    (!repeat || matches!(command, Command::Move(_))).then_some(command)
}

/// The shortcuts pressed since the last frame. None while a menu is open or a widget has the
/// keyboard focus, which then gets the keys instead.
pub fn pressed(ctx: &egui::Context) -> Vec<Command> {
    if ctx.egui_wants_keyboard_input() || Popup::is_any_open(ctx) {
        return Vec::new();
    }
    ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } => command(*key, *modifiers, *repeat),
                _ => None,
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holding_a_key_repeats_moves_but_never_culls() {
        let none = Modifiers::NONE;
        assert_eq!(command(Key::X, none, false), Some(Command::Cull));
        assert_eq!(command(Key::X, none, true), None);
        assert_eq!(command(Key::Space, none, true), None);
        let next = Some(Command::Move(Move::Next));
        assert_eq!(command(Key::ArrowRight, none, false), next);
        assert_eq!(command(Key::ArrowRight, none, true), next);
    }

    #[test]
    fn undo_is_not_zoom() {
        let (none, ctrl) = (Modifiers::NONE, Modifiers::COMMAND);
        assert_eq!(command(Key::Z, ctrl, false), Some(Command::Undo));
        assert_eq!(command(Key::Z, ctrl, true), None);
        assert_eq!(command(Key::Z, ctrl | Modifiers::SHIFT, false), None);
        assert_eq!(command(Key::Z, none, false), Some(Command::ToggleZoom));
    }

    #[test]
    fn modified_and_unknown_keys_do_nothing() {
        assert_eq!(command(Key::X, Modifiers::COMMAND, false), None);
        assert_eq!(command(Key::Q, Modifiers::NONE, false), None);
    }
}
