//! What a device is called when nobody has given it a name.
//!
//! The system's own name for it comes first, because that is what people see elsewhere. A
//! hostname is often made up by an installer, so whatever says nothing is left out.

use std::collections::HashMap;

const LONGEST: usize = 60;

/// The best name that this system can give the device.
pub fn automatic() -> String {
    given_name().and_then(|name| useful(&name)).unwrap_or_else(|| kind_of_device().to_string())
}

/// What versions before this one used, unchecked.
pub fn hostname() -> String {
    raw_hostname().unwrap_or_else(|| "This device".to_string()).trim().chars().take(LONGEST).collect()
}

/// The name to use, and whether it was made here and may be made anew next time.
///
/// `made` is the name that was last made automatically. It is empty if a person typed the
/// name, and missing if an older version saved it.
pub fn choose(stored: Option<&str>, made: Option<&str>, hostname: &str, automatic: &str) -> (String, bool) {
    let Some(stored) = stored.map(str::trim).filter(|name| !name.is_empty()) else { return (automatic.to_string(), true) };
    let ours = match made {
        Some(made) => made == stored,
        None => stored == hostname || is_junk(stored) || same_computer(stored, hostname),
    };
    if ours { (automatic.to_string(), true) } else { (stored.to_string(), false) }
}

/// A name from another device, fit to be shown.
pub fn tidy(name: &str) -> String {
    // Marks that turn the direction of the text around could make a name look like another one.
    let shown = |c: &char| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    name.chars().filter(shown).take(LONGEST).collect::<String>().trim().to_string()
}

/// How to show devices whose names are the same: with the start of their identifier, so that
/// every device shows the same. `devices` are pairs of identifier and name.
pub fn told_apart<'a>(devices: impl Iterator<Item = (&'a str, &'a str)>) -> HashMap<String, String> {
    let mut by_name: HashMap<String, HashMap<&str, &str>> = HashMap::new();
    for (uuid, name) in devices.filter(|(uuid, name)| !uuid.is_empty() && !name.is_empty()) { by_name.entry(name.to_lowercase()).or_default().insert(uuid, name); }
    by_name.into_values().filter(|same| same.len() > 1).flatten()
        .map(|(uuid, name)| (uuid.to_string(), format!("{name} ({})", uuid.chars().take(4).collect::<String>().to_uppercase()))).collect()
}

/// The hostname without its domain.
#[cfg(any(test, not(target_os = "android")))]
fn bare_hostname() -> Option<String> { raw_hostname().map(|name| without_domain(&name).to_string()) }

#[cfg(any(test, not(target_os = "android")))]
fn without_domain(name: &str) -> &str { name.split('.').next().unwrap_or_default() }

/// The name as it is shown, or nothing if it says nothing.
fn useful(name: &str) -> Option<String> {
    let name = tidy(name);
    let plain = name.to_ascii_lowercase();
    let empty = matches!(plain.as_str(), "" | "localhost" | "localhost-live" | "localhost6" | "(none)" | "unknown" | "null" | "android" | "this device");
    (!empty && !is_installers(&name)).then_some(name)
}

/// `DESKTOP-4F7K2Q1`, as the Windows installer makes them up.
fn is_installers(name: &str) -> bool {
    ["DESKTOP-", "LAPTOP-", "WIN-"].iter().find_map(|start| name.strip_prefix(start))
        .is_some_and(|rest| (7..=11).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
}

/// What nobody would type. Only for names from versions that did not note who made them.
fn is_junk(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "localhost" || name == "this device"
}

/// Networks give the same hostname other endings: `sample-mac.local`, `sample-mac.lan`.
fn same_computer(name: &str, hostname: &str) -> bool {
    let bare = |name: &str| { let name = name.to_ascii_lowercase(); [".localdomain", ".local", ".lan"].iter().find_map(|end| name.strip_suffix(end).map(str::to_string)).unwrap_or(name) };
    bare(name) == bare(hostname)
}

/// `SM-F956U` or `CPH2653`, as opposed to `Pixel 9 Pro` or `moto g84 5G`.
#[cfg(any(test, target_os = "android"))]
fn is_model_code(model: &str) -> bool {
    !model.contains(' ') && model.chars().any(|c| c.is_ascii_digit()) && !model.chars().any(char::is_lowercase)
}

/// From what Android says: the name in its settings, the name the phone is sold under, and
/// the model with its maker.
#[cfg(any(test, target_os = "android"))]
fn phone_name(set: Option<&str>, sold_as: &[String], maker: &str, model: &str, tablet: bool) -> String {
    let readable = |name: &str| useful(name).filter(|name| !is_model_code(name));
    if let Some(name) = set.and_then(readable) { return name; }
    if let Some(name) = sold_as.iter().find_map(|name| readable(name)).or_else(|| readable(model)) { return name; }
    let kind = if tablet { "tablet" } else { "phone" };
    let mut letters = maker.trim().chars();
    match letters.next() {
        Some(first) if !maker.eq_ignore_ascii_case("unknown") => format!("{}{} {kind}", first.to_uppercase(), letters.as_str()),
        _ => format!("Android {kind}"),
    }
}

/// The computer name from System Settings > General > Sharing.
#[cfg(target_os = "macos")]
fn given_name() -> Option<String> {
    let output = std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string()).filter(|name| !name.is_empty()).or_else(bare_hostname)
}

