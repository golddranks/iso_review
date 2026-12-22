//! Markdown rendering for function inputs, module-doc inputs,
//! and the meta-review input.
//!
//! Rendering includes review guidance, crate and module docs,
//! target source or declarations, bodyless referenced items,
//! and module item lists. Code and documentation are fenced with a
//! collision-safe fence.

use crate::guidance::{
    FUNCTION_REVIEW_GUIDANCE, META_REVIEW_OUTPUT, META_REVIEW_PREAMBLE, MODULE_REVIEW_GUIDANCE,
};
use crate::model::{DefKind, FunctionTarget, Model};
use crate::references::{full_display, path_of, resolve_references};
use crate::summary::Summary;
use std::collections::HashMap;

/// Renders the Markdown input for one module-doc review.
///
/// Includes crate/module visibility context, parent docs from the crate root
/// down, target module docs, and docs/signatures of items declared directly in
/// the module.
pub(crate) fn render_module_input(model: &Model, module: &[String]) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# Module doc input: `{}`\n\n",
        full_display(module)
    ));
    out.push_str(MODULE_REVIEW_GUIDANCE);
    out.push_str("## Module context\n\n");
    let crate_kind = if model.is_binary {
        "binary (internal)"
    } else {
        "library"
    };
    out.push_str(&format!("- Crate kind: {crate_kind}\n"));
    let visibility = if module.is_empty() {
        "crate root"
    } else {
        model
            .module_visibility
            .get(module)
            .map(String::as_str)
            .unwrap_or("unknown")
    };
    out.push_str(&format!("- Module visibility: `{visibility}`\n"));
    let mut chain = String::from("`crate` (root)");
    for len in 1..=module.len() {
        let key = &module[..len];
        let visibility = model
            .module_visibility
            .get(key)
            .map(String::as_str)
            .unwrap_or("unknown");
        chain.push_str(&format!(" -> `{}` ({visibility})", full_display(key)));
    }
    out.push_str(&format!("- Enclosing chain: {chain}\n\n"));
    for len in 0..=module.len() {
        let key = &module[..len];
        let Some(docs) = model.module_docs.get(key) else {
            continue;
        };
        let is_target = len == module.len();
        if is_target {
            out.push_str(&format!(
                "## Target module docs: `{}`\n\n",
                full_display(key)
            ));
        } else if len == 0 {
            out.push_str("## Parent crate docs\n\n");
        } else {
            out.push_str(&format!(
                "## Parent module docs: `{}`\n\n",
                full_display(key)
            ));
        }
        let docs = docs.trim_end();
        if docs.is_empty() {
            out.push_str("(no documentation)\n\n");
        } else {
            out.push_str(&markdown_block(docs));
            out.push('\n');
        }
    }
    let mut items: Vec<usize> = model
        .defs
        .iter()
        .enumerate()
        .filter(|(_, def)| {
            if def.module.as_slice() != module {
                return false;
            }
            match def.kind {
                DefKind::Function
                | DefKind::Struct
                | DefKind::Enum
                | DefKind::Union
                | DefKind::TypeAlias
                | DefKind::Trait
                | DefKind::Const
                | DefKind::Static => def.path.len() == module.len() + 1,
                DefKind::Method | DefKind::AssocConst | DefKind::AssocType => {
                    def.path.len() == module.len() + 2
                }
                DefKind::Field | DefKind::Variant => false,
            }
        })
        .map(|(index, _)| index)
        .collect();
    items.sort_by(|&left, &right| {
        let left = &model.defs[left];
        let right = &model.defs[right];
        (left.kind, full_display(&left.path)).cmp(&(right.kind, full_display(&right.path)))
    });
    out.push_str(&format!("## Items in `{}`\n\n", full_display(module)));
    if items.is_empty() {
        out.push_str("(no items)\n");
        return out;
    }
    for index in items {
        let def = &model.defs[index];
        out.push_str(&format!(
            "### `{}` — {} (`{}`)\n\n",
            full_display(&def.path),
            def.kind.label(),
            def.file
        ));
        out.push_str(&code_block(&def.decl));
        out.push('\n');
    }
    out
}

