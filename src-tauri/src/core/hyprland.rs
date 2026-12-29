#[cfg(target_os = "linux")]
use serde::de::DeserializeOwned;
#[cfg(target_os = "linux")]
use serde::Deserialize;
#[cfg(target_os = "linux")]
use std::fs;

#[cfg(target_os = "linux")]
const WINDOW_CLASS: &str = "Verenu";

/// GTK's Wayland window class defaults to GLib's program name, even when the
/// GtkApplication has an explicit app ID. Set it before GTK initializes.
/// Match the installed desktop entry's StartupWMClass so panels can resolve
/// the app icon for both the main window and the dictation pill.
#[cfg(target_os = "linux")]
pub(crate) fn initialize_app_identity() {
    gtk::glib::set_prgname(Some(WINDOW_CLASS));
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ActiveWindow {
    pub address: String,
    #[serde(default)]
    pub pid: u32,
    #[serde(default, rename = "class")]
    pub class_name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub at: [i32; 2],
    #[serde(default)]
    pub size: [i32; 2],
    #[serde(default)]
    pub workspace: Workspace,
    #[serde(default)]
    pub monitor: i32,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub floating: bool,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct Workspace {
    #[serde(default)]
    pub id: i32,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LogicalMonitor {
    pub x: f64,
    pub y: f64,
    pub work_x: f64,
    pub work_y: f64,
    pub work_width: f64,
    pub work_height: f64,
    pub scale: f64,
    /// Frames per second.
    pub refresh: f64,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug, Deserialize)]
struct HyprMonitor {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale: f64,
    #[serde(default, rename = "refreshRate")]
    refresh_rate: f64,
    #[serde(default)]
    reserved: [i32; 4],
    #[serde(default)]
    focused: bool,
}

#[cfg(target_os = "linux")]
impl HyprMonitor {
    fn logical_work_area(&self) -> LogicalMonitor {
        let scale = self.scale.max(0.1);
        let logical_width = f64::from(self.width) / scale;
        let logical_height = f64::from(self.height) / scale;
        let [left, top, right, bottom] = self.reserved;
        LogicalMonitor {
            x: f64::from(self.x),
            y: f64::from(self.y),
            work_x: f64::from(self.x + left),
            work_y: f64::from(self.y + top),
            work_width: (logical_width - f64::from(left + right)).max(1.0),
            work_height: (logical_height - f64::from(top + bottom)).max(1.0),
            scale,
            refresh: if self.refresh_rate >= 20.0 { self.refresh_rate } else { 60.0 },
        }
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        let scale = self.scale.max(0.1);
        let right = f64::from(self.x) + f64::from(self.width) / scale;
        let bottom = f64::from(self.y) + f64::from(self.height) / scale;
        x >= f64::from(self.x) && x < right && y >= f64::from(self.y) && y < bottom
    }
}

#[cfg(target_os = "linux")]
fn hyprctl_json<T: DeserializeOwned>(args: &[&str]) -> Option<T> {
    if let Some(response) = socket_request(&format!("j/{}", args[1..].join(" "))) {
        return serde_json::from_slice(&response.ok()?).ok();
    }
    let output = std::process::Command::new("hyprctl")
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    output.status.success().then_some(())?;
    serde_json::from_slice(&output.stdout).ok()
}

#[cfg(target_os = "linux")]
pub(crate) fn caps_lock_is_on() -> Option<bool> {
    let devices: serde_json::Value = hyprctl_json(&["-j", "devices"])?;
    active_keyboard_caps_lock(&devices)
}

#[cfg(target_os = "linux")]
fn active_keyboard_caps_lock(devices: &serde_json::Value) -> Option<bool> {
    devices.get("keyboards")?.as_array()?.iter()
        .find(|keyboard| keyboard.get("main").and_then(|value| value.as_bool()) == Some(true))?
        .get("capsLock")?.as_bool()
}

#[cfg(all(test, target_os = "linux"))]
mod caps_lock_tests {
    use super::active_keyboard_caps_lock;
    use serde_json::json;

    #[test]
    fn reads_caps_lock_from_the_active_keyboard() {
        for state in [true, false] {
            let devices = json!({"keyboards": [
                {"main": false, "capsLock": !state},
                {"main": true, "capsLock": state}
            ]});
            assert_eq!(active_keyboard_caps_lock(&devices), Some(state));
        }
    }

    #[test]
    fn missing_or_unsupported_keyboard_state_is_unknown() {
        for devices in [json!({}), json!({"keyboards": []}),
            json!({"keyboards": [{"main": true}]}),
            json!({"keyboards": [{"main": false, "capsLock": true}]})] {
            assert_eq!(active_keyboard_caps_lock(&devices), None);
        }
    }
}

#[cfg(target_os = "linux")]
fn socket_path(name: &str) -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
        .join("hypr")
        .join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?)
        .join(name))
}

/// Hyprland writes one line per desktop event here, such as a config reload.
#[cfg(target_os = "linux")]
pub(crate) fn event_socket_path() -> Option<std::path::PathBuf> {
    socket_path(".socket2.sock")
}

#[cfg(target_os = "linux")]
pub(crate) fn socket_request(command: &str) -> Option<std::io::Result<Vec<u8>>> {
    let stream = std::os::unix::net::UnixStream::connect(socket_path(".socket.sock")?).ok()?;
    Some(socket_exchange(stream, command))
}

#[cfg(target_os = "linux")]
fn socket_exchange(mut stream: std::os::unix::net::UnixStream, command: &str) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Write};
    let timeout = Some(std::time::Duration::from_secs(5));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    stream.write_all(command.as_bytes())?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    Ok(response)
}

#[cfg(target_os = "linux")]
fn monitors() -> Option<Vec<HyprMonitor>> {
    hyprctl_json(&["-j", "monitors"])
}

#[cfg(target_os = "linux")]
pub(crate) fn logical_monitor_for_point(x: f64, y: f64) -> Option<LogicalMonitor> {
    let monitors = monitors()?;
    monitors
        .iter()
        .find(|monitor| monitor.contains(x, y))
        .or_else(|| monitors.iter().find(|monitor| monitor.focused))
        .or_else(|| monitors.first())
        .map(HyprMonitor::logical_work_area)
}

#[cfg(target_os = "linux")]
pub(crate) fn session_available() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && hyprctl_json::<serde_json::Value>(&["-j", "version"]).is_some()
}

#[cfg(target_os = "linux")]
pub(crate) fn active_window() -> Option<ActiveWindow> {
    hyprctl_json(&["-j", "activewindow"])
}

#[cfg(target_os = "linux")]
pub(crate) fn window_by_address(address: &str) -> Option<ActiveWindow> {
    let windows: Vec<serde_json::Value> = hyprctl_json(&["-j", "clients"])?;
    windows
        .into_iter()
        .find(|window| window.get("address").and_then(|v| v.as_str()) == Some(address))
        .and_then(|window| serde_json::from_value(window).ok())
}