/// `COMPUTERNAME` is all capitals and at most 15 letters. This is the name as it was typed.
#[cfg(target_os = "windows")]
fn given_name() -> Option<String> {
    use windows::Win32::System::SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW};
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, Some(windows::core::PWSTR(buffer.as_mut_ptr())), &mut length) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..length as usize])).filter(|name| !name.is_empty()).or_else(bare_hostname)
}

/// The name from the desktop's settings, which may have spaces, and else the hostname.
#[cfg(target_os = "linux")]
fn given_name() -> Option<String> {
    std::fs::read_to_string("/etc/machine-info").ok().and_then(|info| pretty_hostname(&info)).or_else(bare_hostname)
}

#[cfg(any(test, target_os = "linux"))]
fn pretty_hostname(info: &str) -> Option<String> {
    let value = info.lines().find_map(|line| line.trim().strip_prefix("PRETTY_HOSTNAME="))?.trim();
    let value = value.trim_matches(['"', '\'']).replace("\\\"", "\"").replace("\\'", "'");
    (!value.trim().is_empty()).then_some(value)
}

#[cfg(target_os = "android")]
fn given_name() -> Option<String> {
    let property = |name: &str| std::process::Command::new("getprop").arg(name).output().ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string()).unwrap_or_default();
    let (set, maker, model) = android_names().inspect_err(|error| log::warn!("sync: Android did not say what this device is called: {error}")).unwrap_or_default();
    let sold_as = ["ro.product.marketname", "ro.vendor.oplus.market.name", "ro.config.marketing_name"].map(property);
    Some(phone_name(set.as_deref(), &sold_as, &maker, &model, property("ro.build.characteristics").contains("tablet")))
}

