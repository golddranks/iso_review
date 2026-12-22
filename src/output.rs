//! Output path construction and collision handling.
//!
//! Function inputs live under `fn_inputs/`, module inputs under `mod_inputs/`.
//! Every generated path segment is sanitized; `app` mirrors these relative
//! input paths under `reviews/` for reviewer output.

use crate::model::FunctionTarget;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Returns a relative path for a module-doc input.
///
/// The crate root maps to `mod_inputs/crate.md`; other modules become sanitized
/// directory segments plus `<last>.md`.
pub(crate) fn module_output_rel_path(module: &[String]) -> PathBuf {
    let mut path = PathBuf::from("mod_inputs");
    if module.is_empty() {
        path.push("crate.md");
        return path;
    }
    for segment in &module[..module.len() - 1] {
        path.push(sanitize_segment(segment));
    }
    let last = &module[module.len() - 1];
    path.push(format!("{}.md", sanitize_segment(last)));
    path
}

/// Returns a relative path for a function input.
///
/// Module segments become directories under `fn_inputs/`;
/// the target's `item_parts` are sanitized, dot-joined into the filename,
/// and given `.md`.
pub(crate) fn output_rel_path(target: &FunctionTarget) -> PathBuf {
    let mut path = PathBuf::from("fn_inputs");
    for segment in &target.module {
        path.push(sanitize_segment(segment));
    }
    let item_name = target
        .item_parts
        .iter()
        .map(|part| sanitize_segment(part))
        .collect::<Vec<_>>()
        .join(".");
    path.push(format!("{item_name}.md"));
    path
}

/// Sanitizes one path segment for output filenames.
///
/// Keeps alphanumeric characters, `_`, and `-`; replaces other chars with `_`;
/// empty input becomes `_`.
fn sanitize_segment(segment: &str) -> String {
    let cleaned: String = segment
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "_".to_string()
    } else {
        cleaned
    }
}

/// Reserves `rel` in `used` or returns a `-N` sibling unique within `used`.
///
/// Collision suffixes start at `2`, use the original stem, and add `.md`;
/// the returned path is inserted into `used`.
pub(crate) fn unique_output_path(rel: PathBuf, used: &mut HashSet<PathBuf>) -> PathBuf {
    if used.insert(rel.clone()) {
        return rel;
    }
    let parent = rel.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = rel
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "input".to_string());
    let mut counter = 2u64;
    loop {
        let candidate = parent.join(format!("{stem}-{counter}.md"));
        if used.insert(candidate.clone()) {
            return candidate;
        }
        counter += 1;
    }
}

/// Displays a path with forward slashes for Markdown output.
pub(crate) fn rel_display(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
