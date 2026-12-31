//! The dictation pill without a web page: the same capsule, words, buttons and
//! motion as `src/lib/pill`, painted by the system. No web renderer has to stay
//! in memory for it.
mod audio_status;
mod card;
mod controller;
mod engine;
mod foreign;
mod glyphs;
#[cfg(test)]
mod golden;
mod host;
mod icons;
mod layout;
mod notices;
mod pill;
mod raster;
mod scene;
mod speech;
mod springs;
mod text;
mod theme;
mod voice;

pub(super) use card::Step;
pub(super) use controller::Update;
pub(super) use host::{is_replaced_by_page, now, Window};
#[cfg(not(target_os = "linux"))]
pub(crate) use host::system_is_dark;
#[cfg(target_os = "linux")]
pub(crate) use host::theme_changed;
