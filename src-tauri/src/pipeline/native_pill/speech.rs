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

pub(super) fn name_of_more(shows_all: bool) -> &'static str {
    if shows_all { "Show fewer steps" } else { name(Button::More) }
}

pub(super) fn describe(pill: &Pill) -> String {
    let mut lines = pill.engine().listed();
    lines.insert(0, pill.label().to_string());
    lines.retain(|line| !line.is_empty());
    lines.join(", ")
}
