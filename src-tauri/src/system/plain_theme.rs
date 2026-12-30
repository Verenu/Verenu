//! Keeps the desktop's GTK theme out of memory while there is no window.
//!
//! GTK reads the whole theme when it starts, which takes about 3 MB. In the tray nothing
//! uses it: the pill draws itself and the desktop draws the menu. So the copy that sits
//! in the tray starts with an empty theme, and gets the real one before a window opens.
use gtk::{gio, glib, prelude::*};
use std::ffi::{c_char, CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

const NAME: &str = "Verenu-Plain";
/// Made by `glib-compile-resources` from an empty `gtk.css` below
/// `/org/gtk/libgtk/theme/Verenu-Plain`, where GTK looks for a theme first.
static EMPTY: &[u8] = include_bytes!("../../linux/plain-theme.gresource");
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// GTK reads its variable when it starts and again in `end`, and programs that Verenu opens
/// get it too. So it may name the empty theme only while GTK starts. By then GTK has threads,
/// and `setenv` could pull the list away from under one of them. That is why the copy before
/// puts both values in, and only the first letters change here. A single byte cannot be read
/// half written, so a thread that looks for a variable meanwhile finds the old name or the new
/// one, and no string moves or ends.
const THEME: &[u8] = b"GTK_THEME=";
/// What the start script of the AppImage or the Arch package, or the user, had set.
const SET_ASIDE: &[u8] = b"gTK_THEME=";
const USED: &[u8] = b"_TK_THEME=";

extern "C" {
    static environ: *const *mut c_char;
}

fn name(variable: &[u8]) -> &OsStr {
    OsStr::from_bytes(&variable[..variable.len() - 1])
}

/// The next copy of this process starts with the empty theme.
pub(crate) fn ask_for(command: &mut Command) {
    command.env_remove(name(USED)).env_remove(name(SET_ASIDE));
    if let Some(wanted) = std::env::var_os(name(THEME)) {
        command.env(name(SET_ASIDE), wanted);
    }
    command.env(name(THEME), NAME);
}

/// Changes only the first letter, in place.
///
/// # Safety
/// `variables` must be a list like `environ`.
unsafe fn rename(mut variables: *const *mut c_char, from: &[u8], to: u8) {
    while !variables.is_null() && !(*variables).is_null() {
        if CStr::from_ptr(*variables).to_bytes().starts_with(from) {
            AtomicU8::from_ptr((*variables).cast()).store(to, Ordering::Release);
        }
        variables = variables.add(1);
    }
}

/// Starts GTK with the empty theme, if the copy before asked for it.
pub(crate) fn begin() {
    if std::env::var_os(name(THEME)).is_none_or(|theme| theme != NAME) {
        return;
    }
    let registered = gio::Resource::from_data(&glib::Bytes::from_static(EMPTY)).map(|resource| gio::resources_register(&resource));
    if let Err(error) = &registered {
        log::warn!("The empty theme does not work: {error}");
    }
    let started = registered.is_ok() && gtk::init().is_ok();
    // SAFETY: nothing adds or removes variables any more.
    unsafe {
        rename(environ, THEME, USED[0]);
        rename(environ, SET_ASIDE, THEME[0]);
    }
    ACTIVE.store(started, Ordering::Release);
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
    fn the_wanted_theme_comes_back_without_moving_the_list() {
        let mut variables: Vec<Vec<u8>> =
            [&b"HOME=/h\0"[..], b"GTK_THEME=Verenu-Plain\0", b"gTK_THEME=Adwaita:dark\0", b"GTK_THEME_X=1\0"].map(<[u8]>::to_vec).into();
        let mut list: Vec<*mut c_char> = variables.iter_mut().map(|one| one.as_mut_ptr().cast()).collect();
        list.push(std::ptr::null_mut());
        unsafe {
            rename(list.as_ptr(), THEME, USED[0]);
            rename(list.as_ptr(), SET_ASIDE, THEME[0]);
            rename(std::ptr::null(), THEME, b'x');
        }
        let after: Vec<_> = list[..4].iter().map(|one| unsafe { CStr::from_ptr(*one) }.to_str().unwrap()).collect();
        assert_eq!(after, ["HOME=/h", "_TK_THEME=Verenu-Plain", "GTK_THEME=Adwaita:dark", "GTK_THEME_X=1"]);
    }

    #[test]
    fn the_empty_theme_is_where_gtk_looks_for_it() {
        let resource = gio::Resource::from_data(&glib::Bytes::from_static(EMPTY)).unwrap();
        let path = format!("/org/gtk/libgtk/theme/{NAME}/gtk.css");
        assert!(resource.lookup_data(&path, gio::ResourceLookupFlags::NONE).is_ok());
    }
}
