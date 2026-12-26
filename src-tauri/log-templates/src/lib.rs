include!(concat!(env!("OUT_DIR"), "/templates.rs"));

/// Format strings of the log calls in one source file, as `file!()` names it.
pub fn in_file(file: &str) -> &'static [&'static str] {
    let file = file.replace('\\', "/");
    TEMPLATES
        .iter()
        .find(|(name, _)| *name == file)
        .map_or(&[], |(_, templates)| templates)
}
