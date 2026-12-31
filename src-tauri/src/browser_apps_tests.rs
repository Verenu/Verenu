use super::*;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

const FIRST: &str = "abcdefghijklmnopabcdefghijklmnop";
const SECOND: &str = "ponmlkjihgfedcbaponmlkjihgfedcba";

fn apps() -> Vec<String> {
    vec![FIRST.into(), SECOND.into()]
}

type Keys = Rc<RefCell<HashMap<String, String>>>;
struct FakeRegistry(Keys);
impl Registry for FakeRegistry {
    fn get(&self, key: &str) -> Option<String> {
        self.0.borrow().get(key).cloned()
    }
    fn set(&self, key: &str, value: &str) -> io::Result<()> {
        self.0.borrow_mut().insert(key.into(), value.into());
        Ok(())
    }
    fn remove(&self, key: &str) -> io::Result<()> {
        self.0.borrow_mut().remove(key);
        Ok(())
    }
}

struct Fixture {
    root: PathBuf,
    keys: Keys,
    places: Places,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fixture(platform: Platform, present: &[&str]) -> Fixture {
    let root = std::env::temp_dir().join(format!("verenu-browsers-{}", uuid::Uuid::new_v4()));
    for profile in present {
        std::fs::create_dir_all(root.join("profiles").join(profile)).unwrap();
    }
    let keys = Keys::default();
    let places = Places {
        platform,
        profiles: root.join("profiles"),
        linux_data: root.join("linux-data"),
        data: root.join("data"),
        flatpak: vec![root.join("flatpak")],
        snap: vec![root.join("snap")],
        registry: Box::new(FakeRegistry(keys.clone())),
    };
    Fixture { root, keys, places }
}

fn registered(places: &Places, host: &str) -> Vec<&'static str> {
    places.status(Some(Path::new(host)), &apps()).into_iter().filter(|browser| browser.registered).map(|browser| browser.id).collect()
}

#[test]
fn manifest_has_the_fields_a_browser_needs() {
    let value: Value = serde_json::from_slice(&manifest(Path::new("/opt/Verenu \"x\"/Verenu"), &apps()).unwrap()).unwrap();
    assert_eq!(value["name"], "com.verenu.dictation");
    assert_eq!(value["type"], "stdio");
    assert_eq!(value["path"], "/opt/Verenu \"x\"/Verenu");
    assert_eq!(value["allowed_origins"], json!([format!("chrome-extension://{FIRST}/"), format!("chrome-extension://{SECOND}/")]));
}

#[test]
fn ids_are_cleaned_and_checked() {
    let parse = |inputs: &[&str]| parse_ids(&inputs.iter().map(|input| input.to_string()).collect::<Vec<_>>());
    let origin = format!("chrome-extension://{FIRST}/");
    assert_eq!(parse(&[FIRST, &format!(" {SECOND}\n"), &origin]), Ok(apps()));
    assert_eq!(parse(&[]), Ok(vec![]));
    for bad in ["", "*", &FIRST[1..], &FIRST.replace('a', "z"), &FIRST.to_uppercase(), "https://example.com/", &format!("{FIRST}/x")] {
        assert!(parse(&[bad]).is_err(), "{bad}");
    }
    let many: Vec<_> = (0..=MAX_APPS).map(|n| format!("{}{}{}", &FIRST[..30], (b'a' + n as u8 / 16) as char, (b'a' + n as u8 % 16) as char)).collect();
    assert!(parse_ids(&many).is_err());
    assert!(parse_ids(&many[1..]).is_ok());
}

#[test]
fn a_changed_list_replaces_the_manifest() {
    let fixture = fixture(Platform::Linux, &["chromium"]);
    let host = Path::new("/opt/Verenu");
    fixture.places.register(host, &apps()).unwrap();
    assert!(fixture.places.status(Some(host), &apps()[..1]).iter().all(|browser| !browser.registered));
    fixture.places.register(host, &apps()[..1]).unwrap();
    let path = fixture.places.profiles.join("chromium/NativeMessagingHosts/com.verenu.dictation.json");
    let written = std::fs::read_to_string(path).unwrap();
    assert!(written.contains(FIRST) && !written.contains(SECOND));
    assert!(fixture.places.status(Some(host), &[]).iter().all(|browser| !browser.registered));
}

