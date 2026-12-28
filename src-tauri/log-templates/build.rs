//! Collects the format string of every `log::level!(…)` call in the app.
//!
//! This is its own crate so an edit to the app only reruns this scan, and not the
//! app's own build script with its native bridges.
use std::{env, fmt::Write, fs, path::Path};

fn main() {
    let app = Path::new(&env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../src");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", app.display());
    let mut table = String::from("pub static TEMPLATES: &[(&str, &[&str])] = &[\n");
    scan(&app, "src", &mut table);
    table.push_str("];\n");
    let output = Path::new(&env::var_os("OUT_DIR").unwrap()).join("templates.rs");
    fs::write(output, table).expect("write log templates");
}

fn scan(directory: &Path, name: &str, table: &mut String) {
    let mut entries: Vec<_> = fs::read_dir(directory).expect("read source directory").flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = format!("{name}/{}", entry.file_name().to_string_lossy());
        if path.is_dir() {
            scan(&path, &name, table);
        } else if name.ends_with(".rs") {
            let source = fs::read_to_string(&path).expect("read source file");
            let literals = literals(&source);
            if !literals.is_empty() {
                writeln!(table, "({name:?}, &[{}]),", literals.join(", ")).unwrap();
            }
        }
    }
}

fn literals(source: &str) -> Vec<&str> {
    source
        .split("log::")
        .skip(1)
        .filter_map(|call| {
            let call = ["error", "warn", "info", "debug", "trace"]
                .iter()
                .find_map(|level| call.strip_prefix(level))?;
            let mut arguments = call.strip_prefix("!(")?.trim_start();
            if let Some(target) = arguments.strip_prefix("target:") {
                let target = target.trim_start();
                let end = string_end(target).unwrap_or(0);
                arguments = target[end..].split_once(',')?.1.trim_start();
            }
            Some(&arguments[..string_end(arguments)?])
        })
        .collect()
}

/// Length of the plain string literal at the start of `text`, with its quotes.
fn string_end(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (index, c) in text.strip_prefix('"')?.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return Some(index + 2),
            _ => {}
        }
    }
    None
}
