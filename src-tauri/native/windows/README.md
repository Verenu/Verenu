# Windows extended title bar bridge

Verenu keeps Tauri's decorated top-level HWND and passes that HWND to this small C++/WinRT DLL. The bridge loads the Windows App SDK files beside `Verenu.exe`, resolves the HWND through `GetWindowIdFromWindow`, and enables `AppWindowTitleBar.ExtendsContentIntoTitleBar`. Windows continues to create and own the caption-control HWND and non-client hit testing.

`build.rs` restores and builds the project only on Windows. It stages the Windows App SDK 1.8 files into `native/windows/runtime/<architecture>`, from the two component packages that `Verenu.WindowsChrome.vcxproj` names. Tauri maps that directory to the installer resource root, so the bridge, runtime DLLs, and PRI files are installed beside `Verenu.exe`. `build.rs` also links the list of their classes into the manifest of `Verenu.exe`, which is where Windows looks them up. The app never uses, needs, or installs Microsoft's shared runtime, so do not call `MddBootstrapInitialize`: it only finds that one and fails on a PC without it.

If any of this fails, Verenu logs the reason and the window keeps the title bar Windows draws. `windows_titlebar::is_extended` tells the two apart, and the page gets a title bar height of 0.

The C ABI is intentionally narrow: enable the extended title bar, refresh theme and metrics, and read metrics. All geometry returned by Windows is in physical pixels. Rust converts it to CSS pixels before emitting it to Svelte.