#[test]
fn unix_manifests_go_to_each_present_browser() {
    for (platform, present, absent) in [
        (Platform::Linux, ["google-chrome", "BraveSoftware/Brave-Browser"], "chromium"),
        (Platform::MacOs, ["Google/Chrome", "Microsoft Edge"], "Vivaldi"),
    ] {
        let fixture = fixture(platform, &present);
        fixture.places.register(Path::new("/opt/verenu/Verenu"), &apps()).unwrap();
        for profile in present {
            let path = fixture.places.profiles.join(profile).join("NativeMessagingHosts/com.verenu.dictation.json");
            assert!(is_our_manifest(&std::fs::read(path).unwrap()));
        }
        assert!(!fixture.places.profiles.join(absent).exists());
        assert_eq!(registered(&fixture.places, "/opt/verenu/Verenu").len(), 2);
        assert!(fixture.keys.borrow().is_empty());
        fixture.places.unregister().unwrap();
        assert!(registered(&fixture.places, "/opt/verenu/Verenu").is_empty());
    }
}

#[test]
fn windows_uses_one_manifest_and_the_right_registry_keys() {
    let fixture = fixture(Platform::Windows, &["BraveSoftware/Brave-Browser/User Data", "Microsoft/Edge/User Data"]);
    let host = r"C:\Program Files\Verenu\Verenu.exe";
    fixture.places.register(Path::new(host), &apps()).unwrap();
    let path = fixture.places.data.join("com.verenu.dictation.json");
    let expected: HashMap<_, _> = [
        r"Software\Google\Chrome\NativeMessagingHosts\com.verenu.dictation",
        r"Software\Microsoft\Edge\NativeMessagingHosts\com.verenu.dictation",
    ]
    .map(|key| (key.to_owned(), path.to_str().unwrap().to_owned()))
    .into();
    assert_eq!(*fixture.keys.borrow(), expected);
    assert_eq!(registered(&fixture.places, host), ["brave", "edge"]);
    fixture.places.unregister().unwrap();
    assert!(fixture.keys.borrow().is_empty() && !path.exists());
}

#[test]
fn ardia_on_linux_is_found_in_the_data_folder() {
    let fixture = fixture(Platform::Linux, &["chromium"]);
    let host = "/opt/Verenu";
    fixture.places.register(Path::new(host), &apps()).unwrap();
    assert_eq!(registered(&fixture.places, host), ["chromium"]);
    assert!(!fixture.root.join("linux-data").exists());

    let profile = fixture.root.join("linux-data/ardia-gpui/Chromium");
    std::fs::create_dir_all(&profile).unwrap();
    fixture.places.register(Path::new(host), &apps()).unwrap();
    assert_eq!(registered(&fixture.places, host), ["chromium", "ardia"]);
    let path = profile.join("NativeMessagingHosts/com.verenu.dictation.json");
    assert!(is_our_manifest(&std::fs::read(&path).unwrap()));
    fixture.places.unregister().unwrap();
    assert!(!path.exists());
}

#[test]
fn ardia_on_linux_keeps_using_an_earlier_profile() {
    // The folder alone does not count. Ardia looks for the file that a used profile has.
    let fixture = fixture(Platform::Linux, &["ardia"]);
    let host = Path::new("/opt/Verenu");
    fixture.places.register(host, &apps()).unwrap();
    assert!(registered(&fixture.places, "/opt/Verenu").is_empty());
    std::fs::write(fixture.places.profiles.join("ardia/Local State"), "{}").unwrap();
    fixture.places.register(host, &apps()).unwrap();
    assert_eq!(registered(&fixture.places, "/opt/Verenu"), ["ardia"]);
    assert!(fixture.places.profiles.join("ardia/NativeMessagingHosts/com.verenu.dictation.json").is_file());
}

#[test]
fn ardia_is_set_up_on_macos_and_windows() {
    let mac = fixture(Platform::MacOs, &["com.ardia.browser/Chromium"]);
    mac.places.register(Path::new("/opt/Verenu"), &apps()).unwrap();
    assert_eq!(registered(&mac.places, "/opt/Verenu"), ["ardia"]);

    let windows = fixture(Platform::Windows, &["Ardia/User Data"]);
    windows.places.register(Path::new(r"C:\Verenu.exe"), &apps()).unwrap();
    assert_eq!(registered(&windows.places, r"C:\Verenu.exe"), ["ardia"]);
    let keys: Vec<_> = windows.keys.borrow().keys().cloned().collect();
    assert_eq!(keys, [r"Software\Chromium\NativeMessagingHosts\com.verenu.dictation"]);
}

