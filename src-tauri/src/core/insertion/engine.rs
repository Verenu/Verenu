//! Puts the parts together: what is around the caret (`shadow`), what to write there (`place`).
use super::types::*;
use super::{place, shadow};

#[derive(Default)]
pub struct Engine {
    memory: shadow::Shadow,
    /// Whether the last decision used the app's own text.
    pub saw: bool,
}

impl Engine {
    pub fn seen(&mut self, event: &Seen) {
        self.memory.seen(event);
    }

    /// The exact text to paste: the payload with only its edge whitespace and the case of its first word adjusted.
    pub fn decide(&mut self, payload: &str, view: &View, ctx: &Ctx) -> String {
        self.saw = false;
        if ctx.surface == Surface::Password {
            return payload.to_string();
        }
        let around = self.memory.resolve(view, ctx, payload);
        self.saw = !around.hidden;
        let setting = place::Setting {
            lang: ctx.lang,
            surface: ctx.surface,
            very_casual: ctx.very_casual,
        };
        place::place(payload, &around.caret(), &setting)
    }

    /// Call after `text` was pasted.
    pub fn inserted(&mut self, text: &str, ctx: &Ctx) {
        self.memory.inserted(text, ctx);
    }

    /// Something was pasted that must not be remembered.
    pub fn forget(&mut self, window: &str) {
        self.memory.forget(window);
    }
}
