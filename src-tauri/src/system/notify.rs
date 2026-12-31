use tauri::AppHandle;
#[cfg(not(target_os = "linux"))]
use tauri_plugin_notification::NotificationExt;

#[cfg(windows)]
const WINDOWS_TOAST_APP_ID: &str = "com.verenu.app";

#[cfg(all(windows, debug_assertions))]
static WINDOWS_TOAST_SHORTCUT_ICON: std::sync::Mutex<Option<std::path::PathBuf>> =
    std::sync::Mutex::new(None);

#[derive(Clone, Copy)]
enum NotificationDestination {
    Home,
    Models,
}

impl NotificationDestination {
    #[cfg(windows)]
    const fn event_payload(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Models => "models",
        }
    }
}

fn show(
    app: &AppHandle,
    title: &str,
    body: impl Into<String>,
    destination: NotificationDestination,
) -> Result<(), String> {
    let body = body.into();

    #[cfg(not(windows))]
    let _ = destination;

    #[cfg(windows)]
    {
        if let Err(err) = show_windows(app, title, &body, destination) {
            log::debug!("notify: {title} native notification failed: {err}");
        } else {
            return Ok(());
        }
    }

    #[cfg(target_os = "linux")]
    let result = {
        let _ = app;
        show_linux(linux_notification(title, &body))
    };
    #[cfg(not(target_os = "linux"))]
    let result = app.notification().builder().title(title).body(body).show();
    if let Err(err) = result {
        log::warn!("notify: {title} notification failed: {err}");
        return Err(err.to_string());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn linux_notification(title: &str, body: &str) -> notify_rust::Notification {
    let mut notification = notify_rust::Notification::new();
    notification
        .appname("Verenu")
        .icon("verenu")
        .hint(notify_rust::Hint::DesktopEntry("verenu".to_owned()))
        .summary(title)
        .body(body);
    notification
}

#[cfg(target_os = "linux")]
fn show_linux(notification: notify_rust::Notification) -> Result<(), String> {
    // notify-rust's blocking API shares one runtime between calls and leaves the
    // connection open on it. This runtime closes it when it ends. It needs its
    // own thread, because callers may already be on a Tokio worker. Waiting also
    // lets us return the daemon's acknowledgement instead of the plugin's
    // fire-and-forget success, so failed update/service sends can retry.
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| err.to_string())?
            .block_on(notification.show_async())
            .map(|_| ())
            .map_err(|err| err.to_string())
    })
    .join()
    .map_err(|_| "Linux notification delivery thread failed.".to_owned())?
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::{linux_notification, show_linux};
    use std::collections::HashMap;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };

    type ReceivedNotification = (String, String, String, String, String);

    struct NotificationServer {
        reject: Arc<AtomicBool>,
        received: Arc<Mutex<Vec<ReceivedNotification>>>,
    }

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl NotificationServer {
        #[allow(clippy::too_many_arguments)]
        fn notify(
            &self,
            app_name: String,
            _replaces_id: u32,
            app_icon: String,
            summary: String,
            body: String,
            _actions: Vec<String>,
            hints: HashMap<String, zbus::OwnedVariant>,
            _expire_timeout: i32,
        ) -> zbus::fdo::Result<u32> {
            if self.reject.load(Ordering::SeqCst) {
                return Err(zbus::fdo::Error::Failed(
                    "Synthetic delivery rejection".to_owned(),
                ));
            }
            let desktop_entry = hints
                .get("desktop-entry")
                .and_then(|value| <&str>::try_from(value).ok())
                .unwrap_or_default()
                .to_owned();
            self.received
                .lock()
                .unwrap()
                .push((app_name, app_icon, summary, body, desktop_entry));
            Ok(1)
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated D-Bus session via dbus-run-session"]
    async fn linux_notification_delivery_from_tokio() {
        let reject = Arc::new(AtomicBool::new(false));
        let received = Arc::new(Mutex::new(Vec::new()));
        let server = zbus::connection::Builder::session()
            .name("org.freedesktop.Notifications")
            .serve_at(
                "/org/freedesktop/Notifications",
                NotificationServer {
                    reject: reject.clone(),
                    received: received.clone(),
                },
            )
            .build()
            .await
            .unwrap();

        let bus = zbus::fdo::DBusProxy::new(&server).await.unwrap();
        let connections = bus.list_names().await.unwrap().len();
        show_linux(linux_notification(
            "Model ready",
            "Synthetic model is ready.",
        ))
        .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while bus.list_names().await.unwrap().len() > connections {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("a sent notification must close its connection");
        assert_eq!(
            *received.lock().unwrap(),
            vec![(
                "Verenu".to_owned(),
                "verenu".to_owned(),
                "Model ready".to_owned(),
                "Synthetic model is ready.".to_owned(),
                "verenu".to_owned(),
            )]
        );
        reject.store(true, Ordering::SeqCst);
        let error = show_linux(linux_notification(
            "Verenu service notice",
            "Synthetic notice.",
        ))
        .unwrap_err();
        assert!(error.contains("Synthetic delivery rejection"), "{error}");
        assert_eq!(received.lock().unwrap().len(), 1);
        reject.store(false, Ordering::SeqCst);
        show_linux(linux_notification(
            "Verenu service notice",
            "Synthetic notice.",
        ))
        .unwrap();
        assert_eq!(received.lock().unwrap().len(), 2);
        drop(bus);
        drop(server);
        assert!(show_linux(linux_notification(
            "Verenu update available",
            "Synthetic update."
        ))
        .is_err());
    }
}

pub fn notify_cleanup_failed(app: &AppHandle) {
    let _ = show(
        app,
        "Cleanup failed",
        "Transcription succeeded. Your uncleaned text was preserved.",
        NotificationDestination::Models,
    );
}

#[cfg(target_os = "linux")]
pub fn notify_echo_cancellation_problem(app: &AppHandle, message: &'static str) {
    // The dictation is still on its way to transcription, and `show` waits for
    // the notification daemon to answer.
    let app = app.clone();
    std::thread::spawn(move || {
        let _ = show(
            &app,
            "Echo cancellation did not run",
            message,
            NotificationDestination::Home,
        );
    });
}

pub fn notify_model_download_complete(app: &AppHandle, model_name: &str) {
    let _ = show(
        app,
        "Model ready",
        format!("{model_name} finished downloading and is ready to use."),
        NotificationDestination::Models,
    );
}

/// The window is hidden, so the question it asks would go unseen.
#[cfg_attr(not(desktop), allow(dead_code))]
pub fn notify_update_waiting(app: &AppHandle) {
    let shown = show(
        app,
        "Verenu is ready to restart",
        "An update is installed, but something you typed is not saved. Open Verenu to save it.".to_string(),
        NotificationDestination::Home,
    );
    if let Err(error) = shown {
        log::warn!("Update restart notification failed: {error}");
    }
}

/// Another device waits for an answer on the Sync page.
pub fn notify_link_request(app: &AppHandle, name: &str, via: &str) {
    let (app, body) = (app.clone(), format!("{name} is paired with {via} too. Open Settings > Sync in Verenu to answer."));
    let title = format!("Link with {name}?");
    // Linux waits for the notification service to answer.
    std::thread::spawn(move || { let _ = show(&app, &title, body, NotificationDestination::Home); });
}

pub fn notify_update_available(app: &AppHandle, version: &str) -> Result<(), String> {
    show(
        app,
        "Verenu update available",
        format!("Version v{version} is ready. Open Verenu to update."),
        NotificationDestination::Home,
    )
}

pub fn notify_provider_and_global_message(
    app: &AppHandle,
    provider_summary: &str,
    global_message: &str,
) -> Result<(), String> {
    let body = match (provider_summary.is_empty(), global_message.is_empty()) {
        (false, false) => format!("{provider_summary}\n\n{global_message}"),
        (false, true) => provider_summary.to_owned(),
        (true, false) => global_message.to_owned(),
        // Everything works again, so the next notice is news even if it says the same.
        (true, true) => {
            *last_service_notice() = None;
            return Ok(());
        }
    };
    // The page may be a new one that does not know what was already said.
    if last_service_notice().as_ref() == Some(&body) {
        return Ok(());
    }
    show(
        app,
        "Verenu service notice",
        body.clone(),
        NotificationDestination::Home,
    )?;
    *last_service_notice() = Some(body);
    Ok(())
}

fn last_service_notice() -> std::sync::MutexGuard<'static, Option<String>> {
    static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    LAST.lock().unwrap_or_else(|error| error.into_inner())
}

pub fn notify_test_notification(app: &AppHandle, notification_type: &str) -> Result<(), String> {
    match notification_type {
        "update" => notify_update_available(app, "0.16.1"),
        "model" => show(
            app,
            "Model ready",
            "Parakeet finished downloading and is ready to use.",
            NotificationDestination::Models,
        ),
        "service" => {
            *last_service_notice() = None;
            notify_provider_and_global_message(
            app,
            "Groq: Some requests may be delayed or unavailable.",
            "Verenu has an important service update.",
        )
        }
        other => Err(format!("Unknown notification test type: {other}")),
    }
}

#[cfg(windows)]
fn show_windows(
    app: &AppHandle,
    title: &str,
    body: &str,
    destination: NotificationDestination,
) -> Result<(), String> {
    let mut notification = notify_rust::Notification::new();
    notification
        .summary(title)
        .body(body)
        .app_id(WINDOWS_TOAST_APP_ID);

    let handle = notification.show().map_err(|err| err.to_string())?;
    let app = app.clone();
    let destination = destination.event_payload();
    std::thread::spawn(move || {
        if let Err(err) =
            handle.wait_for_response(|response: &notify_rust::NotificationResponse| {
                if response.is_default_action() {
                    crate::show_main_window(&app);
                    crate::main_window::tell(&app, "verenu:notification-clicked", destination);
                }
            })
        {
            log::debug!("notify: notification click listener failed: {err}");
        }
    });
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn prepare_windows_notification_identity(themed_icon: &std::path::Path) {
    #[cfg(all(windows, debug_assertions))]
    {
        remove_obsolete_windows_dev_branded_shortcut();
        if let Err(err) = sync_windows_toast_shortcut_icon(themed_icon) {
            log::warn!("Could not register the Windows notification identity: {err}");
        }
    }

    #[cfg(not(all(windows, debug_assertions)))]
    {
        let _ = themed_icon;
    }
}

#[cfg(target_os = "windows")]
pub fn refresh_windows_notification_identity(themed_icon: &std::path::Path) {
    #[cfg(debug_assertions)]
    {
        remove_obsolete_windows_dev_branded_shortcut();
        if let Err(err) = sync_windows_toast_shortcut_icon(themed_icon) {
            log::warn!("Could not refresh the Windows toast shortcut icon: {err}");
        }
    }

    #[cfg(not(debug_assertions))]
    {
        let _ = themed_icon;
    }
}

#[cfg(all(windows, debug_assertions))]
fn remove_obsolete_windows_dev_branded_shortcut() {
    if let Some(path) = obsolete_windows_dev_branded_shortcut_path() {
        if path.exists() {
            if let Err(err) = std::fs::remove_file(&path) {
                log::debug!(
                    "Could not remove obsolete Windows development shortcut {}: {err}",
                    path.display()
                );
            }
        }
    }
}

#[cfg(all(windows, debug_assertions))]
fn obsolete_windows_dev_branded_shortcut_path() -> Option<std::path::PathBuf> {
    let app_data = std::env::var_os("APPDATA")?;
    Some(
        std::path::PathBuf::from(app_data)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Verenu Development.lnk"),
    )
}

#[cfg(all(windows, debug_assertions))]
fn sync_windows_toast_shortcut_icon(themed_icon: &std::path::Path) -> Result<(), String> {
    let mut current = WINDOWS_TOAST_SHORTCUT_ICON
        .lock()
        .map_err(|_| "toast shortcut icon lock was poisoned".to_owned())?;
    if current.as_deref() == Some(themed_icon) {
        return Ok(());
    }
    ensure_windows_toast_shortcut(themed_icon)?;
    *current = Some(themed_icon.to_path_buf());
    Ok(())
}

#[cfg(all(windows, debug_assertions))]
fn ensure_windows_toast_shortcut(themed_icon: &std::path::Path) -> Result<(), String> {
    let shortcut = toast_shortcut_path()?;
    if shortcut.exists() {
        return Ok(());
    }
    install_windows_toast_shortcut(themed_icon)
}

#[cfg(all(windows, debug_assertions))]
fn toast_shortcut_path() -> Result<std::path::PathBuf, String> {
    let app_data =
        std::env::var_os("APPDATA").ok_or_else(|| "APPDATA is not available".to_owned())?;
    Ok(std::path::PathBuf::from(app_data)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Verenu.lnk"))
}

#[cfg(all(windows, debug_assertions))]
fn install_windows_toast_shortcut(themed_icon: &std::path::Path) -> Result<(), String> {
    use std::mem::ManuallyDrop;
    use windows::core::{Interface, GUID, PCWSTR, PWSTR};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemAlloc, CoUninitialize, IPersistFile,
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{IShellLinkW, SHChangeNotify, SHCNE_UPDATEITEM, SHCNF_PATHW};

    const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);

    fn wide(value: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        value
            .as_ref()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn app_id_propvariant() -> Result<PROPVARIANT, String> {
        let value: Vec<u16> = WINDOWS_TOAST_APP_ID
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let bytes = value.len() * std::mem::size_of::<u16>();
        let ptr = unsafe { CoTaskMemAlloc(bytes) as *mut u16 };
        if ptr.is_null() {
            return Err("CoTaskMemAlloc failed".to_owned());
        }
        unsafe { std::ptr::copy_nonoverlapping(value.as_ptr(), ptr, value.len()) };

        Ok(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_LPWSTR,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 {
                        pwszVal: PWSTR(ptr),
                    },
                }),
            },
        })
    }

    let shortcut = toast_shortcut_path()?;
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    if let Some(parent) = shortcut.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }

    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let should_uninitialize = if initialized.is_ok() {
        true
    } else if initialized == RPC_E_CHANGED_MODE {
        // COM was already initialized on this thread with MTA. COM calls are
        // still valid, but this call did not add a reference to release.
        false
    } else {
        return Err(format!("CoInitializeEx failed: {initialized:?}"));
    };

    let result = (|| {
        let shell_link: IShellLinkW = unsafe {
            CoCreateInstance(&CLSID_SHELL_LINK, None, CLSCTX_INPROC_SERVER)
                .map_err(|err| err.to_string())?
        };
        let exe_wide = wide(&exe);
        let icon_wide = wide(themed_icon);
        let description = wide("Verenu notifications");
        unsafe {
            shell_link
                .SetPath(PCWSTR(exe_wide.as_ptr()))
                .map_err(|err| err.to_string())?;
            shell_link
                .SetDescription(PCWSTR(description.as_ptr()))
                .map_err(|err| err.to_string())?;
            shell_link
                .SetIconLocation(PCWSTR(icon_wide.as_ptr()), 0)
                .map_err(|err| err.to_string())?;
        }

        let property_store: IPropertyStore = shell_link.cast().map_err(|err| err.to_string())?;
        let mut app_id = app_id_propvariant()?;
        let result = unsafe {
            property_store
                .SetValue(&PKEY_AppUserModel_ID, &app_id)
                .and_then(|_| property_store.Commit())
                .map_err(|err| err.to_string())
        };
        unsafe {
            let _ = PropVariantClear(&mut app_id);
        }
        result?;

        let shortcut_wide = wide(&shortcut);
        let persist_file: IPersistFile = shell_link.cast().map_err(|err| err.to_string())?;
        unsafe {
            persist_file
                .Save(PCWSTR(shortcut_wide.as_ptr()), true)
                .map_err(|err| err.to_string())?;
        }

        let verify_link: IShellLinkW = unsafe {
            CoCreateInstance(&CLSID_SHELL_LINK, None, CLSCTX_INPROC_SERVER)
                .map_err(|err| err.to_string())?
        };
        let verify_persist: IPersistFile = verify_link.cast().map_err(|err| err.to_string())?;
        unsafe {
            verify_persist
                .Load(PCWSTR(shortcut_wide.as_ptr()), STGM_READ)
                .map_err(|err| err.to_string())?;
        }
        let mut target_buffer = vec![0_u16; 32768];
        let mut icon_buffer = vec![0_u16; 32768];
        let mut find_data = WIN32_FIND_DATAW::default();
        let mut icon_index = 0;
        unsafe {
            verify_link
                .GetPath(&mut target_buffer, &mut find_data, 0)
                .map_err(|err| err.to_string())?;
            verify_link
                .GetIconLocation(&mut icon_buffer, &mut icon_index)
                .map_err(|err| err.to_string())?;
        }
        let from_wide = |buffer: &[u16]| {
            String::from_utf16_lossy(
                &buffer[..buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len())],
            )
        };
        let saved_target = from_wide(&target_buffer);
        let saved_icon = from_wide(&icon_buffer);
        let verify_store: IPropertyStore = verify_link.cast().map_err(|err| err.to_string())?;
        let app_id = unsafe {
            let mut value = verify_store
                .GetValue(&PKEY_AppUserModel_ID)
                .map_err(|err| err.to_string())?;
            let result = if value.Anonymous.Anonymous.vt == VT_LPWSTR {
                let pwsz = value.Anonymous.Anonymous.Anonymous.pwszVal;
                if pwsz.is_null() {
                    String::new()
                } else {
                    pwsz.to_string().unwrap_or_default()
                }
            } else {
                String::new()
            };
            let _ = PropVariantClear(&mut value);
            result
        };
        log::info!(
            "Windows toast shortcut saved: target={saved_target}, icon={saved_icon},{icon_index}, aumid={app_id}"
        );
        let normalize_icon_path = |path: &std::path::Path| {
            path.as_os_str()
                .to_string_lossy()
                .replace('/', "\\")
                .to_lowercase()
        };
        if normalize_icon_path(std::path::Path::new(&saved_icon))
            != normalize_icon_path(themed_icon)
            || app_id != WINDOWS_TOAST_APP_ID
        {
            return Err(format!(
                "toast shortcut verification failed: expected icon={} and aumid={WINDOWS_TOAST_APP_ID}, got icon={saved_icon} and aumid={app_id}",
                themed_icon.display()
            ));
        }
        unsafe {
            SHChangeNotify(
                SHCNE_UPDATEITEM,
                SHCNF_PATHW,
                Some(shortcut_wide.as_ptr().cast()),
                None,
            );
        }
        Ok(())
    })();

    if should_uninitialize {
        unsafe { CoUninitialize() };
    }
    result
}
