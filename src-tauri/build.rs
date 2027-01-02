#[path = "build_support/foundation_models.rs"]
mod foundation_models;
#[path = "build_support/posthog.rs"]
mod posthog;
#[path = "build_support/speech.rs"]
mod speech;

/// Systems with a window for the native pill in `src/pipeline/native_pill/host`.
const NATIVE_PILL: &[&str] = &["linux", "macos", "windows"];

/// Systems where Verenu turns into a fresh copy of itself in the tray, see `src/lean_tray.rs`.
const LEAN_TRAY: &[&str] = &["linux", "macos"];

fn main() {
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    for (name, systems) in [("native_pill", NATIVE_PILL), ("lean_tray", LEAN_TRAY)] {
        println!("cargo::rustc-check-cfg=cfg({name})");
        if systems.contains(&system.as_str()) {
            println!("cargo::rustc-cfg={name}");
        }
    }
    foundation_models::build();
    speech::build();
    println!("cargo:rerun-if-env-changed=VERENU_BUILD_FINGERPRINT");
    println!("cargo:rerun-if-env-changed=VERENU_BUILD_FINGERPRINT_FILE");
    if let Ok(fingerprint_file) = std::env::var("VERENU_BUILD_FINGERPRINT_FILE") {
        println!("cargo:rerun-if-changed={fingerprint_file}");
    }
    println!(
        "cargo:rustc-env=VERENU_BUILD_FINGERPRINT={}",
        std::env::var("VERENU_BUILD_FINGERPRINT").unwrap_or_default()
    );
    // `native-testing` turns on `dev-session` too. Neither may reach somebody who installs Verenu.
    if (std::env::var_os("CARGO_FEATURE_DEV_SESSION").is_some()
        || std::env::var_os("CARGO_FEATURE_ANDROID_LOCAL_TESTING").is_some())
        && std::env::var("PROFILE").as_deref() == Ok("release")
    {
        panic!("dev-session and native testing features are forbidden in release builds");
    }
    println!("cargo:rerun-if-env-changed=VERENU_REQUIRE_POSTHOG");
    println!("cargo:rerun-if-env-changed=POSTHOG_PROJECT_TOKEN");
    println!("cargo:rerun-if-env-changed=POSTHOG_HOST");
    let require_posthog = match std::env::var("VERENU_REQUIRE_POSTHOG") {
        Ok(value) if value == "1" => true,
        Ok(value) if value == "0" => false,
        Ok(_) => panic!("VERENU_REQUIRE_POSTHOG must be 0 or 1"),
        Err(_) => false,
    };
    let posthog_token = std::env::var("POSTHOG_PROJECT_TOKEN").ok();
    let posthog_host = std::env::var("POSTHOG_HOST").ok();
    if let Err(error) = posthog::validate_release_config(
        require_posthog,
        posthog_token.as_deref(),
        posthog_host.as_deref(),
    ) {
        panic!("{error}");
    }
    if let Some(token) = posthog_token.filter(|value| !value.trim().is_empty()) {
        println!("cargo:rustc-env=VERENU_POSTHOG_PROJECT_TOKEN={}", token);
    }
    if let Some(host) = posthog_host.filter(|value| !value.trim().is_empty()) {
        println!("cargo:rustc-env=VERENU_POSTHOG_HOST={host}");
    }
    // Build scripts themselves run for the host, so `cfg(target_os =
    // "windows")` describes this machine rather than Cargo's Android target.
    // Read CARGO_CFG_TARGET_OS for cross-compiles and keep desktop-only native
    // bridges out of mobile builds.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        #[cfg(target_os = "windows")]
        build_windows_titlebar();
    }

    if std::env::consts::OS == "macos" {
        println!("cargo:rerun-if-changed=src/system/macos_ax_text_marker.m");
        cc::Build::new()
            .file("src/system/macos_ax_text_marker.m")
            .flag("-fobjc-arc")
            .compile("verenu_macos_ax_text_marker");
    }

    if target_os == "android" {
        println!("cargo:rustc-link-arg=-lc++abi");
    }

    let is = |name: &str, value: &str| std::env::var(name).as_deref() == Ok(value);
    if target_os == "linux" && is("CARGO_CFG_TARGET_ARCH", "x86_64") && is("PROFILE", "release") {
        keep_memory_low();
    }

    println!("cargo:rerun-if-changed=Info.plist");
    println!("cargo:rerun-if-changed=tauri.dev.conf.json");
    println!("cargo:rerun-if-changed=tauri.dev.windows.conf.json");
    println!("cargo:rerun-if-changed=permissions");
    println!("cargo:rerun-if-changed=icons/icon.png");
    println!("cargo:rerun-if-changed=icons/icon.icns");
    println!("cargo:rerun-if-changed=icons/verenu-mark.svg");
    println!("cargo:rerun-if-changed=src/generated_icon_geometry.rs");

    let mut attributes =
        tauri_build::Attributes::new().plugin("verenu-security", tauri_build::InlinedPlugin::new());
    if target_os == "windows" {
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        tauri_build::try_build(attributes).expect("failed to run Tauri build script");
        link_windows_manifest();
    } else {
        tauri_build::try_build(attributes).expect("failed to run Tauri build script");
    }
}