#[test]
fn a_moved_app_is_reported_and_refreshed() {
    let fixture = fixture(Platform::Linux, &["chromium"]);
    fixture.places.register(Path::new("/old/Verenu"), &apps()).unwrap();
    assert!(registered(&fixture.places, "/new/Verenu").is_empty());
    fixture.places.register(Path::new("/new/Verenu"), &apps()).unwrap();
    assert_eq!(registered(&fixture.places, "/new/Verenu"), ["chromium"]);
}

#[test]
fn files_and_keys_of_others_are_left_alone() {
    let unix = fixture(Platform::Linux, &["google-chrome/NativeMessagingHosts", "chromium"]);
    let hosts = unix.places.profiles.join("google-chrome/NativeMessagingHosts");
    std::fs::write(hosts.join("com.verenu.dictation.json"), r#"{"name":"com.verenu.dictation","path":"/mine"}"#).unwrap();
    std::fs::write(hosts.join("org.other.json"), "{}").unwrap();
    assert!(unix.places.register(Path::new("/opt/Verenu"), &apps()).unwrap_err().contains("Google Chrome"));
    assert_eq!(registered(&unix.places, "/opt/Verenu"), ["chromium"]);
    unix.places.unregister().unwrap();
    assert_eq!(std::fs::read_dir(&hosts).unwrap().count(), 2);

    let windows = fixture(Platform::Windows, &["Google/Chrome/User Data"]);
    let foreign = windows.root.join("foreign.json");
    std::fs::write(&foreign, "{}").unwrap();
    let key = r"Software\Google\Chrome\NativeMessagingHosts\com.verenu.dictation";
    windows.keys.borrow_mut().insert(key.into(), foreign.to_str().unwrap().into());
    assert!(windows.places.register(Path::new("/opt/Verenu"), &apps()).is_err());
    windows.places.unregister().unwrap();
    assert!(windows.keys.borrow().contains_key(key) && foreign.exists());
}

#[test]
fn sandboxed_browsers_are_listed_as_unsupported_and_never_written() {
    let fixture = fixture(Platform::Linux, &[]);
    for package in ["flatpak/com.google.Chrome", "snap/chromium"] {
        std::fs::create_dir_all(fixture.root.join(package)).unwrap();
    }
    fixture.places.register(Path::new("/opt/Verenu"), &apps()).unwrap();
    let found: Vec<_> = fixture.places.status(Some(Path::new("/opt/Verenu")), &apps()).into_iter().filter(|browser| browser.detected).collect();
    assert_eq!(found.iter().map(|browser| browser.id).collect::<Vec<_>>(), ["chrome-flatpak", "chromium-snap"]);
    assert!(found.iter().all(|browser| !browser.supported && !browser.registered));
    assert!(!fixture.places.profiles.exists());
}

#[test]
fn the_host_path_fits_each_kind_of_package() {
    let host = |exe: &str, image: Option<&str>, appdir: Option<&str>, mounted: bool| {
        host_executable(Path::new(exe), image.map(Path::new), appdir.map(Path::new), |_| mounted)
    };
    let image = Some("/home/user/Verenu.AppImage");
    // Windows does not count this path as absolute.
    if cfg!(unix) {
        assert_eq!(host("/tmp/.mount_x/usr/bin/Verenu", image, Some("/tmp/.mount_x"), true), Ok("/home/user/Verenu.AppImage".into()));
    }
    assert!(host("/tmp/.mount_x/usr/bin/Verenu", None, Some("/tmp/.mount_x"), true).is_err());
    // Installed copies ignore the variables another AppImage left behind.
    for (exe, appdir) in [("/opt/verenu/usr/bin/Verenu", "/opt/verenu"), ("/usr/bin/Verenu", "/tmp/.mount_other")] {
        assert_eq!(host(exe, Some("/apps/Other.AppImage"), Some(appdir), false), Ok(exe.into()));
        assert_eq!(host(exe, None, None, false), Ok(exe.into()));
    }
    let bundle = "/Applications/Verenu.app/Contents/MacOS/Verenu";
    assert_eq!(host(bundle, None, None, false), Ok(bundle.into()));
    assert!(host("/private/var/folders/x/AppTranslocation/y/d/Verenu.app/Contents/MacOS/Verenu", None, None, false).is_err());
}

#[test]
fn no_generic_or_agent_write_can_change_the_setting() {
    let key = store::BROWSER_APPS;
    assert!(!crate::agent_api::WRITABLE_SETTINGS.contains(&key));
    assert!(!crate::commands::is_readable_setting_key(key));
    assert!(!crate::sync::engine::SYNCABLE_SETTINGS.contains(&key));
}
