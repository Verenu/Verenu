//! What a screen reader finds in the pill on Linux: a group with a name, a real button for each
//! one that can be pressed, and a word whenever the pill has something new to say.
use crate::pipeline::native_pill::layout::{Button, BUTTONS};
use crate::pipeline::native_pill::pill::Pill;
use crate::pipeline::native_pill::scene::button_box;
use crate::pipeline::native_pill::speech::{describe, name, name_of_more};
use gtk::atk;
use gtk::glib::{self, prelude::*};
use gtk::prelude::*;

const SIDE: i32 = 24;

pub(super) struct Speech {
    group: gtk::Fixed,
    /// Invisible, and out of the pointer's way. A screen reader presses them.
    buttons: Vec<(Button, gtk::Button)>,
    label: String,
    said: String,
    shown: Vec<Option<[i32; 2]>>,
    /// Where they were in the picture before.
    before: Vec<Option<[i32; 2]>>,
    all: Option<bool>,
}

impl Speech {
    pub(super) fn new(window: &gtk::Window, area: &gtk::DrawingArea, press: fn(Button)) -> Self {
        let group = gtk::Fixed::new();
        group.put(area, 0, 0);
        if let Some(group) = group.accessible() {
            group.set_role(atk::Role::Panel);
        }
        if let Some(area) = area.accessible() {
            area.set_role(atk::Role::RedundantObject);
        }
        // The theme's padding would make them larger than the pill has room for.
        let plain = gtk::CssProvider::new();
        if let Err(error) = plain.load_from_data(b"button { all: unset; min-width: 0; min-height: 0; }") {
            log::warn!("Could not style the pill's hidden buttons: {error}");
        }
        let buttons: Vec<_> = BUTTONS
            .into_iter()
            .filter(|button| *button != Button::Sign)
            .map(|button| {
                let widget = gtk::Button::new();
                widget.set_size_request(SIDE, SIDE);
                widget.style_context().add_provider(&plain, gtk::STYLE_PROVIDER_PRIORITY_USER);
                widget.set_opacity(0.0);
                widget.set_can_focus(false);
                widget.set_no_show_all(true);
                if let Some(widget) = widget.accessible() {
                    widget.set_name(name(button));
                }
                widget.connect_clicked(move |_| press(button));
                widget.connect_map(|widget| {
                    if let Some(input) = widget.event_window() {
                        input.set_pass_through(true);
                    }
                });
                group.put(&widget, 0, 0);
                (button, widget)
            })
            .collect();
        window.add(&group);
        let none = vec![None; buttons.len()];
        Self { group, buttons, label: String::new(), said: String::new(), shown: none.clone(), before: none, all: None }
    }

    /// Puts the names and buttons where the pill has them now.
    pub(super) fn follow(&mut self, pill: &Pill) {
        let label = describe(pill);
        if self.label != label {
            self.label = label;
            if let Some(group) = self.group.accessible() {
                group.set_name(&self.label);
            }
        }
        let engine = pill.engine();
        for (((button, widget), shown), before) in self.buttons.iter().zip(&mut self.shown).zip(&mut self.before) {
            let at = engine.enabled[*button as usize].then(|| {
                let [x, y, ..] = button_box(engine, *button);
                [x.round() as i32, y.round() as i32]
            });
            // On the way to its place it is only moved once it is there. The voice bars go on
            // moving, so frames alone say nothing about that.
            let on_its_way = std::mem::replace(before, at) != at && engine.wants_frame();
            if at.is_some() == shown.is_some() && (at == *shown || on_its_way) {
                continue;
            }
            *shown = at;
            if let Some([x, y]) = at {
                self.group.move_(widget, x, y);
            }
            widget.set_visible(at.is_some());
        }
        if self.all != Some(pill.shows_all()) {
            self.all = Some(pill.shows_all());
            let more = self.buttons.iter().find(|(button, _)| *button == Button::More).and_then(|(_, widget)| widget.accessible());
            if let Some(more) = more {
                more.set_name(name_of_more(pill.shows_all()));
            }
        }
    }

    pub(super) fn say(&mut self, text: &str) {
        if self.said == text {
            return;
        }
        self.said = text.to_string();
        let Some(group) = self.group.accessible().filter(|_| !text.is_empty()) else { return };
        // Older versions of ATK have no way to say something, and GLib complains about
        // a signal that does not exist.
        if glib::subclass::SignalId::lookup("announcement", atk::Object::static_type()).is_some() {
            group.emit_by_name::<()>("announcement", &[&text]);
        }
    }
}