fn link_windows_manifest() {
    use std::{env, fs, path::PathBuf};

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }

    const MANIFEST: &str = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
</assembly>
"#;

    let manifest_path =
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("verenu.exe.manifest");
    fs::write(&manifest_path, MANIFEST).expect("write Windows application manifest");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg=/MANIFESTINPUT:{}",
        manifest_path.display()
    );
    // Lets Windows find the Windows App SDK classes in the DLLs beside the executable. Without it
    // they only work on a PC where Microsoft's runtime is installed.
    println!(
        "cargo:rustc-link-arg=/MANIFESTINPUT:{}",
        manifest_path
            .with_file_name("windows-titlebar")
            .join("WindowsAppSDK.manifest")
            .display()
    );
}

#[cfg(target_os = "windows")]
fn build_windows_titlebar() {
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process::Command,
    };

    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let native = manifest.join("native/windows");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("aarch64") => "ARM64",
        other => panic!("unsupported Windows architecture for title bar bridge: {other:?}"),
    };
    let configuration = if env::var_os("DEBUG").as_deref() == Some(std::ffi::OsStr::new("true")) {
        "Debug"
    } else {
        "Release"
    };
    let stage = native.join("runtime").join(arch.to_ascii_lowercase());
    let cargo_out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let native_out = cargo_out.join("windows-titlebar");
    let native_obj = cargo_out.join("windows-titlebar-obj");
    fs::create_dir_all(&stage).expect("create Windows title bar runtime directory");

    let vswhere =
        Path::new(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe");
    let msbuild = if vswhere.exists() {
        let output = Command::new(vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.Component.MSBuild",
                "-find",
                r"MSBuild\**\Bin\MSBuild.exe",
            ])
            .output()
            .expect("run vswhere");
        let output = String::from_utf8(output.stdout).expect("vswhere output is UTF-8");
        PathBuf::from(
            output
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .expect("vswhere found no MSBuild"),
        )
    } else {
        PathBuf::from("MSBuild.exe")
    };
    let status = Command::new(msbuild)
        .arg(native.join("Verenu.WindowsChrome.vcxproj"))
        .args(["/restore", "/m", "/v:minimal"])
        .arg(format!("/p:Configuration={configuration}"))
        .arg(format!("/p:Platform={arch}"))
        .arg(format!("/p:OutDir={}\\", native_out.display()))
        .arg(format!("/p:IntDir={}\\", native_obj.display()))
        .status()
        .expect("run MSBuild for Windows title bar bridge");
    assert!(status.success(), "Windows title bar bridge failed to build");

    fn copy_changed(source: &Path, destination: &Path) {
        let unchanged = fs::read(source)
            .ok()
            .zip(fs::read(destination).ok())
            .is_some_and(|(a, b)| a == b);
        if !unchanged {
            fs::copy(source, destination).unwrap_or_else(|error| {
                panic!(
                    "copy {} to {}: {error}",
                    source.display(),
                    destination.display()
                )
            });
        }
    }

    for name in ["Verenu.WindowsChrome.dll", "Verenu.WindowsChrome.pri"] {
        let source = native_out.join(name);
        if source.exists() {
            copy_changed(&source, &stage.join(name));
        }
    }

    let packages = env::var_os("NUGET_PACKAGES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("USERPROFILE").expect("USERPROFILE is set"))
                .join(".nuget/packages")
        });
    let project = fs::read_to_string(native.join("Verenu.WindowsChrome.vcxproj"))
        .expect("read the Windows title bar project");
    for package in [
        "Microsoft.WindowsAppSDK.Foundation",
        "Microsoft.WindowsAppSDK.InteractiveExperiences",
    ] {
        let version = project
            .split_once(&format!("Include=\"{package}\" Version=\""))
            .and_then(|(_, rest)| rest.split_once('"'))
            .unwrap_or_else(|| panic!("{package} has no version in the title bar project"))
            .0;
        let payload = packages
            .join(package.to_ascii_lowercase())
            .join(version)
            .join("runtimes-framework")
            .join(format!("win-{}", arch.to_ascii_lowercase()))
            .join("native");
        for entry in fs::read_dir(&payload).unwrap_or_else(|error| {
            panic!(
                "read Windows App SDK payload {}: {error}",
                payload.display()
            )
        }) {
            let entry = entry.expect("read Windows App SDK payload entry");
            if entry.file_type().expect("read payload type").is_file() {
                copy_changed(&entry.path(), &stage.join(entry.file_name()));
            }
        }
    }

    let profile = env::var("PROFILE").expect("Cargo profile");
    let target_profile = cargo_out
        .ancestors()
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name == profile.as_str())
        })
        .expect("Cargo profile directory in OUT_DIR")
        .to_path_buf();
    fs::create_dir_all(&target_profile).expect("create Cargo profile directory");
    for entry in fs::read_dir(&stage).expect("read staged title bar runtime") {
        let entry = entry.expect("read staged runtime entry");
        if entry
            .file_type()
            .expect("read staged runtime type")
            .is_file()
        {
            copy_changed(&entry.path(), &target_profile.join(entry.file_name()));
        }
    }

    println!("cargo:rerun-if-changed=native/windows/extended_titlebar.cpp");
    println!("cargo:rerun-if-changed=native/windows/extended_titlebar.h");
    println!("cargo:rerun-if-changed=native/windows/Verenu.WindowsChrome.vcxproj");
}