#[cfg(target_os = "android")]
fn android_names() -> anyhow::Result<(Option<String>, String, String)> {
    use jni::objects::{JObject, JString, JValue};
    let context = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast())? };
    let mut env = vm.attach_current_thread()?;
    let result = (|| {
        let application = unsafe { JObject::from_raw(context.context().cast()) };
        let mut build = |field: &str| -> anyhow::Result<String> {
            let value = JString::from(env.get_static_field("android/os/Build", field, "Ljava/lang/String;")?.l()?);
            Ok(if value.is_null() { String::new() } else { env.get_string(&value)?.into() })
        };
        let (maker, model) = (build("MANUFACTURER")?, build("MODEL")?);
        let resolver = env.call_method(&application, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let key = env.new_string("device_name")?;
        let name = JString::from(env.call_static_method("android/provider/Settings$Global", "getString",
            "(Landroid/content/ContentResolver;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&resolver), JValue::Object(&key)])?.l()?);
        let set = if name.is_null() { None } else { Some(env.get_string(&name)?.into()) };
        Ok((set, maker, model))
    })();
    // A pending exception would end the app at the next call.
    if result.is_err() { let _ = env.exception_clear(); }
    result
}

fn kind_of_device() -> &'static str {
    if cfg!(target_os = "macos") { return "Mac"; }
    if cfg!(target_os = "android") { return "Android phone"; }
    let laptop = is_laptop();
    if cfg!(windows) { if laptop { "Windows laptop" } else { "Windows PC" } } else if laptop { "Linux laptop" } else { "Linux PC" }
}

#[cfg(windows)]
fn is_laptop() -> bool { raw_hostname().is_some_and(|name| name.starts_with("LAPTOP-")) }

/// The numbers for portable, laptop, notebook, sub-notebook, convertible, and detachable.
#[cfg(not(windows))]
fn is_laptop() -> bool {
    std::fs::read_to_string("/sys/class/dmi/id/chassis_type").is_ok_and(|kind| matches!(kind.trim(), "8" | "9" | "10" | "14" | "31" | "32"))
}

#[cfg(target_os = "windows")]
fn raw_hostname() -> Option<String> {
    std::env::var("COMPUTERNAME").ok().filter(|s| !s.trim().is_empty())
}

#[cfg(not(target_os = "windows"))]
fn raw_hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    if unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) } != 0 {
        return None;
    }
    *buf.last_mut()? = 0;
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8(buf[..end].to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostnames_are_cleaned_up_or_left_out() {
        for (raw, name) in [
            ("garden-pc", Some("garden-pc")), ("GardenPC", Some("GardenPC")), ("sample-mac.local", Some("sample-mac")), ("studio.lan", Some("studio")),
("DESKTOP-garden", Some("DESKTOP-garden")),
            ("localhost", None), ("localhost.localdomain", None), ("DESKTOP-4F7K2Q1", None), ("LAPTOP-0ABC1D2E", None), ("WIN-ABCDEFGHIJK", None), (" ", None),
        ] { assert_eq!(useful(without_domain(raw)).as_deref(), name, "{raw}"); }
        // Typed into the settings, where a dot is just a dot.
        for name in ["Sample's MacBook Pro 2.0", "Studio.2"] { assert_eq!(useful(name).as_deref(), Some(name)); }
        assert_eq!(pretty_hostname("DEPLOYMENT=x\nPRETTY_HOSTNAME=\"Garden \\\"big\\\" PC\"\n").as_deref(), Some("Garden \"big\" PC"));
        assert_eq!(pretty_hostname("PRETTY_HOSTNAME=\n"), None);
        assert!(useful(&automatic()).is_some());
    }

    #[test]
    fn phones_are_called_what_people_call_them() {
        let name = |set: Option<&str>, sold: &str, maker: &str, model: &str| phone_name(set, &[String::new(), sold.to_string()], maker, model, false);
        assert_eq!(name(Some("Sample's Fold"), "", "samsung", "SM-F956U"), "Sample's Fold");
        assert_eq!(name(None, "", "Google", "Pixel 9 Pro Fold"), "Pixel 9 Pro Fold");
        assert_eq!(name(None, "Xiaomi 14T", "Xiaomi", "2406APNFAG"), "Xiaomi 14T");
        // Some makers put the code into the settings, too.
        assert_eq!(name(Some("SM-F956U"), "", "samsung", "SM-F956U"), "Samsung phone");
        assert_eq!(name(Some("localhost"), "", "unknown", ""), "Android phone");
        assert_eq!(phone_name(None, &[], "samsung", "SM-X910", true), "Samsung tablet");
    }

    #[test]
    fn only_automatic_names_change() {
        let choose = |stored, made| choose(stored, made, "sample-mac.local", "Sample's Mac");
        let (new, kept) = ("Sample's Mac".to_string(), |name: &str| (name.to_string(), false));
        assert_eq!(choose(None, None), (new.clone(), true));
        assert_eq!(choose(Some(""), None), (new.clone(), true));
        // From an older version: this computer's hostname, or something nobody types.
        assert_eq!(choose(Some("sample-mac.local"), None), (new.clone(), true));
        assert_eq!(choose(Some("localhost"), None), (new.clone(), true));
        assert_eq!(choose(Some("sample-mac.lan"), None), (new.clone(), true));
        // Somebody may have typed this.
        assert_eq!(choose(Some("Studio.local"), None), kept("Studio.local"));
        assert_eq!(choose(Some("Garden"), None), kept("Garden"));
        assert_eq!(choose(Some("old-name"), None), kept("old-name"));
        // Made by this version, and the computer has another name by now.
        assert_eq!(choose(Some("Mac"), Some("Mac")), (new, true));
        // Typed, whatever it is.
        assert_eq!(choose(Some("localhost"), Some("")), kept("localhost"));
        assert_eq!(choose(Some("sample-mac.local"), Some("")), kept("sample-mac.local"));
    }

    #[test]
    fn devices_with_the_same_name_can_be_told_apart() {
        let devices = [("aaaa1111", "Windows PC"), ("bbbb2222", "windows pc"), ("cccc3333", "Pixel 9"), ("cccc3333", "Pixel 9"), ("", "Pixel 9")];
        let shown = told_apart(devices.into_iter());
        assert_eq!(shown.len(), 2);
        assert_eq!((shown["aaaa1111"].as_str(), shown["bbbb2222"].as_str()), ("Windows PC (AAAA)", "windows pc (BBBB)"));
    }

    #[test]
    fn names_from_elsewhere_are_harmless() {
        assert_eq!(tidy("  Garden\u{202e}\n PC\0 "), "Garden PC");
        assert_eq!(tidy(&"x".repeat(500)).len(), LONGEST);
        assert_eq!(tidy("\u{200b}\t"), "");
    }
}
