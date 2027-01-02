use super::types::*;
use super::{place, shadow};

#[derive(Default)]
pub struct Engine {
    memory: shadow::Shadow,
    pub saw: bool,
}

impl Engine {
    pub fn seen(&mut self, event: &Seen) {
        self.memory.seen(event);
    }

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

    pub fn inserted(&mut self, text: &str, ctx: &Ctx) {
        self.memory.inserted(text, ctx);
    }

    pub fn forget(&mut self, window: &str) {
        self.memory.forget(window);
    }
}