/// Linker options that cost nothing while Verenu runs. docs/MEMORY.md has the numbers.
fn keep_memory_low() {
    // Packs the list of addresses to correct at every start from 1.7 MB to a few kilobytes.
    // Needs glibc 2.36, and a build on Ubuntu 24.04 needs 2.39 anyway.
    println!("cargo:rustc-link-arg-bins=-Wl,-z,pack-relative-relocs");

    // Puts the functions that Verenu needs in the tray and for a dictation next to each
    // other. A name that no longer exists does no harm.
    let list = "linux/first-code.txt";
    println!("cargo:rerun-if-changed={list}");
    let names = std::fs::read_to_string(list).expect("linux/first-code.txt is part of the repository");
    let mut script = String::from("SECTIONS {\n  .text.first : {\n");
    // C++ sets itself up at every start. The assembly of `ring` has no section per function.
    script.push_str("    *(.text.startup .text.startup.*)\n    *p256-x86_64*(.text) *sha256-x86_64*(.text)\n");
    for name in names.lines() {
        // The compiler puts some in `.text.unlikely.` or `.text.hot.`.
        script.push_str(&format!("    *(.text*.{name})\n"));
    }
    script.push_str("  }\n}\nINSERT BEFORE .text;\n");
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("first-code.ld");
    std::fs::write(&path, script).unwrap();
    println!("cargo:rustc-link-arg-bins=-Wl,-T,{}", path.display());
}
