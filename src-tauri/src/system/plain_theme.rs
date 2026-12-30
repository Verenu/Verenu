//! Keeps the desktop's GTK theme out of memory while there is no window.
//!
//! GTK reads the whole theme when it starts, which takes about 3 MB. In the tray nothing
//! uses it: the pill draws itself and the desktop draws the menu. So the copy that sits
//! in the tray starts with an empty theme, and gets the real one before a window opens.
use gtk::{gio, glib, prelude::*};
use std::sync::atomic::{AtomicBool, Ordering};

const NAME: &str = "Verenu-Plain";
/// Made by `glib-compile-resources` from an empty `gtk.css` below
/// `/org/gtk/libgtk/theme/Verenu-Plain`, where GTK looks for a theme first.
static EMPTY: &[u8] = include_bytes!("../../linux/plain-theme.gresource");
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Starts GTK with the empty theme. Runs before any thread starts.
pub(crate) fn begin() {
    match gio::Resource::from_data(&glib::Bytes::from_static(EMPTY)) {
        Ok(resource) => gio::resources_register(&resource),
        Err(error) => {
            log::warn!("The empty theme does not work: {error}");
            return;
        }
    }
    // GTK reads the variable now and again in `end`. The start script of the AppImage and
    // the Arch package sets it.
    let wanted = std::env::var_os("GTK_THEME");
    std::env::set_var("GTK_THEME", NAME);
    let started = gtk::init();
    match wanted {
        Some(wanted) => std::env::set_var("GTK_THEME", wanted),
        None => std::env::remove_var("GTK_THEME"),
    }
    ACTIVE.store(started.is_ok(), Ordering::Release);
}

/// Loads the desktop's theme. Runs on the main thread.
pub(crate) fn end() {
    if ACTIVE.swap(false, Ordering::AcqRel) {
        if let Some(settings) = gtk::Settings::default() {
            // GTK reads the theme again whenever its name may have changed.
            settings.notify("gtk-theme-name");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_empty_theme_is_where_gtk_looks_for_it() {
        let resource = gio::Resource::from_data(&glib::Bytes::from_static(EMPTY)).unwrap();
        let path = format!("/org/gtk/libgtk/theme/{NAME}/gtk.css");
        assert!(resource.lookup_data(&path, gio::ResourceLookupFlags::NONE).is_ok());
    }
}