#[cfg(target_os = "linux")]
pub(crate) fn window_by_pid(pid: u32) -> Option<ActiveWindow> {
    let windows: Vec<serde_json::Value> = hyprctl_json(&["-j", "clients"])?;
    windows
        .into_iter()
        .filter(|window| window.get("pid").and_then(|v| v.as_u64()) == Some(u64::from(pid)))
        .min_by_key(|window| window.get("focusHistoryID").and_then(|v| v.as_i64()).unwrap_or(i64::MAX))
        .and_then(|window| serde_json::from_value(window).ok())
}

#[cfg(target_os = "linux")]
fn dispatch(expression: &str, unavailable: &str, failed: &str) -> Result<(), String> {
    if let Some(response) = socket_request(&format!("/dispatch {expression}")) {
        return response
            .ok()
            .filter(|reply| !reply.starts_with(b"error:"))
            .map(|_| ())
            .ok_or_else(|| failed.to_string());
    }
    let status = std::process::Command::new("hyprctl")
        .args(["dispatch", expression])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|err| format!("{unavailable}: {err}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| failed.to_string())
}

#[cfg(target_os = "linux")]
pub(crate) fn focus(address: &str) -> Result<(), String> {
    let selector = format!("address:{address}");
    let expression = format!("hl.dsp.focus({{ window = '{selector}' }})");
    dispatch(
        &expression,
        "Hyprland IPC is unavailable",
        "Hyprland could not focus the original target window",
    )
}

#[cfg(target_os = "linux")]
pub(crate) fn dispatch_paste_for_target(class_name: &str, tags: &[String]) -> Result<(), String> {
    let class = class_name.to_ascii_lowercase();
    let terminal = [
        "foot",
        "kitty",
        "alacritty",
        "ghostty",
        "wezterm",
        "konsole",
        "gnome-terminal",
        "org.gnome.console",
        "org.omarchy.",
        "tui.",
        "xterm",
    ]
    .iter()
    .any(|name| class.contains(name))
        || tags
            .iter()
            .any(|tag| tag.trim_end_matches('*').eq_ignore_ascii_case("terminal"));
    let (mods, key) = if terminal {
        ("SHIFT", "INSERT")
    } else {
        ("CTRL", "V")
    };
    log::debug!(
        "linux injection: selected {} paste gesture",
        if terminal { "terminal" } else { "standard" }
    );
    for state in ["down", "up"] {
        let expression = format!(
            "hl.dsp.send_key_state({{ mods = '{mods}', key = '{key}', state = '{state}' }})"
        );
        dispatch(
            &expression,
            "Hyprland paste IPC unavailable",
            "Hyprland could not dispatch paste to the original target",
        )?;
        if state == "down" {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    Ok(())
}

/// Presses Enter in one window. The key names the window, so it cannot reach another one that
/// takes the focus at the last moment.
#[cfg(target_os = "linux")]
pub(crate) fn dispatch_enter(address: &str) -> Result<(), String> {
    for state in ["down", "up"] {
        let expression = format!(
            "hl.dsp.send_key_state({{ mods = '', key = 'RETURN', state = '{state}', window = 'address:{address}' }})"
        );
        dispatch(
            &expression,
            "Hyprland Enter IPC unavailable",
            "Hyprland could not press Enter in the original target",
        )?;
        if state == "down" {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn move_window(address: &str, x: i32, y: i32) -> Result<(), String> {
    let selector = format!("address:{address}");
    let expression = format!(
        "hl.dsp.window.move({{ x = {x}, y = {y}, relative = false, window = '{selector}' }})"
    );
    dispatch(
        &expression,
        "Hyprland move IPC unavailable",
        "Hyprland could not position the dictation pill",
    )
}

#[cfg(target_os = "linux")]
fn move_to_workspace(address: &str, workspace: i32) -> Result<(), String> {
    dispatch(
        &format!("hl.dsp.window.move({{ workspace = {workspace}, follow = false, window = 'address:{address}' }})"),
        "Hyprland move IPC unavailable",
        "Hyprland could not move the window to its workspace",
    )
}

#[cfg(target_os = "linux")]
pub(crate) fn resize_window(address: &str, width: i32, height: i32) -> Result<(), String> {
    let selector = format!("address:{address}");
    let expression = format!(
        "hl.dsp.window.resize({{ x = {width}, y = {height}, relative = false, window = '{selector}' }})"
    );
    dispatch(
        &expression,
        "Hyprland resize IPC unavailable",
        "Hyprland could not size the dictation pill",
    )
}

/// Switches whether a window accepts the pointer, starting now.
///
/// Hyprland looks for the window under the pointer only when the pointer moves.
/// `look_again` moves it to where it already is, or a click that follows without
/// a movement goes to the window that had the pointer before. That can also pass
/// the keyboard on, so it goes back to the window that had it.
#[cfg(target_os = "linux")]
pub(crate) fn set_pointer_input(address: &str, interactive: bool, look_again: bool) -> Result<(), String> {
    let no_focus = i32::from(!interactive);
    let switch = format!(
        "hl.dsp.window.set_prop({{ window = 'address:{address}', prop = 'no_focus', value = '{no_focus}' }})"
    );
    if !look_again {
        return dispatch(
            &switch,
            "Hyprland property IPC unavailable",
            "Hyprland could not enable pointer input for the dictation pill",
        );
    }
    eval(&keeping_focus(&format!(
        "hl.dispatch({switch}); \
         local at = hl.get_cursor_pos(); if at then hl.dispatch(hl.dsp.cursor.move({{ x = at.x, y = at.y }})) end"
    )))
    .map_err(|_| "Hyprland could not switch pointer input for the dictation pill".into())
}

/// Lua that does something and leaves the keyboard with the window that has it.
#[cfg(target_os = "linux")]
fn keeping_focus(lua: &str) -> String {
    format!(
        "local typing = hl.get_active_window(); {lua}; \
         local now = hl.get_active_window(); if typing and (not now or now.address ~= typing.address) then \
         {} end",
        focus_in_place("typing.address"),
    )
}

/// Lua that focuses a window and leaves the pointer where it is. A normal focus
/// moves the pointer to the middle of the window.
#[cfg(target_os = "linux")]
fn focus_in_place(address: &str) -> String {
    format!(
        "local warps = hl.get_config('cursor.no_warps'); hl.config({{ cursor = {{ no_warps = true }} }}); \
         hl.dispatch(hl.dsp.focus({{ window = 'address:' .. {address} }})); hl.config({{ cursor = {{ no_warps = warps }} }})"
    )
}

#[cfg(target_os = "linux")]
fn eval(lua: &str) -> Result<(), ()> {
    match socket_request(&format!("/eval {lua}")) {
        Some(Ok(reply)) if !reply.starts_with(b"error") => Ok(()),
        _ => Err(()),
    }
}

/// With focus that follows the mouse, moving over the pill would take the
/// keyboard away from the window the user is typing in.
#[cfg(target_os = "linux")]
pub(crate) fn ignore_pointer_focus(address: &str) -> Result<(), String> {
    let expression = format!(
        "hl.dsp.window.set_prop({{ window = 'address:{address}', prop = 'no_follow_mouse', value = '1' }})"
    );
    dispatch(
        &expression,
        "Hyprland property IPC unavailable",
        "Hyprland could not keep the keyboard away from the dictation pill",
    )
}

/// Gives a window the keyboard back without moving the pointer.
#[cfg(target_os = "linux")]
pub(crate) fn return_focus(address: &str) -> Result<(), String> {
    eval(&focus_in_place(&format!("'{address}'")))
        .map_err(|_| "Hyprland could not give the keyboard back after a click on the dictation pill".into())
}

/// Puts a window above the others. Hyprland then looks at the pointer again, which
/// can pass the keyboard to a window the pointer only rests on, so it goes back to
/// the window that had it, in the same step.
#[cfg(target_os = "linux")]
pub(crate) fn raise_window(address: &str) -> Result<(), String> {
    eval(&keeping_focus(&format!(
        "hl.dispatch(hl.dsp.window.alter_zorder({{ mode = 'top', window = 'address:{address}' }}))"
    )))
    .map_err(|_| "Hyprland could not raise the dictation pill".into())
}

#[cfg(target_os = "linux")]
pub(crate) fn pill_window() -> Option<ActiveWindow> {
    let clients: serde_json::Value = hyprctl_json(&["-j", "clients"])?;
    owned_window(&clients, std::process::id(), "Verenu Dictation Pill")
}

#[cfg(target_os = "linux")]
pub(crate) fn main_window() -> Option<ActiveWindow> {
    let clients: serde_json::Value = hyprctl_json(&["-j", "clients"])?;
    owned_window(&clients, std::process::id(), "Verenu")
}

/// Hyprland focuses every new window and opens it on the current workspace.
/// This rule holds one window back from both until `release_quiet_window`.
#[cfg(target_os = "linux")]
pub(crate) fn hold_quiet_window(title: &str, workspace: Option<i32>) {
    let place = workspace.filter(|id| *id > 0).map(|id| format!(r#", workspace = "{id} silent""#)).unwrap_or_default();
    run_lua(&format!(
        r#"verenu_quiet_window = hl.window_rule({{ match = {{ class = "^(com\\.verenu\\.app|[Vv]erenu)$", title = "^{title}$" }}, no_initial_focus = true{place} }})"#
    ));
}

#[cfg(target_os = "linux")]
pub(crate) fn release_quiet_window() {
    run_lua("if verenu_quiet_window then verenu_quiet_window:set_enabled(false) verenu_quiet_window = nil end");
}

#[cfg(target_os = "linux")]
fn run_lua(code: &str) {
    match socket_request(&format!("/eval {code}")) {
        Some(Ok(reply)) if reply.starts_with(b"ok") => {}
        Some(Ok(reply)) => log::warn!("Hyprland refused a window rule: {}", String::from_utf8_lossy(&reply)),
        Some(Err(error)) => log::warn!("Hyprland did not answer: {error}"),
        None => {}
    }
}

/// Opens the main window on the workspace and at the place it had, and gives it
/// focus only if it had that too and the user is still there.
#[cfg(target_os = "linux")]
pub(crate) fn show_where_it_was(window: &tauri::WebviewWindow, state: &crate::update_restart::WindowState) {
    let events = event_socket_path().and_then(|path| std::os::unix::net::UnixStream::connect(path).ok());
    let (window, state) = (window.clone(), state.clone());
    std::thread::spawn(move || {
        let user_stayed = state.focused && active_workspace() == state.workspace;
        if let (false, Some(events)) = (user_stayed, events) {
            wait_for_config_reload(events, RELOAD_EXPECTED, RELOAD_QUIET);
        }
        let used_before = active_window();
        hold_quiet_window("Verenu", state.workspace);
        window.show().ok();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let shown = loop {
            if let Some(shown) = main_window() {
                break Some(shown);
            }
            if std::time::Instant::now() >= deadline {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        release_quiet_window();
        let Some(shown) = shown else { return };
        if let Some(workspace) = state.workspace.filter(|id| *id > 0 && *id != shown.workspace.id) {
            let _ = move_to_workspace(&shown.address, workspace);
        }
        if let Some([x, y, width, height]) = state.area.filter(|_| shown.floating) {
            let _ = resize_window(&shown.address, width, height);
            let _ = move_window(&shown.address, x, y);
        }
        if user_stayed {
            let _ = focus(&shown.address);
        } else if let Some(used) = used_before.filter(|used| used.address != shown.address) {
            if active_window().is_some_and(|active| active.address == shown.address) {
                let _ = focus(&used.address);
            }
        }
    });
}

#[cfg(target_os = "linux")]
const RELOAD_EXPECTED: std::time::Duration = std::time::Duration::from_millis(1500);
#[cfg(target_os = "linux")]
const RELOAD_QUIET: std::time::Duration = std::time::Duration::from_millis(250);

/// Installing the shortcut at launch makes Hyprland read its config again,
/// which drops rules added while it runs. Returns once that is over, or after
/// `expected` when it does not happen.
#[cfg(target_os = "linux")]
fn wait_for_config_reload(mut events: std::os::unix::net::UnixStream, expected: std::time::Duration, quiet: std::time::Duration) {
    use std::io::Read;
    let started = std::time::Instant::now();
    let mut until = started + expected;
    let mut line = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        // A desktop that keeps reloading must not keep the window away.
        let left = until.min(started + expected * 2).saturating_duration_since(std::time::Instant::now());
        if left.is_zero() || events.set_read_timeout(Some(left)).is_err() {
            return;
        }
        let read = match events.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        for byte in &chunk[..read] {
            if *byte != b'\n' {
                line.push(*byte);
                continue;
            }
            if line.starts_with(b"configreloaded>>") {
                until = std::time::Instant::now() + quiet;
            }
            line.clear();
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod reload_wait_tests {
    use super::wait_for_config_reload;
    use std::io::Write;
    use std::time::{Duration, Instant};

    #[test]
    fn the_window_waits_for_the_reload_but_never_forever() {
        let wait = |send: &'static [u8]| {
            let (mut desktop, events) = std::os::unix::net::UnixStream::pair().unwrap();
            desktop.write_all(send).unwrap();
            let started = Instant::now();
            wait_for_config_reload(events, Duration::from_millis(600), Duration::from_millis(50));
            started.elapsed()
        };
        assert!(wait(b"activewindow>>a,configreloaded>>\nconfigreloaded>>\n") < Duration::from_millis(400));
        assert!(wait(b"workspace>>2\nopenwindow>>1,1,configreloaded>>\n") >= Duration::from_millis(590));
    }
}

#[cfg(target_os = "linux")]
fn active_workspace() -> Option<i32> {
    hyprctl_json::<Workspace>(&["-j", "activeworkspace"]).map(|workspace| workspace.id)
}

#[cfg(target_os = "linux")]
fn owned_window(clients: &serde_json::Value, pid: u32, title: &str) -> Option<ActiveWindow> {
    clients
        .as_array()?
        .iter()
        .find(|w| {
            w.get("title").and_then(|v| v.as_str()) == Some(title)
                && w.get("pid").and_then(|v| v.as_u64()) == Some(u64::from(pid))
        })
        .cloned()
        .and_then(|w| serde_json::from_value(w).ok())
}

#[cfg(target_os = "linux")]
const WINDOW_RULE_MARKERS: (&str, &str) = (
    "-- >>> Verenu window rules (do not edit) <<<",
    "-- <<< End Verenu window rules >>>",
);

/// Use Hyprland's own API rather than a version-specific Omarchy helper.
/// Tauri's GTK app ID comes from the bundle identifier, never the filename.
#[cfg(target_os = "linux")]
fn window_rule_block() -> String {
    let (start, end) = WINDOW_RULE_MARKERS;
    format!(r#"{start}
hl.window_rule({{ name = "verenu-main", match = {{ class = "^(com\\.verenu\\.app|[Vv]erenu)$", title = "^Verenu$" }}, float = true, center = true, min_size = {{ 1100, 700 }} }})
-- The pill animates itself. Effects on its window would play on top of that.
hl.window_rule({{ name = "verenu-pill", match = {{ class = "^(com\\.verenu\\.app|[Vv]erenu)$", title = "^Verenu Dictation Pill$" }}, float = true, pin = true, border_size = 0, rounding = 0, no_anim = true, no_blur = true, no_dim = true, no_shadow = true, opacity = "1 override 1 override", no_initial_focus = true }})
-- Omarchy's titlebar plugin puts a bar on every floating window. The field only
-- exists while the plugin is loaded, so guard it.
if hl.plugin and hl.plugin.hyprbars then
  hl.window_rule({{ name = "verenu-pill-titlebar", match = {{ class = "^(com\\.verenu\\.app|[Vv]erenu)$", title = "^Verenu Dictation Pill$" }}, ["hyprbars:no_bar"] = true }})
end
{end}"#)
}

#[cfg(target_os = "linux")]
pub(crate) fn ensure_window_rules() -> Result<(), String> {
    if !session_available() {
        return Ok(());
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config")))
        .ok_or_else(|| "XDG config directory is unavailable".to_string())?;
    let path = config.join("hypr/bindings.lua");
    let current = fs::read_to_string(&path)
        .map_err(|e| format!("cannot read Hyprland user bindings: {e}"))?;
    let (start, end) = WINDOW_RULE_MARKERS;
    let next = replace_managed_block(&current, start, end, &window_rule_block())?;
    if next != current {
        let tmp = path.with_extension(format!("lua.verenu-windows-{}.tmp", std::process::id()));
        fs::write(&tmp, next).map_err(|e| format!("cannot write Verenu window rules: {e}"))?;
        fs::rename(&tmp, &path).map_err(|e| format!("cannot install Verenu window rules: {e}"))?;
        let output = std::process::Command::new("hyprctl").arg("reload").output()
            .map_err(|e| format!("Hyprland window rule reload failed: {e}"))?;
        if !output.status.success() {
            return Err("Hyprland rejected Verenu window rules".into());
        }
    }
    let output = std::process::Command::new("hyprctl").arg("configerrors").output()
        .map_err(|e| format!("cannot validate Hyprland window rules: {e}"))?;
    let lines: Vec<String> = String::from_utf8_lossy(&output.stdout).lines().map(str::to_string).collect();
    if !output.status.success() || verenu_config_errors_present(&lines) {
        return Err("Hyprland reports configuration errors. Run hyprctl configerrors to inspect them.".into());
    }
    Ok(())
}

/// True when a `hyprctl configerrors` entry is caused by Verenu's own
/// generated config. Errors from other files, such as a broken Omarchy
/// script, must not count as Verenu failures or Verenu retries and reloads
/// forever. An entry counts when it names Verenu or a `_verenu_` binding, or
/// points at a line of `bindings.lua` inside a Verenu managed block.
#[cfg(target_os = "linux")]
pub(crate) fn verenu_config_error(error: &str, bindings_lua: &str) -> bool {
    let lower = error.to_lowercase();
    if lower.contains("verenu") {
        return true;
    }
    if !lower.contains("bindings.lua") {
        return false;
    }
    let digits: String = lower
        .split_once("bindings.lua")
        .map(|(_, rest)| rest)
        .unwrap_or("")
        .trim_start_matches(|c: char| c == ':' || c.is_whitespace() || c.is_alphabetic())
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let Ok(line) = digits.parse::<usize>() else {
        return true;
    };
    let mut inside = false;
    for (index, text) in bindings_lua.lines().enumerate() {
        if text.contains("-- >>> Verenu") {
            inside = true;
        }
        if index + 1 == line {
            return inside;
        }
        if text.contains("-- <<< End Verenu") {
            inside = false;
        }
    }
    false
}

#[cfg(target_os = "linux")]
pub(crate) fn verenu_config_errors_present(errors: &[String]) -> bool {
    let bindings = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config")))
        .and_then(|dir| fs::read_to_string(dir.join("hypr/bindings.lua")).ok())
        .unwrap_or_default();
    errors
        .iter()
        .filter(|error| !error.trim().is_empty())
        .any(|error| verenu_config_error(error, &bindings))
}

#[cfg(target_os = "linux")]
pub(crate) fn pill_window_after_show() -> Option<ActiveWindow> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(150);
    loop {
        if let Some(window) = pill_window() {
            return Some(window);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
}

/// The pointer in the compositor's global logical coordinates.
#[cfg(target_os = "linux")]
pub(crate) fn cursor_position() -> Option<(f64, f64)> {
    let position: serde_json::Value = hyprctl_json(&["-j", "cursorpos"])?;
    Some((position.get("x")?.as_f64()?, position.get("y")?.as_f64()?))
}

#[cfg(target_os = "linux")]
pub(crate) fn ensure_global_shortcut_binding(
    bindings: &[String],
    press_portal_id: &str,
    release_keycodes: &[u32],
) -> Result<(), String> {
    ensure_window_rules()?;
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })
        .ok_or_else(|| "XDG config directory is unavailable".to_string())?;
    let path = config.join("hypr/bindings.lua");
    let current =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let start = "-- >>> Verenu managed global shortcut (do not edit) <<<";
    let end = "-- <<< End Verenu managed global shortcut >>>";
    let scope = press_portal_id.rsplit_once(':').map_or("", |(scope, _)| scope);
    let release_id = format!("{scope}:dictate-release");
    let handsfree_id = format!("{scope}:dictate-double-tap");
    let block = global_shortcut_binding_block(
        start,
        end,
        bindings,
        press_portal_id,
        &release_id,
        &handsfree_id,
        release_keycodes,
    );
    let next = replace_managed_block(&current, start, end, &block)?;
    if next != current {
        let tmp = path.with_extension("lua.verenu.tmp");
        fs::write(&tmp, next).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
        fs::rename(&tmp, &path).map_err(|e| format!("cannot replace {}: {e}", path.display()))?;
    }

    // The portal action is session-scoped. Reload even when the generated
    // text is unchanged so Hyprland resolves hl.dsp.global() against the new
    // portal session after an app restart instead of retaining a dead action.
    let status = std::process::Command::new("hyprctl")
        .arg("reload")
        .status()
        .map_err(|e| format!("Hyprland reload failed: {e}"))?;
    if !status.success() {
        return Err("Hyprland rejected the updated Verenu binding".to_string());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn replace_managed_block(current: &str, start: &str, end: &str, block: &str) -> Result<String, String> {
    match (current.find(start), current.find(end)) {
        (Some(a), Some(b)) if a < b => Ok(format!("{}{}{}", &current[..a], block, &current[b + end.len()..])),
        (None, None) => Ok(format!("{}\n\n{}\n", current.trim_end(), block)),
        _ => Err("Incomplete or inverted Verenu shortcut markers".into()),
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn ensure_sub_app_capture_binding(chord: &str, capture_command: &str) -> Result<(), String> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })
        .ok_or_else(|| "XDG config directory is unavailable".to_string())?;
    let path = config.join("hypr/bindings.lua");
    let current =
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let block = sub_app_capture_binding_block(chord, capture_command);
    let (start, end) = SUB_APP_CAPTURE_MARKERS;
    let next = replace_managed_block(&current, start, end, &block)?;
    if next == current {
        return Ok(());
    }
    let tmp = path.with_extension("lua.verenu.tmp");
    fs::write(&tmp, next).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|e| format!("cannot replace {}: {e}", path.display()))?;
    let status = std::process::Command::new("hyprctl")
        .arg("reload")
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("Hyprland reload failed: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| "Hyprland rejected the Verenu sub-app capture binding".to_string())
}

#[cfg(target_os = "linux")]
const SUB_APP_CAPTURE_MARKERS: (&str, &str) = (
    "-- >>> Verenu sub-app capture (do not edit) <<<",
    "-- <<< End Verenu sub-app capture >>>",
);

#[cfg(target_os = "linux")]
fn sub_app_capture_binding_block(chord: &str, capture_command: &str) -> String {
    let (start, end) = SUB_APP_CAPTURE_MARKERS;
    let command = capture_command.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "{start}\n_verenu_capture_binding = hl.bind(\"{chord}\", hl.dsp.exec_cmd(\"{command}\"), {{ description = \"Verenu capture sub-app\" }})\n{end}"
    )
}

/// evdev media codes are translated to XKB codes by adding 8, just like the
/// compositor's modifier keycodes. These controls remain usable during a hold.
#[cfg(target_os = "linux")]
const NON_COMBO_KEYCODES: &[u32] = &[
    9, 65, 66, 37, 105, 50, 62, 64, 108, 133, 134,
    121, 122, 123,
    171, 172, 173, 174, 208, 209, 215,
    232, 233, 236, 237, 238, 251, 252, 256,
];

#[cfg(target_os = "linux")]
const GLOBAL_SHORTCUT_TEMPLATE: &str = r#"{start}
-- Portal action: {press_portal_id}
local verenu_dictate = hl.dsp.global("{press_portal_id}")
if _verenu_retire_binding then _verenu_retire_binding() end
_verenu_binding_generation = (_verenu_binding_generation or 0) + 1
local verenu_binding_generation = _verenu_binding_generation
if _verenu_dictation_bindings then
  for _, handle in ipairs(_verenu_dictation_bindings) do
    if tostring(handle) ~= 'HL.Keybind(expired)' then handle:remove() end
  end
end
_verenu_dictation_bindings = {}
local verenu_cancel = hl.dsp.global("{cancel_portal_id}")
local verenu_release = hl.dsp.global("{release_command}")
local verenu_handsfree = hl.dsp.global("{handsfree_command}")
local verenu_tap_cancel = hl.dsp.global("{tap_cancel_id}")
local verenu_release_armed = false
local verenu_release_scheduled = false
local verenu_release_generation = 0
local verenu_press_generation = 0
local verenu_mouse_companion_pending = false
local verenu_mouse_companion_held = false
local verenu_short_hold = false
local verenu_second_tap = false
local verenu_quick_tap_pending = false
local verenu_quick_tap_generation = 0
-- True once another key joins the held chord: the user is running some other
-- shortcut that happens to start with these modifiers (Omarchy has many
-- Super+Ctrl binds), not dictating.
local verenu_combo = false
local verenu_suppress_press = false
local verenu_key_released = false
local verenu_release_keycodes = { {release_keycodes} }
_verenu_keys_down = _verenu_keys_down or {}
local verenu_keys_down = _verenu_keys_down
for key in pairs(verenu_keys_down) do
  local configured = false
  for _, release_keycode in ipairs(verenu_release_keycodes) do
    if key == release_keycode then configured = true; break end
  end
  if not configured then verenu_keys_down[key] = nil end
end
local verenu_chord_keys = {}
local function verenu_key_held(key)
  if key == 37 or key == 105 then return verenu_keys_down[37] or verenu_keys_down[105] end
  if key == 64 or key == 108 then return verenu_keys_down[64] or verenu_keys_down[108] end
  if key == 50 or key == 62 then return verenu_keys_down[50] or verenu_keys_down[62] end
  if key == 133 or key == 134 then return verenu_keys_down[133] or verenu_keys_down[134] end
  return verenu_keys_down[key]
end
local verenu_ignored_keycodes = {}
for _, ignored in ipairs({ {ignored_keycodes} }) do
  verenu_ignored_keycodes[ignored] = true
end
local verenu_release_key = function(generation, action)
  if not verenu_release_armed or generation ~= verenu_release_generation then
    return
  end
  verenu_release_armed = false
  if action then hl.dispatch(action) end
  hl.dispatch(hl.dsp.submap("reset"))
  hl.timer(function()
    if generation == verenu_release_generation then verenu_release_scheduled = false end
  end, { timeout = 25, type = "oneshot" })
end
_verenu_retire_binding = function()
  if verenu_release_armed then
    verenu_release_armed = false
    local action = not verenu_second_tap and (verenu_short_hold and verenu_tap_cancel or verenu_release) or nil
    if not action then return end
    _verenu_retiring_binding = true
    hl.timer(function()
      hl.dispatch(action)
      _verenu_retiring_binding = false
    end, { timeout = 25, type = "oneshot" })
  end
end
local verenu_press = function()
  -- Hyprland runs this callback a second time when the last key of the chord
  -- lifts, because the first run dispatched a global shortcut. The key event
  -- always arrives first, so a run that follows a release is not a new press.
  if verenu_key_released then return end
  if verenu_binding_generation ~= _verenu_binding_generation or _verenu_retiring_binding or verenu_release_armed or verenu_release_scheduled then return end
  -- A chord pressed right after a combo is almost always the next combo.
  if verenu_suppress_press then
    return
  end
  verenu_combo = false
  verenu_release_scheduled = false
  verenu_press_generation = verenu_press_generation + 1
  local press_generation = verenu_press_generation
  -- Mouse firmware can append F13 to a modifier-only shortcut. Accept that
  -- companion only at the initial press; a later F13 is another shortcut.
  -- An accepted one stays ignored until the next press: a held F13 can repeat,
  -- with or without a release before each repeat.
  verenu_mouse_companion_held = false
  verenu_mouse_companion_pending = true
  hl.timer(function()
    if press_generation == verenu_press_generation then
      verenu_mouse_companion_pending = false
    end
  end, { timeout = 50, type = "oneshot" })
  if verenu_quick_tap_pending then
    -- The second physical press can arrive before the first release helper
    -- finishes its single-instance handoff. Decide the gesture here, where
    -- both key edges are still ordered by Hyprland.
    verenu_quick_tap_pending = false
    verenu_quick_tap_generation = verenu_quick_tap_generation + 1
    verenu_release_generation = verenu_release_generation + 1
    verenu_release_armed = true
    verenu_short_hold = false
    verenu_second_tap = true
    hl.dispatch(verenu_handsfree)
  else
    verenu_release_generation = verenu_release_generation + 1
    verenu_release_armed = true
    verenu_short_hold = true
    verenu_second_tap = false
    hl.dispatch(verenu_dictate)
  end
  hl.timer(function()
    if press_generation == verenu_press_generation then
      verenu_short_hold = false
    end
  end, { timeout = 700, type = "oneshot" })
end
hl.on("input.keyboard.key", function(keycode, _, state)
  if verenu_binding_generation ~= _verenu_binding_generation then return end
  verenu_key_released = state == 0
  local is_release_key = false
  for _, release_keycode in ipairs(verenu_release_keycodes) do
    if keycode == release_keycode then is_release_key = true; break end
  end
  if is_release_key and state == 1 then verenu_keys_down[keycode] = true end
  if is_release_key and state == 0 then
    if verenu_release_armed and not verenu_release_scheduled then
      verenu_chord_keys = {}
      for key in pairs(verenu_keys_down) do verenu_chord_keys[key] = true end
    end
    verenu_keys_down[keycode] = nil
  end
  if state == 1 and not is_release_key and not verenu_ignored_keycodes[keycode] and verenu_quick_tap_pending then
    verenu_quick_tap_pending = false
  end
  if not verenu_release_armed then
    if state == 1 and is_release_key and verenu_release_scheduled then
      local complete = next(verenu_chord_keys) ~= nil
      for key in pairs(verenu_chord_keys) do
        if not verenu_key_held(key) then complete = false; break end
      end
      if complete then
        verenu_release_scheduled = false
        verenu_press()
      end
    end
    return
  end
  if state == 1 then
    if verenu_release_scheduled then
      if not is_release_key and not verenu_ignored_keycodes[keycode] then
        verenu_combo = true
        verenu_quick_tap_pending = false
        verenu_release_armed = false
        verenu_release_generation = verenu_release_generation + 1
        verenu_suppress_press = true
        hl.timer(function()
          verenu_suppress_press = false
          verenu_release_scheduled = false
        end, { timeout = 400, type = "oneshot" })
        hl.dispatch(verenu_cancel)
        return
      end
      if is_release_key and not verenu_suppress_press and not verenu_combo then
        local complete = next(verenu_chord_keys) ~= nil
        for key in pairs(verenu_chord_keys) do
          if not verenu_key_held(key) then complete = false; break end
        end
        if complete then
          verenu_release_armed = false
          verenu_release_scheduled = false
          verenu_press()
          return
        end
      end
      return
    end
    if keycode == 191 and (verenu_mouse_companion_pending or verenu_mouse_companion_held) then
      verenu_mouse_companion_held = true
      return
    end
    if not verenu_combo and not verenu_ignored_keycodes[keycode] then
      verenu_combo = true
      hl.dispatch(verenu_cancel)
    end
    return
  end
  if state ~= 0 then
    return
  end
  if verenu_release_scheduled then return end
  for _, release_keycode in ipairs(verenu_release_keycodes) do
    if keycode == release_keycode then
      verenu_release_scheduled = true
      if verenu_second_tap then
        local generation = verenu_release_generation
        hl.timer(function()
          verenu_release_key(generation, nil)
        end, { timeout = 25, type = "oneshot" })
        return
      end
      if verenu_combo then
        -- Not a tap: it must not arm the double-tap hands-free gesture, and
        -- the next chord press is swallowed for a moment.
        verenu_short_hold = false
        verenu_suppress_press = true
        hl.timer(function()
          verenu_suppress_press = false
        end, { timeout = 400, type = "oneshot" })
      end
      if verenu_short_hold then
        verenu_quick_tap_pending = true
        verenu_quick_tap_generation = verenu_quick_tap_generation + 1
        local tap_generation = verenu_quick_tap_generation
        hl.timer(function()
          if tap_generation == verenu_quick_tap_generation then
            verenu_quick_tap_pending = false
          end
        end, { timeout = 350, type = "oneshot" })
      end
      local generation = verenu_release_generation
      local is_tap = verenu_short_hold
      if is_tap then
        hl.timer(function()
          verenu_release_key(generation, verenu_tap_cancel)
        end, { timeout = 350, type = "oneshot" })
      else
        verenu_release_key(generation, verenu_release)
      end
      return
    end
  end
end)
{binds}
{end}"#;

#[cfg(target_os = "linux")]
fn global_shortcut_binding_block(
    start: &str,
    end: &str,
    bindings: &[String],
    press_portal_id: &str,
    release_command: &str,
    handsfree_command: &str,
    release_keycodes: &[u32],
) -> String {
    // Lua dispatchers are registered with Hyprland as generic `__lua`
    // handlers. Hyprland 0.56 can miss modifier-only release binds and the
    // matching global-shortcut release event. Watch the compositor's raw
    // keyboard event stream instead, but arm that watcher only after the
    // Verenu press bind fires so ordinary modifier releases remain untouched.
    let binds = bindings
        .iter()
        .map(|binding| {
            format!(
                "_verenu_dictation_bindings[#_verenu_dictation_bindings + 1] = hl.bind(\"{binding}\", verenu_press, {{ description = \"Verenu dictation\", submap_universal = true }})"
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let release_list = release_keycodes
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let cancel_portal_id = press_portal_id.rsplit_once(':').map_or_else(
        || "cancel-chord".to_string(),
        |(scope, _)| format!("{scope}:cancel-chord"),
    );
    let tap_cancel_id = press_portal_id.rsplit_once(':').map_or_else(
        || "dictate-tap-cancel".to_string(),
        |(scope, _)| format!("{scope}:dictate-tap-cancel"),
    );
    let ignored_keycodes = release_keycodes
        .iter()
        .chain(NON_COMBO_KEYCODES.iter())
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let release_command = release_command.replace('\\', "\\\\").replace('"', "\\\"");
    let handsfree_command = handsfree_command.replace('\\', "\\\\").replace('"', "\\\"");
    GLOBAL_SHORTCUT_TEMPLATE
        .replace("{start}", start)
        .replace("{end}", end)
        .replace("{press_portal_id}", press_portal_id)
        .replace("{cancel_portal_id}", &cancel_portal_id)
        .replace("{tap_cancel_id}", &tap_cancel_id)
        .replace("{release_command}", &release_command)
        .replace("{handsfree_command}", &handsfree_command)
        .replace("{release_keycodes}", &release_list)
        .replace("{ignored_keycodes}", &ignored_keycodes)
        .replace("{binds}", &binds)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn active_window() -> Option<()> {
    None
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    #[cfg(target_os = "linux")]
    fn config_errors_only_count_when_they_are_verenus() {
        use crate::core::hyprland::verenu_config_error;
        let file = "a\n-- >>> Verenu managed global shortcut (do not edit) <<<\nhl.bind()\n-- <<< End Verenu managed global shortcut >>>\nz\n";
        let other = "/home/u/.local/share/omarchy/default/hypr/monitor-workspaces.lua:336: HLMonitor.set_workspace: expected a workspace object";
        assert!(!verenu_config_error(other, file));
        assert!(!verenu_config_error("/home/u/.config/hypr/bindings.lua:1: oops", file));
        assert!(verenu_config_error("/home/u/.config/hypr/bindings.lua:3: oops", file));
        assert!(verenu_config_error("bad _verenu_copy_binding", file));
        assert!(verenu_config_error("Config error in file bindings.lua", file));
    }

    #[test]
    fn socket_exchange_sends_exact_command_and_reads_all_response_fragments() {
        use std::io::{Read, Write};
        let (client, mut compositor) = std::os::unix::net::UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut request = [0; 9];
            compositor.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"j/clients");
            compositor.write_all(b"[{\"address\":").unwrap();
            compositor.write_all(b"\"pill\"}]").unwrap();
        });
        let response = super::socket_exchange(client, "j/clients").unwrap();
        server.join().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&response).unwrap();
        assert_eq!(value[0]["address"], "pill");
    }

    #[test]
    fn socket_exchange_preserves_compositor_errors_without_replaying_dispatch() {
        use std::io::{Read, Write};
        let (client, mut compositor) = std::os::unix::net::UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut request = [0; 14];
            compositor.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"/dispatch test");
            compositor.write_all(b"error: fixture").unwrap();
        });
        assert_eq!(super::socket_exchange(client, "/dispatch test").unwrap(), b"error: fixture");
        server.join().unwrap();
    }

    #[test]
    fn fresh_window_rules_are_installed_idempotently_and_upgrade_dev_rules() {
        let (start, end) = super::WINDOW_RULE_MARKERS;
        let block = super::window_rule_block();
        let personal = "-- personal bindings\nhl.bind('SUPER + A', 'custom')\n";
        let fresh = super::replace_managed_block(personal, start, end, &block).unwrap();
        assert!(fresh.starts_with(personal));
        assert_eq!(super::replace_managed_block(&fresh, start, end, &block).unwrap(), fresh);
        let old = format!("{personal}{start}\no.window({{ class = '^verenu$' }}, {{ float = true }})\n{end}\n-- personal tail");
        let upgraded = super::replace_managed_block(&old, start, end, &block).unwrap();
        assert!(upgraded.starts_with(personal));
        assert!(upgraded.ends_with("\n-- personal tail"));
        assert!(!upgraded.contains("^verenu$"));
        assert_eq!(upgraded.matches("name = \"verenu-pill\"").count(), 1);
        assert!(block.contains("no_initial_focus = true"));
        assert!(!block.contains("no_focus = true"));
    }

    #[test]
    fn pill_rule_upgrade_disables_compositor_effects_only_for_the_pill() {
        let (start, end) = super::WINDOW_RULE_MARKERS;
        let block = super::window_rule_block();
        let previous = block.replace("no_anim = true, no_blur = true, no_dim = true, no_shadow = true, ", "");
        assert_ne!(previous, block);
        let current = format!("-- personal head\n{previous}\n-- personal tail");
        let upgraded = super::replace_managed_block(&current, start, end, &block).unwrap();
        assert_eq!(upgraded, format!("-- personal head\n{block}\n-- personal tail"));
        let pill = upgraded.lines().find(|line| line.contains("name = \"verenu-pill\"")).unwrap();
        assert!(pill.contains("title = \"^Verenu Dictation Pill$\""));
        for effect in ["no_anim", "no_blur", "no_dim", "no_shadow"] {
            assert!(pill.contains(&format!("{effect} = true")), "{effect}");
        }
        let main = upgraded.lines().find(|line| line.contains("name = \"verenu-main\"")).unwrap();
        assert!(!main.contains("no_blur"));
        assert!(!main.contains("no_anim"));
        assert!(!main.contains("no_shadow"));
        assert_eq!(super::replace_managed_block(&upgraded, start, end, &block).unwrap(), upgraded);
    }

    #[test]
    fn shortcut_upgrade_replaces_the_installed_block() {
        let (start, end) = (
            "-- >>> Verenu managed global shortcut (do not edit) <<<",
            "-- <<< End Verenu managed global shortcut >>>",
        );
        let block = global_shortcut_binding_block(
            start, end, &["CTRL + Super_L".to_string()],
            "app:dictate", "release", "handsfree", &[37, 133],
        );
        // The block that shipped before an accepted F13 stayed ignored.
        let previous = block.replace(" or verenu_mouse_companion_held)", ")");
        assert_ne!(previous, block);
        let installed = format!("-- personal head\n{previous}\n-- personal tail");
        let upgraded = super::replace_managed_block(&installed, start, end, &block).unwrap();
        assert_eq!(upgraded, format!("-- personal head\n{block}\n-- personal tail"));
    }

    #[test]
    fn window_policy_matches_release_identity_and_size_contract() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_ne!(config["app"]["enableGTKAppId"], true);
        assert_eq!(config["identifier"], "com.verenu.app");
        assert_eq!(super::WINDOW_CLASS, "Verenu");
        super::initialize_app_identity();
        assert_eq!(gtk::glib::prgname().as_deref(), Some(super::WINDOW_CLASS));
        assert_eq!(config["app"]["windows"][0]["minWidth"], 1100);
        assert_eq!(config["app"]["windows"][0]["minHeight"], 700);
        let block = super::window_rule_block();
        assert!(block.contains(r#"class = "^(com\\.verenu\\.app|[Vv]erenu)$""#));
        assert!(block.contains("center = true"));
        assert!(block.contains("min_size = { 1100, 700 }"));
    }

    #[test]
    fn pill_lookup_survives_renamed_release_binaries_and_rejects_other_processes() {
        for class in ["verenu", "Verenu", "verenu-0.20.0", "com.verenu.app"] {
            let clients = serde_json::json!([
                { "class": class, "title": "Verenu Dictation Pill", "pid": 99, "address": "other" },
                { "class": class, "title": "Verenu", "pid": 42, "address": "main" },
                { "class": class, "title": "Verenu Dictation Pill", "pid": 42, "address": "pill" }
            ]);
            assert_eq!(super::owned_window(&clients, 42, "Verenu Dictation Pill").unwrap().address, "pill");
            assert!(super::owned_window(&clients, 43, "Verenu Dictation Pill").is_none());
        }
    }

    #[test]
    fn media_controls_are_not_competing_chords_but_letters_are() {
        for key in [121, 122, 123, 171, 172, 173, 174, 232, 233, 256] {
            assert!(super::NON_COMBO_KEYCODES.contains(&key));
        }
        for key in [38, 39, 40, 41, 67] {
            assert!(!super::NON_COMBO_KEYCODES.contains(&key));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn managed_blocks_reject_partial_or_inverted_markers() {
        for current in ["START", "END", "END\nSTART"] {
            assert!(super::replace_managed_block(current, "START", "END", "replacement").is_err());
        }
        assert_eq!(super::replace_managed_block("before START old END after", "START", "END", "new").unwrap(), "before new after");
    }
    use super::{global_shortcut_binding_block, HyprMonitor, LogicalMonitor};

    #[test]
    #[ignore = "requires a Lua interpreter; executes generated bindings with a fake compositor"]
    fn generated_lua_handles_double_taps_mouse_chords_and_combo_rejection() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let block = global_shortcut_binding_block(
            "-- START",
            "-- END",
            &["CTRL + Super_L".to_string(), "SUPER + Control_L".to_string()],
            "app:dictate",
            "release",
            "handsfree",
            &[37, 105, 133, 134],
        );
        let source = include_str!("../../../tests/fixtures/hyprland-gestures.lua");
        for marker in ["__VERENU_GENERATED_WINDOW_RULES__()", "__VERENU_GENERATED_BINDINGS__()", "__VERENU_ALTERNATE_BINDINGS__()"] {
            assert!(source.contains(marker), "hyprland gesture fixture missing sentinel {marker}");
        }
        let fixture = source
            .replace("__VERENU_GENERATED_WINDOW_RULES__()", &super::window_rule_block())
            .replace("__VERENU_GENERATED_BINDINGS__()", &block)
            .replace("__VERENU_ALTERNATE_BINDINGS__()", &global_shortcut_binding_block(
                "-- ALT START", "-- ALT END", &["CTRL + SPACE".to_string()],
                "app:dictate", "release", "handsfree", &[37, 105, 65],
            ));
        assert!(!fixture.contains("__VERENU_"), "hyprland gesture fixture left an unreplaced sentinel");
        let mut child = Command::new("lua")
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("Lua interpreter is required for this native fixture");
        child.stdin.take().unwrap().write_all(fixture.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn scaled_monitor_converts_mode_pixels_before_adding_layout_origin() {
        let monitor = HyprMonitor {
            x: 0,
            y: 1080,
            width: 2560,
            height: 1440,
            scale: 1.25,
            refresh_rate: 200.0,
            reserved: [0, 26, 0, 0],
            focused: true,
        };

        assert_eq!(
            monitor.logical_work_area(),
            LogicalMonitor {
                x: 0.0,
                y: 1080.0,
                work_x: 0.0,
                work_y: 1106.0,
                work_width: 2048.0,
                work_height: 1126.0,
                scale: 1.25,
                refresh: 200.0,
            }
        );
        assert!(monitor.contains(1024.0, 2000.0));
        assert!(!monitor.contains(1024.0, 2300.0));
    }

    #[test]
    fn sub_app_capture_block_binds_the_fixed_chord_to_the_handoff() {
        let block = super::sub_app_capture_binding_block(
            "CTRL + ALT + SHIFT + S",
            "'/usr/bin/verenu' --verenu-capture-sub-app",
        );
        assert!(block.starts_with(super::SUB_APP_CAPTURE_MARKERS.0));
        assert!(block.ends_with(super::SUB_APP_CAPTURE_MARKERS.1));
        assert!(block.contains(
            "hl.bind(\"CTRL + ALT + SHIFT + S\", hl.dsp.exec_cmd(\"'/usr/bin/verenu' --verenu-capture-sub-app\"), { description = \"Verenu capture sub-app\" })"
        ));
    }

    #[test]
    fn global_shortcut_binding_forwards_press_and_release() {
        let block = global_shortcut_binding_block(
            "START",
            "END",
            &["CTRL + SPACE".to_string()],
            "app:dictate",
            "app:dictate-release",
            "app:dictate-double-tap",
            &[65],
        );

        assert!(block.contains("local verenu_dictate = hl.dsp.global(\"app:dictate\")"));
        assert!(block.contains(
            "local verenu_release = hl.dsp.global(\"app:dictate-release\")"
        ));
        assert!(block.contains(
            "local verenu_handsfree = hl.dsp.global(\"app:dictate-double-tap\")"
        ));
        assert!(block.contains("local verenu_tap_cancel = hl.dsp.global(\"app:dictate-tap-cancel\")"));
        assert!(block.contains("local verenu_quick_tap_pending = false"));
        assert!(block.contains("hl.dispatch(verenu_handsfree)"));
        assert!(block.contains(
            "hl.on(\"input.keyboard.key\", function(keycode, _, state)"
        ));
        assert!(block.contains("local verenu_release_keycodes = { 65 }"));
        assert!(block.contains("local verenu_cancel = hl.dsp.global(\"app:cancel-chord\")"));
        assert!(block.contains(
            "for _, ignored in ipairs({ 65, 9, 65, 66, 37, 105, 50, 62, 64, 108, 133, 134, 121, 122, 123,"
        ));
        assert!(block.contains("type = \"oneshot\""));
        assert!(block.contains(
            "hl.bind(\"CTRL + SPACE\", verenu_press, { description = \"Verenu dictation\", submap_universal = true })"
        ));
    }

    #[test]
    fn global_shortcut_binding_supports_both_modifier_press_orders() {
        let block = global_shortcut_binding_block(
            "START",
            "END",
            &[
                "CTRL + Super_L".to_string(),
                "SUPER + Control_L".to_string(),
            ],
            "app:dictate",
            "/usr/bin/verenu --verenu-hotkey-release",
            "/usr/bin/verenu --verenu-hotkey-handsfree",
            &[37, 133],
        );

        for binding in ["CTRL + Super_L", "SUPER + Control_L"] {
            assert!(block.contains(&format!(
                "hl.bind(\"{binding}\", verenu_press, {{ description = \"Verenu dictation\", submap_universal = true }})"
            )));
        }
        assert!(block.contains("local verenu_release_keycodes = { 37, 133 }"));
    }

    #[test]
    fn global_shortcut_binding_escapes_commands_for_lua_strings() {
        let block = global_shortcut_binding_block(
            "START",
            "END",
            &["CTRL + SPACE".to_string()],
            "app:dictate",
            r#"C:\Program Files\Verenu\verenu.exe --release "quoted""#,
            r#"C:\Program Files\Verenu\verenu.exe --handsfree"#,
            &[65],
        );

        assert!(block.contains(
            r#"local verenu_release = hl.dsp.global("C:\\Program Files\\Verenu\\verenu.exe --release \"quoted\"")"#
        ));
        assert!(block.contains(
            r#"local verenu_handsfree = hl.dsp.global("C:\\Program Files\\Verenu\\verenu.exe --handsfree")"#
        ));
    }
}
