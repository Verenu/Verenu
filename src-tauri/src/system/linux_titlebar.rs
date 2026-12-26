//! Window chrome on Linux. The web UI draws the window buttons
//! (`WindowControls.svelte`), so this module only removes the system title bar and
//! tells the UI which buttons the desktop supports and how much room they take.

use gtk::prelude::{GtkSettingsExt, GtkWindowExt, WidgetExt};
use serde::Serialize;
use tauri::WebviewWindow;

const HEIGHT: i32 = 36;
const BUTTON_WIDTH: i32 = 32;
const EDGE: i32 = 6;

#[derive(Clone, Debug, Serialize)]
pub struct WindowChromeCapabilities {
    pub compositor: String,
    pub minimize_supported: bool,
    pub maximize_supported: bool,
    pub close_supported: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleBarMetrics {
    pub height: i32,
    pub left_inset: i32,
    pub right_inset: i32,
    pub scale_factor: f64,
    pub can_minimize: bool,
    pub can_maximize: bool,
}

pub fn capabilities() -> WindowChromeCapabilities {
    if crate::core::hyprland::session_available() {
        return WindowChromeCapabilities {
            compositor: "Hyprland".to_owned(),
            minimize_supported: false,
            maximize_supported: false,
            close_supported: true,
        };
    }

    let compositor = std::env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| std::env::var("DESKTOP_SESSION"))
        .unwrap_or_else(|_| "Linux desktop".to_owned());
    WindowChromeCapabilities {
        compositor,
        minimize_supported: true,
        maximize_supported: true,
        close_supported: true,
    }
}

pub fn enable(window: &WebviewWindow) -> Result<(), String> {
    let gtk_window = window.gtk_window().map_err(|error| error.to_string())?;
    gtk_window.set_decorated(false);
    gtk_window.set_titlebar(None::<&gtk::Widget>);
    Ok(())
}

fn metrics_for(capabilities: &WindowChromeCapabilities, scale_factor: f64) -> TitleBarMetrics {
    let buttons = 1
        + i32::from(capabilities.minimize_supported)
        + i32::from(capabilities.maximize_supported);
    TitleBarMetrics {
        height: HEIGHT,
        left_inset: 0,
        right_inset: buttons * BUTTON_WIDTH + EDGE * 2,
        scale_factor,
        can_minimize: capabilities.minimize_supported,
        can_maximize: capabilities.maximize_supported,
    }
}

pub fn metrics(window: &WebviewWindow) -> Result<TitleBarMetrics, String> {
    let scale_factor = window.scale_factor().map_err(|error| error.to_string())?;
    Ok(metrics_for(&capabilities(), scale_factor))
}

/// Native GTK surfaces (menus, file dialogs) follow the app's light or dark mode.
pub fn apply_theme(window: &WebviewWindow, dark: bool) {
    let Ok(gtk_window) = window.gtk_window() else {
        return;
    };
    if let Some(settings) = gtk_window.settings() {
        settings.set_gtk_application_prefer_dark_theme(dark);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome(minimize: bool, maximize: bool) -> WindowChromeCapabilities {
        WindowChromeCapabilities {
            compositor: "test".to_owned(),
            minimize_supported: minimize,
            maximize_supported: maximize,
            close_supported: true,
        }
    }

    #[test]
    fn reserves_room_for_each_supported_button() {
        assert_eq!(metrics_for(&chrome(false, false), 1.0).right_inset, 44);
        assert_eq!(metrics_for(&chrome(true, true), 1.0).right_inset, 108);
    }
}
