//! What kind of text a window holds, from its process name or window class.
use super::Surface;

/// `foot`, `org.wezfurlong.wezterm`, `windowsterminal.exe`, `iterm2.app`: matched as a part of the name.
const TERMINALS: &[&str] = &[
    "foot",
    "kitty",
    "alacritty",
    "ghostty",
    "wezterm",
    "konsole",
    "gnome-terminal",
    "org.gnome.console",
    "xterm",
    "org.omarchy.",
    "tui.",
    "windowsterminal",
    "conhost",
    "powershell",
    "pwsh",
    "mintty",
    "tabby",
    "terminal.app",
    "iterm",
    "warp.app",
];
/// Names too short to look for inside others.
const TERMINALS_EXACT: &[&str] = &["cmd", "hyper", "warp", "terminal"];
const EDITORS: &[&str] = &[
    "vscod",
    "code-oss",
    "code-insiders",
    "visual studio code",
    "windsurf",
    "sublime",
    "jetbrains",
    "intellij",
    "pycharm",
    "webstorm",
    "rustrover",
    "goland",
    "clion",
    "phpstorm",
    "rider",
    "android studio",
    "devenv",
    "xcode",
    "neovide",
    "emacs",
    "notepad++",
    "kate",
    "lapce",
    "helix",
];
const EDITORS_EXACT: &[&str] = &[
    "code",
    "cursor",
    "zed",
    "dev.zed.zed",
    "studio64",
    "nova",
    "fleet",
];
const CHATS: &[&str] = &[
    "slack",
    "discord",
    "vesktop",
    "telegram",
    "signal",
    "whatsapp",
    "teams",
    "element",
    "messenger",
    "mattermost",
    "zulip",
    "fractal",
    "beeper",
    "claude",
    "chatgpt",
    "t3code",
    "t3-code",
    "t3 code",
    "com.apple.mobilesms",
];
const CHATS_EXACT: &[&str] = &["messages", "caprine", "weixin", "wechat", "line", "viber"];

fn listed(name: &str, parts: &[&str], exact: &[&str]) -> bool {
    parts.iter().any(|p| name.contains(p))
        || exact.contains(&name.trim_end_matches(".exe").trim_end_matches(".app"))
}

fn is_terminal(app: &str) -> bool {
    listed(&app.to_ascii_lowercase(), TERMINALS, TERMINALS_EXACT)
}

pub fn of(app: &str, target_id: usize) -> Surface {
    let name = app.to_ascii_lowercase();
    if name.is_empty() {
        Surface::Unknown
    } else if is_terminal(&name) {
        Surface::Terminal
    } else if listed(&name, EDITORS, EDITORS_EXACT) {
        Surface::Code
    } else if listed(&name, CHATS, CHATS_EXACT) {
        Surface::Chat
    } else if crate::core::window_context::is_browser_target(app, target_id) {
        Surface::Browser
    } else {
        Surface::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_every_platform() {
        for (app, surface) in [
            ("foot", Surface::Terminal),
            ("org.omarchy.terminal", Surface::Terminal),
            ("WindowsTerminal.exe", Surface::Terminal),
            ("cmd.exe", Surface::Terminal),
            ("iterm2.app", Surface::Terminal),
            ("Code.exe", Surface::Code),
            ("code", Surface::Code),
            ("jetbrains-idea", Surface::Code),
            ("Cursor.exe", Surface::Code),
            ("slack.exe", Surface::Chat),
            ("discord", Surface::Chat),
            ("messages.app", Surface::Chat),
            ("notepad.exe", Surface::Unknown),
            ("org.gnome.TextEditor", Surface::Unknown),
            ("", Surface::Unknown),
        ] {
            assert_eq!(of(app, 0), surface, "{app}");
        }
    }
}
