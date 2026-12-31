//! What a screen reader calls the pill's buttons. Each system tells it in its own way.
use super::layout::Button;
use super::pill::Pill;

pub(super) fn name(button: Button) -> &'static str {
    match button {
        Button::Dismiss => "Dismiss",
        Button::Cancel => "Cancel",
        Button::Confirm => "Confirm",
        Button::Retry => "Retry",
        Button::Resume => "Undo, keep recording",
        Button::Copy => "Copy to clipboard",
        Button::More => "Show every step",
        Button::Unmute => "Unmute this device",
        Button::Sign => "",
    }
}

/// The button that opens the list of steps closes it too.
pub(super) fn name_of_more(shows_all: bool) -> &'static str {
    if shows_all { "Show fewer steps" } else { name(Button::More) }
}

/// What the pill is and shows, with every line of its card.
pub(super) fn describe(pill: &Pill) -> String {
    let mut lines = pill.engine().listed();
    lines.insert(0, pill.label().to_string());
    lines.retain(|line| !line.is_empty());
    lines.join(", ")
}
