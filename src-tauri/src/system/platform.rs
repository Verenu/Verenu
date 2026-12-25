pub fn is_macos_intel() -> bool {
    cfg!(all(target_os = "macos", not(target_arch = "aarch64")))
}