/// Renders the meta-review input.
///
/// `function_inputs` and `module_inputs` hold `(label, relative path)` pairs.
/// Embeds the review criteria, lists input/review pairs with parsed `summary`
/// grades and findings when present, and states the required output format.
/// `reviews_generated` controls the note about missing review outputs;
/// `failures` maps relative input paths to error text for reviews that failed.
pub(crate) fn render_meta_review_input(
    function_inputs: &[(String, String)],
    module_inputs: &[(String, String)],
    reviews_generated: bool,
    summaries: &HashMap<String, Summary>,
    failures: &HashMap<String, String>,
) -> String {
    let mut out = String::new();
    out.push_str(META_REVIEW_PREAMBLE);
    out.push_str("## Function review criteria\n\n");
    let function_rubric = FUNCTION_REVIEW_GUIDANCE
        .strip_prefix("## Review guidance\n\n")
        .unwrap_or(FUNCTION_REVIEW_GUIDANCE);
    out.push_str(function_rubric);
    out.push_str("## Module doc review criteria\n\n");
    let module_rubric = MODULE_REVIEW_GUIDANCE
        .strip_prefix("## Review guidance\n\n")
        .unwrap_or(MODULE_REVIEW_GUIDANCE);
    out.push_str(module_rubric);
    out.push_str("## Inputs and review outputs\n\n");
    out.push_str("Paths are relative to this output directory.\n\n");
    if !reviews_generated {
        out.push_str("No review outputs were generated for this run.\n\n");
    } else if !failures.is_empty() {
        out.push_str(
            "Reviews marked `failed` produced no output; report them as failed \
             without grading.\n\n",
        );
    }
    out.push_str("### Function inputs\n\n");
    if function_inputs.is_empty() {
        out.push_str("(none)\n\n");
    } else {
        for (label, rel) in function_inputs {
            push_review_entry(&mut out, label, rel, summaries.get(rel), failures.get(rel));
        }
        out.push('\n');
    }
    out.push_str("### Module doc inputs\n\n");
    if module_inputs.is_empty() {
        out.push_str("(none)\n\n");
    } else {
        for (label, rel) in module_inputs {
            push_review_entry(&mut out, label, rel, summaries.get(rel), failures.get(rel));
        }
        out.push('\n');
    }
    out.push_str(META_REVIEW_OUTPUT);
    out
}

/// Appends one input/review entry, adding summary or failure lines.
fn push_review_entry(
    out: &mut String,
    label: &str,
    rel: &str,
    summary: Option<&Summary>,
    failure: Option<&String>,
) {
    out.push_str(&format!("- `{label}`\n  - input: `{rel}`\n"));
    out.push_str(&format!("  - review: `reviews/{rel}`\n"));
    if let Some(failure) = failure {
        out.push_str(&format!("  - failed: {failure}\n"));
        return;
    }
    if let Some(summary) = summary {
        out.push_str(&format!("  - grade: {}\n", summary.grade_label()));
        out.push_str(&format!("  - findings: {}\n", summary.findings.label()));
    }
}

/// Renders the Markdown input for one function target.
///
/// Includes guidance, crate/module docs, the target source,
/// and sorted bodyless declarations of resolved referenced items.
pub(crate) fn render_target(model: &Model, target: &FunctionTarget) -> String {
    let mut out = String::new();
    let target_path = path_of(&target.module, &target.item_parts);
    out.push_str(&format!(
        "# Function input: `{}`\n\n",
        full_display(&target_path)
    ));
    out.push_str(FUNCTION_REVIEW_GUIDANCE);

    let root_key: Vec<String> = Vec::new();
    if let Some(docs) = model.module_docs.get(&root_key)
        && !docs.trim().is_empty()
    {
        out.push_str("## Crate docs\n\n");
        out.push_str(&markdown_block(docs));
        out.push('\n');
    }
    for len in 1..=target.module.len() {
        let key = &target.module[..len];
        if let Some(docs) = model.module_docs.get(key) {
            if docs.trim().is_empty() {
                continue;
            }
            out.push_str(&format!("## Module docs: `{}`\n\n", full_display(key)));
            out.push_str(&markdown_block(docs));
            out.push('\n');
        }
    }

    out.push_str(&format!("## Target function (`{}`)\n\n", target.file));
    out.push_str(&code_block(&target.source));
    out.push('\n');

    out.push_str("## Referenced items\n\n");
    let mut refs = resolve_references(model, target);
    if refs.is_empty() {
        out.push_str("(none resolved within the crate)\n");
        return out;
    }
    refs.sort_by(|&left, &right| {
        let left = &model.defs[left];
        let right = &model.defs[right];
        (full_display(&left.path), left.kind).cmp(&(full_display(&right.path), right.kind))
    });
    for index in refs {
        let def = &model.defs[index];
        out.push_str(&format!(
            "### `{}` — {} (`{}`)\n\n",
            full_display(&def.path),
            def.kind.label(),
            def.file
        ));
        out.push_str(&code_block(&def.decl));
        out.push('\n');
    }
    out
}

/// Removes the common leading indentation from non-blank lines.
///
/// Blank lines become empty and lines are rejoined with `\n`;
/// input ending in blank lines can therefore leave a trailing newline.
fn dedent(code: &str) -> String {
    let indent = code
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.chars().take_while(|ch| ch.is_whitespace()).count())
        .min()
        .unwrap_or(0);
    code.lines()
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                line.chars().skip(indent).collect()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Wraps `code` in a Markdown fence tagged with `lang`.
///
/// The fence is at least three backticks and longer than any backtick run in
/// `code`; trailing whitespace is trimmed.
fn fenced_block(code: &str, lang: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for ch in code.chars() {
        if ch == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}{lang}\n{}\n{fence}\n", code.trim_end())
}

/// Dedents `code` and wraps it in a `rust` code fence.
fn code_block(code: &str) -> String {
    let code = dedent(code);
    fenced_block(&code, "rust")
}

/// Trims trailing whitespace from `docs` and wraps it in a `markdown` fence.
fn markdown_block(docs: &str) -> String {
    fenced_block(docs.trim_end(), "markdown")
}
