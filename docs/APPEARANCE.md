# Appearance and settings

Open **Settings -> Appearance** to change how Verenu looks. Appearance preferences are stored locally and apply to the main window and dictation pill. **Settings -> General** also has the System, Light, and Dark switch. In 0.21.0 beta, all appearance controls are under General.

The page starts with a small picture of the app. It is drawn from the app's own components and colors, so it shows what a look really does. Switch it between **Home**, **Insights**, and **Settings**. The text in it is sample text, never your dictations.

Every choice on the page applies at once. A bar at the bottom names the last change and offers **Undo**; **Ctrl+Z** (**Cmd+Z** on macOS) does the same. Undo goes back up to 20 changes and starts fresh when you leave the page or open the theme editor. **Reset** returns to System, the standard accent, and Inter, and can be undone too.

## Mode

- **System** follows the current Windows, macOS, or Android appearance. On Linux with an Omarchy theme, it follows that theme.
- **Light** uses neutral near-white backgrounds.
- **Dark** uses neutral charcoal backgrounds.

Backgrounds, dividers, and text stay neutral so the accent color remains distinct.

## Pill position

Under Appearance, **Pill position** puts the dictation pill at the bottom, top, left, or right of the screen. Click an edge in the diagram, or use the arrow keys. The pill shows itself there for a moment.

- The pill appears on the monitor you dictate into and keeps clear of docks, bars, and taskbars.
- On the left and right it stands upright. Messages open toward the middle of the screen.
- Linux on Hyprland and X11 supports all four edges. Other Wayland desktops, such as GNOME and KDE, decide where windows go, so the setting is turned off there.
- On Android, the pill follows the keyboard instead. Its position is under **Settings -> General**.

## Themes

A theme colors the whole app. Your saved themes come first, under **Yours**, followed by the built-in ones, sorted into **Dark** and **Light**: Catppuccin Mocha and Latte, Tokyo Night, Nord, Gruvbox Dark and Light, Solarized Light, Dracula, Rosé Pine and Rosé Pine Dawn, Everforest, Kanagawa, One Dark, GitHub Light, and Paper. Click a card to use it. Themes are available on Windows, macOS, and Linux.

An accent you pick stays when you switch themes. An accent saved with one of your own themes belongs to that theme and does not follow you to the next.

### Theme editor

**Create theme**, or the pencil on any card, opens the editor in the bottom-right corner. It stays open while you move around the app, and every change shows in the whole window.

- **Light** or **Dark** starts you from a readable base. The brightness of the background decides which one a theme is, which also sets the title bar, tray icon, and window controls.
- Set **Background**, **Text**, **Accent**, **Sidebar**, and **Cards**. Accent, Sidebar, and Cards can stay on **Auto**, where Verenu works them out. Text follows the background until you choose your own.
- One line says whether everything is easy to read. If something is not, it says what and where, and **Fix** changes only that color.
- **Save theme** stores it under its name and uses it. **Cancel**, Escape, or the close button go back to what was there before, and ask first if you changed something. **Start over** drops your changes and keeps the editor open. Editing a built-in theme saves a copy.
- Deleting the theme in use leaves its colors in place until you pick another.

If a save fails, the editor stays open with your draft and shows the error. Nothing is half applied.

Verenu works out borders, quieter text, hover colors, shadows, and the dictation pill from these colors. When a text color would be too weak on the page, the sidebar, or a card, Verenu shows a stronger shade. Success, warning, and error colors stay Verenu's own. Themes stay on the device and are included in backups, but are not synced. There is no separate import or export for themes.

### Omarchy theme

On Linux with Omarchy, System reads the active theme's `colors.toml` and applies it to surfaces, text, borders, the dictation pill, tray icons, and the default accent. Text stays neutral (white on dark themes, near-black on light ones) rather than taking the theme's tint. Error, success, and warning colors come from the theme's red, green, and yellow when those are vivid enough to read as status; monochrome themes keep Verenu's own so status stays visible. `omarchy theme set` applies live without restarting Verenu.

The accent defaults to the Omarchy theme's accent (or the text color, for a theme without one), and an accent you pick takes precedence. Custom themes are the only ones that use their own text color for text.

Some Omarchy themes name a sidebar color lighter than the page, or a card color darker than it. Verenu ignores those and works out its own, so cards always look raised.

## Accent color

The accent colors actions, selected items, focus rings, and live things such as the recording level and charts. Choose a preset, or the **+** to pick your own or enter a six-digit hex color. Verenu works out a soft background and readable text for it in light and dark.

The first choice is the default: black in light mode, white in dark mode, or the theme's own accent. Charts and live things are blue while the default is in use. The accent does not tint the page background.

## Interface font

Choose Inter, the platform's system font, or JetBrains Mono.

## Finding a setting

Use the search field at the top of the settings sidebar to find a preference by name or related term. Selecting a result opens its section, scrolls the preference into view, and briefly marks its position at the left edge.
