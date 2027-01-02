use serde::Deserialize;
use std::collections::HashMap;

pub(crate) const CRASH_MAP_FILE: &str = "crash-map.json";
const MAX_FRAMES: usize = 32;
const MAX_PATH_LENGTH: usize = 160;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrashLocation {
    Source { file: String, line: u32 },
    OutsideRepo,
    Unknown,
}

impl CrashLocation {
    /// Reads the location of a Rust panic. Cargo compiles this crate from
    /// `src-tauri`, so its own files are relative and every other path is not ours.
    pub(crate) fn from_panic(location: Option<&std::panic::Location<'_>>) -> Self {
        location.map_or(Self::Unknown, |location| Self::from_rust_path(location.file(), location.line()))
    }

    pub(super) fn from_rust_path(file: &str, line: u32) -> Self {
        let file = format!("src-tauri/{}", file.replace('\\', "/"));
        if is_repo_source(&file) {
            Self::Source { file, line }
        } else {
            Self::OutsideRepo
        }
    }

    pub(super) fn parts(&self) -> (&str, u32) {
        match self {
            Self::Source { file, line } if is_repo_source(file) => (file, *line),
            Self::Source { .. } | Self::OutsideRepo => ("outside_repo", 0),
            Self::Unknown => ("unknown", 0),
        }
    }
}

fn is_repo_source(path: &str) -> bool {
    let (rest, extensions): (_, &[&str]) = if let Some(rest) = path.strip_prefix("src-tauri/src/").or_else(|| path.strip_prefix("src-tauri/vendor/")) {
        (rest, &[".rs"])
    } else if let Some(rest) = path.strip_prefix("src/") {
        (rest, &[".ts", ".js", ".svelte"])
    } else {
        return false;
    };
    path.len() <= MAX_PATH_LENGTH
        && extensions.iter().any(|extension| rest.ends_with(extension))
        && rest.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        })
}

/// A position in a built interface file, counted from 1 as browsers do.
#[derive(Clone, Debug, Deserialize)]
pub struct BundlePosition {
    chunk: String,
    line: u32,
    column: u32,
}

#[derive(Deserialize)]
pub(crate) struct CrashMap {
    files: Vec<String>,
    chunks: HashMap<String, Vec<i64>>,
}

impl CrashMap {
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }

    pub(crate) fn locate(&self, frames: &[BundlePosition]) -> CrashLocation {
        let mut known = false;
        for frame in frames.iter().take(MAX_FRAMES) {
            let Some((file, line)) = self.source_at(frame) else { continue };
            known = true;
            if is_repo_source(file) {
                return CrashLocation::Source { file: file.to_owned(), line };
            }
        }
        if known { CrashLocation::OutsideRepo } else { CrashLocation::Unknown }
    }

    fn source_at(&self, frame: &BundlePosition) -> Option<(&str, u32)> {
        let target = (i64::from(frame.line) - 1, i64::from(frame.column) - 1);
        let (mut line, mut column, mut file, mut source) = (0, 0, 0, 0);
        let mut found = None;
        for step in self.chunks.get(&frame.chunk)?.as_chunks::<4>().0 {
            column = if step[0] == 0 { column + step[1] } else { step[1] };
            line += step[0];
            file += step[2];
            source += step[3];
            if (line, column) > target {
                break;
            }
            found = (line == target.0).then_some((file, source));
        }
        let (file, source) = found?;
        Some((self.files.get(usize::try_from(file).ok()?)?, u32::try_from(source).ok()?))
    }
}
