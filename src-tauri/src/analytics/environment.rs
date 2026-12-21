//! Coarse facts about the build and the operating system.

use std::sync::OnceLock;

pub(super) fn release_channel() -> &'static str {
    channel_for(env!("CARGO_PKG_VERSION"), cfg!(debug_assertions))
}

fn channel_for(version: &str, debug: bool) -> &'static str {
    if debug {
        "dev"
    } else if version.contains("-nightly") {
        "nightly"
    } else if version.contains("-beta") {
        "beta"
    } else {
        "stable"
    }
}

/// The major OS version only, such as "15" on macOS or "ubuntu 24" on Linux.
pub(super) fn os_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| detect().unwrap_or_else(|| "unknown".to_owned()))
}

#[cfg(any(target_os = "macos", target_os = "android", target_os = "linux", test))]
fn major(version: &str) -> Option<String> {
    let digits: String = version
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .take(4)
        .collect();
    (!digits.is_empty()).then_some(digits)
}

#[cfg(target_os = "macos")]
fn detect() -> Option<String> {
    let output = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    major(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(target_os = "android")]
fn detect() -> Option<String> {
    let output = std::process::Command::new("/system/bin/getprop")
        .arg("ro.build.version.release")
        .output()
        .ok()?;
    major(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(target_os = "linux")]
fn detect() -> Option<String> {
    linux_release(&std::fs::read_to_string("/etc/os-release").ok()?)
}

#[cfg(any(target_os = "linux", test))]
fn linux_release(contents: &str) -> Option<String> {
    let field = |name: &str| {
        contents
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            .map(|value| value.trim().trim_matches(['"', '\'']))
    };
    let id = match field("ID")? {
        "arch" => "arch",
        "omarchy" => "omarchy",
        "cachyos" => "cachyos",
        "endeavouros" => "endeavouros",
        "manjaro" => "manjaro",
        "debian" => "debian",
        "ubuntu" => "ubuntu",
        "pop" => "pop",
        "linuxmint" => "linuxmint",
        "fedora" => "fedora",
        "nixos" => "nixos",
        "opensuse-tumbleweed" => "opensuse-tumbleweed",
        "opensuse-leap" => "opensuse-leap",
        _ => "other",
    };
    Some(match field("VERSION_ID").and_then(major) {
        Some(version) if id != "other" => format!("{id} {version}"),
        _ => id.to_owned(),
    })
}

#[cfg(target_os = "windows")]
fn detect() -> Option<String> {
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }
    let mut info = OsVersionInfo {
        size: std::mem::size_of::<OsVersionInfo>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    // SAFETY: `info` is a valid, writable OSVERSIONINFOW with its size set.
    if unsafe { RtlGetVersion(&mut info) } != 0 {
        return None;
    }
    // Windows 11 still reports major version 10.
    Some(if info.major == 10 && info.build >= 22_000 { "11".to_owned() } else { info.major.to_string() })
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "android",
    target_os = "linux",
    target_os = "windows"
)))]
fn detect() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_separate_stable_beta_nightly_and_dev_builds() {
        assert_eq!(channel_for("0.21.0", false), "stable");
        assert_eq!(channel_for("0.21.0-beta.2", false), "beta");
        assert_eq!(channel_for("0.21.0-nightly.20261108.1", false), "nightly");
        assert_eq!(channel_for("0.21.0-nightly.20261108.1", true), "dev");
    }

    #[test]
    fn linux_versions_are_coarse_and_never_echo_unknown_names() {
        assert_eq!(linux_release("NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nID=ubuntu\n").unwrap(), "ubuntu 24");
        assert_eq!(linux_release("ID=arch\nBUILD_ID=rolling\n").unwrap(), "arch");
        assert_eq!(linux_release("ID=my-private-distro\nVERSION_ID=7\n").unwrap(), "other");
        assert!(linux_release("NAME=x\n").is_none());
        assert_eq!(major("15.3.1\n").unwrap(), "15");
        assert!(major("private").is_none());
    }
}
