//! Produce self-contained review inputs for a Rust crate.
//!
//! The tool parses a crate with `syn`, records definitions and review targets,
//! and writes Markdown inputs for isolated function and module reviews.
//! Referenced function bodies are omitted; function inputs carry docs,
//! signatures, target bodies, and declarations of directly referenced items.
//! Module inputs carry parent docs, target docs, and bodyless item signatures.
//! `meta_review.md` coordinates meta-review.
//!
//! Settings and credentials live under `~/.config/iso-review`.
//! The API key file must have mode `0600` permissions.
//!
//! # Pipeline
//!
//! 1. `cli` parses `[crate-dir]` (default `.`) and `[--out <dir>]` (default
//!    `iso_review`).
//! 2. `parse` and `model` walk modules and build `Model`/`Def`/targets.
//! 3. `references` resolves referenced definitions and collects identifiers.
//! 4. `render` writes function and module inputs under `--out`;
//!    `output` assigns paths.
//! 5. `api` optionally runs isolated reviews into `reviews/` under `--out`.
//! 6. `app` writes `meta_review.md`, listing input/review pairs with parsed
//!    grades and findings for meta-review.
//! 7. `guidance` supplies the review rubrics embedded in every input.
//!
//! # Module map
//!
//! - `api`: optional OpenAI-compatible reviewer requests.
//! - `app`: top-level orchestration and live progress reporting.
//! - `cli`: CLI argument parsing and usage text.
//! - `config`: user config and `0600` credentials file loading.
//! - `guidance`: embedded function, module, and meta-review prompts.
//! - `model`: `Model`, `Def`, `FunctionTarget`, and collected reference sets.
//! - `output`: `fn_inputs/`, `mod_inputs/`, and collision-safe filenames.
//! - `parse`: `Model::load` and AST/module walking into the model.
//! - `references`: identifier collection, naming, and reference resolution.
//! - `render`: Markdown rendering for all generated inputs.
//! - `source`: doc extraction, byte ranges, and bodyless declarations.
//! - `summary`: grade and findings extraction from generated review outputs.

mod api;
mod app;
mod cli;
mod config;
mod guidance;
mod model;
mod output;
mod parse;
mod references;
mod render;
mod source;
mod summary;

use std::error::Error;

/// Convenience result type for fallible tool operations.
pub(crate) type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Binary entry point; reports errors to stderr and exits with status 1.
fn main() {
    if let Err(err) = app::run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}
