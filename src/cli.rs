//! Command-line argument parsing.
//!
//! Accepts an optional positional crate directory and an optional `--out`
//! `<dir>` (`-o <dir>`) output directory. Defaults are `.` and `iso_review`.
//! `--help`/`-h` prints usage and returns `Ok(None)` so the caller exits
//! without work.

use crate::Result;
use std::env;
use std::path::PathBuf;

/// Returns the single-line CLI usage message.
pub(crate) fn usage() -> &'static str {
    "Usage: iso_review [crate-dir] [--out <dir>]\n"
}

/// Parses process arguments into `(crate_dir, out_dir)`.
///
/// Returns `Ok(None)` after printing help. Returns `Err` for a missing value
/// after `--out`/`-o`, unknown options, or extra positional arguments.
pub(crate) fn parse_args() -> Result<Option<(PathBuf, PathBuf)>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut crate_dir: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--help" | "-h" => {
                print!("{}", usage());
                return Ok(None);
            }
            "--out" | "-o" => {
                index += 1;
                let value = args.get(index).ok_or("missing value for --out")?;
                out_dir = Some(PathBuf::from(value));
            }
            arg if arg.starts_with('-') => {
                return Err(format!("unknown option: {arg}").into());
            }
            arg => {
                if crate_dir.is_some() {
                    return Err("unexpected extra argument".into());
                }
                crate_dir = Some(PathBuf::from(arg));
            }
        }
        index += 1;
    }
    let crate_dir = crate_dir.unwrap_or_else(|| PathBuf::from("."));
    let out_dir = out_dir.unwrap_or_else(|| PathBuf::from("iso_review"));
    Ok(Some((crate_dir, out_dir)))
}
