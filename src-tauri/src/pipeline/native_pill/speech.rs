//! What a screen reader calls the pill's buttons. Each system tells it in its own way.
use super::layout::Button;

pub(super) fn name(button: Button) -> &'static str {
    match button {
        Button::Dismiss => "Dismiss",
        Button::Cancel => "Cancel",
        Button::Confirm => "Confirm",
        Button::Retry => "Retry",
        Button::Resume => "Undo, keep recording",
        Button::Copy => "Copy to clipboard",
        Button::More => "Show every step",
        Button::Sign => "",
    }
}

/// The button that opens the list of steps closes it too.
pub(super) fn name_of_more(shows_all: bool) -> &'static str {
    if shows_all { "Show fewer steps" } else { name(Button::More) }
}
