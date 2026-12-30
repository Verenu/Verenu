//! The apps on this device, for devices that do not have them.

use tauri::AppHandle;

use super::badges::{Apps, Found};

pub struct LocalApps(pub AppHandle);

#[cfg(not(target_os = "android"))]
impl Apps for LocalApps {
    fn is_installed(&self, id: &str) -> bool { crate::system::app_names::installed(id).is_some() }

    fn find(&self, id: &str) -> Found {
        let icon = crate::system::icons::icon_image(&self.0, id);
        // A program without an installer is known only while it runs, and then by its icon.
        match crate::system::app_names::installed(id).or_else(|| icon.is_some().then(|| crate::system::app_names::friendly(id))) {
            Some(name) => Found::App { name, icon },
            None => Found::Missing,
        }
    }
}

#[cfg(target_os = "android")]
impl LocalApps {
    /// The name and the exact ID, which is needed to ask for the icon.
    fn listed(&self, id: &str) -> Result<Option<crate::system::apps::InstalledApp>, String> {
        #[derive(serde::Deserialize)]
        struct Listing { apps: Vec<crate::system::apps::InstalledApp> }
        let listing: Listing = tauri::async_runtime::block_on(crate::android::permissions_plugin::run(&self.0, "installedApps", serde_json::json!({})))?;
        Ok(listing.apps.into_iter().find(|app| app.exe.eq_ignore_ascii_case(id)))
    }
}

#[cfg(target_os = "android")]
impl Apps for LocalApps {
    // While nobody can say, nothing is asked.
    fn is_installed(&self, id: &str) -> bool { self.listed(id).map_or(true, |app| app.is_some()) }

    fn find(&self, id: &str) -> Found {
        #[derive(serde::Deserialize)]
        struct Reply { icon: Option<String> }
        let app = match self.listed(id) { Ok(Some(app)) => app, Ok(None) => return Found::Missing, Err(_) => return Found::Unsure };
        match tauri::async_runtime::block_on(crate::android::permissions_plugin::run::<_, Reply>(&self.0, "appIcon", serde_json::json!({ "packageName": app.exe }))) {
            Ok(reply) => Found::App { name: app.name, icon: reply.icon.as_deref().and_then(crate::system::icons::decode_data_uri) },
            Err(_) => Found::Unsure,
        }
    }
}
