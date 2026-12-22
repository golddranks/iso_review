//! Top-level orchestration for input generation and optional API reviews.
//!
//! Parses arguments, loads the crate model, renders function and module inputs,
//! optionally runs isolated API reviews in parallel with live progress,
//! and writes the meta-review input. Settings and credentials come from
//! `config`; review files mirror input paths under `reviews/`.

use crate::Result;
use crate::api::{review_agent, review_input};
use crate::cli::parse_args;
use crate::config;
use crate::model::Model;
use crate::output::{module_output_rel_path, output_rel_path, rel_display, unique_output_path};
use crate::references::{full_display, missing_called_functions, path_of};
use crate::render::{render_meta_review_input, render_module_input, render_target};
use crate::summary::{self, Summary};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Runs the full input-generation and optional review workflow.
///
/// Writes inputs under `fn_inputs/` and `mod_inputs/`,
/// optionally runs API reviews into `reviews/`, warns on failed reviews instead
/// of aborting, then writes `meta_review.md`.
pub(crate) fn run() -> Result<()> {
    let Some((crate_dir, out_dir)) = parse_args()? else {
        return Ok(());
    };
    if !crate_dir.is_dir() {
        return Err(format!("{}: not a directory", crate_dir.display()).into());
    }
    let config = config::load()?;
    let model = Model::load(crate_dir)?;
    for warning in &model.warnings {
        eprintln!("warning: {warning}");
    }
    fs::create_dir_all(&out_dir)?;

    let mut order: Vec<usize> = (0..model.targets.len()).collect();
    order.sort_by_key(|&index| {
        let target = &model.targets[index];
        full_display(&path_of(&target.module, &target.item_parts))
    });

    let mut used = HashSet::new();
    let mut function_inputs = Vec::new();
    let mut written = 0usize;
    for index in order {
        let target = &model.targets[index];
        let label = full_display(&path_of(&target.module, &target.item_parts));
        for name in missing_called_functions(&model, target) {
            eprintln!("warning: {label}: `{name}` is missing from referenced items");
        }
        let rel = unique_output_path(output_rel_path(target), &mut used);
        let dest = out_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest, render_target(&model, target))?;
        function_inputs.push((label, rel_display(&rel)));
        written += 1;
    }
    let mut modules: Vec<Vec<String>> = model.module_docs.keys().cloned().collect();
    modules.sort_by_key(|module| full_display(module));
    let mut module_inputs = Vec::new();
    let mut module_written = 0usize;
    for module in &modules {
        let label = full_display(module);
        let rel = unique_output_path(module_output_rel_path(module), &mut used);
        let dest = out_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest, render_module_input(&model, module))?;
        module_inputs.push((label, rel_display(&rel)));
        module_written += 1;
    }
    let reviews_generated = config.api_key.is_some();
    let mut reviews_written = 0usize;
    let interactive = std::io::stdout().is_terminal();
    let mut failures: HashMap<String, String> = HashMap::new();
    if config.api_key.is_some() {
        let inputs: Vec<(&String, &String)> = function_inputs
            .iter()
            .chain(module_inputs.iter())
            .map(|(label, rel)| (label, rel))
            .collect();
        let total = inputs.len();
        let workers = config.concurrency.min(total.max(1));
        if interactive {
            println!(
                "running {total} reviews via {} with model {} ({workers} concurrent)",
                config.api_url, config.model
            );
            let _ = std::io::stdout().flush();
        }
        let next = AtomicUsize::new(0);
        let completed = AtomicUsize::new(0);
        thread::scope(|scope| {
            let mut handles = Vec::new();
            for _ in 0..workers {
                handles.push(scope.spawn(|| {
                    let agent = review_agent();
                    let mut worker_failures = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= total {
                            break;
                        }
                        let (label, rel) = inputs[index];
                        let number = index + 1;
                        if interactive {
                            println!("[{number}/{total}] reviewing {label} ...");
                            let _ = std::io::stdout().flush();
                        }
                        match write_review(&agent, &config, &out_dir, rel) {
                            Ok(len) => {
                                if interactive {
                                    let review_rel = PathBuf::from("reviews").join(rel);
                                    println!(
                                        "[{number}/{total}] wrote {} ({len} bytes)",
                                        rel_display(&review_rel)
                                    );
                                    let _ = std::io::stdout().flush();
                                }
                                completed.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(err) => {
                                eprintln!("warning: {label}: {err}");
                                worker_failures.push((rel.clone(), err));
                            }
                        }
                    }
                    worker_failures
                }));
            }
            for handle in handles {
                match handle.join() {
                    Ok(worker_failures) => {
                        for (rel, err) in worker_failures {
                            failures.insert(rel, err);
                        }
                    }
                    Err(_) => eprintln!("warning: a review worker panicked"),
                }
            }
        });
        reviews_written = completed.load(Ordering::Relaxed);
    }
    let mut summaries: HashMap<String, Summary> = HashMap::new();
    if reviews_generated {
        for (_, rel) in function_inputs.iter().chain(module_inputs.iter()) {
            let review_path = out_dir.join("reviews").join(rel);
            let summary = match fs::read_to_string(&review_path) {
                Ok(text) => summary::parse_review(&text),
                Err(_) => Summary::unknown(),
            };
            summaries.insert(rel.clone(), summary);
        }
    }
    let meta_rel = unique_output_path(PathBuf::from("meta_review.md"), &mut used);
    let meta_dest = out_dir.join(&meta_rel);
    fs::write(
        &meta_dest,
        render_meta_review_input(
            &function_inputs,
            &module_inputs,
            reviews_generated,
            &summaries,
            &failures,
        ),
    )?;
    let reviews_summary = if reviews_generated {
        let mut summary = format!(" and {reviews_written} review outputs");
        if !failures.is_empty() {
            summary.push_str(&format!(" ({} failed)", failures.len()));
        }
        summary
    } else {
        String::new()
    };
    println!(
        "wrote {written} inputs, {module_written} module doc inputs{reviews_summary}, \
and meta-review input to {}",
        out_dir.display()
    );
    println!(
        "NEXT STEP: start a subagent now with `{}` as its prompt. \
         Do not meta-review in this conversation: a fresh subagent avoids bias \
         from this chat and keeps this session's token window free of review \
         output.",
        meta_dest.display()
    );
    Ok(())
}

/// Runs one review request and writes the output under `reviews/`.
///
/// Returns the review length in bytes on success.
fn write_review(
    agent: &ureq::Agent,
    config: &config::Config,
    out_dir: &Path,
    rel: &str,
) -> std::result::Result<usize, String> {
    let input = fs::read_to_string(out_dir.join(rel)).map_err(|err| err.to_string())?;
    let review = review_input(agent, config, &input).map_err(|err| err.to_string())?;
    let review_dest = out_dir.join("reviews").join(rel);
    if let Some(parent) = review_dest.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    fs::write(&review_dest, &review).map_err(|err| err.to_string())?;
    Ok(review.len())
}
