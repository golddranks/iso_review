//! Source-text extraction for declarations, docs, and byte ranges.
//!
//! Helpers here convert `syn` spans into byte ranges in the original UTF-8 file
//! text, attach leading doc comments, and render bodyless declarations for
//! review inputs. Doc extraction strips one leading ASCII space per line and
//! joins with `\n`; byte offsets must be valid character boundaries in `text`.

use proc_macro2::{Span, TokenTree};
use quote::ToTokens;
use std::ops::Range;

/// Collects doc attributes into plain Markdown lines.
///
/// `inner` selects inner docs (`//!`) when true and outer docs (`///`) when
/// false. Non-doc attributes and non-literal doc forms are skipped.
pub(crate) fn docs_from_attrs(attrs: &[syn::Attribute], inner: bool) -> String {
    let mut lines = Vec::new();
    for attr in attrs {
        let is_inner = matches!(attr.style, syn::AttrStyle::Inner(_));
        if is_inner != inner || !attr.path().is_ident("doc") {
            continue;
        }
        let syn::Meta::NameValue(value) = &attr.meta else {
            continue;
        };
        let syn::Expr::Lit(expr) = &value.value else {
            continue;
        };
        let syn::Lit::Str(lit) = &expr.lit else {
            continue;
        };
        let text = lit.value();
        if text.is_empty() {
            lines.push(String::new());
            continue;
        }
        for line in text.lines() {
            let line = line.strip_prefix(' ').unwrap_or(line);
            lines.push(line.to_string());
        }
    }
    lines.join("\n")
}

/// Returns the smallest byte range covering all tokens of `node`.
///
/// Spans use `proc-macro2` source locations; nodes with no tokens yield `None`.
pub(crate) fn range_of<T: ToTokens>(node: &T) -> Option<Range<usize>> {
    let mut range = None;
    for token in node.to_token_stream() {
        include_token_tree(&token, &mut range);
    }
    range
}

/// Extends `range` with every token span in `token`.
///
/// Groups include their opening and closing delimiters and recurse into their
/// contents.
fn include_token_tree(token: &TokenTree, range: &mut Option<Range<usize>>) {
    match token {
        TokenTree::Group(group) => {
            include_span(group.span_open(), range);
            for inner in group.stream() {
                include_token_tree(&inner, range);
            }
            include_span(group.span_close(), range);
        }
        other => include_span(other.span(), range),
    }
}

/// Widens `range` to cover the byte range of `span`.
///
/// Initializes the range when it is `None`.
fn include_span(span: Span, range: &mut Option<Range<usize>>) {
    let byte_range = span.byte_range();
    match range {
        Some(current) => {
            current.start = current.start.min(byte_range.start);
            current.end = current.end.max(byte_range.end);
        }
        None => *range = Some(byte_range),
    }
}

/// Returns the source for `full`, including leading doc comments.
///
/// The returned text starts at the earliest leading doc comment found by
/// `leading_docs_start` and has trailing whitespace trimmed.
pub(crate) fn item_slice(text: &str, full: Range<usize>) -> String {
    let start = leading_docs_start(text, full.start);
    text[start..full.end].trim_end().to_string()
}

/// Finds the byte offset where leading doc comments for `start` begin.
///
/// Scans backward over contiguous doc comments, block-doc lines,
/// and blank lines. Returns the earliest doc line start,
/// or the start of the item's line when `start` follows only indentation,
/// otherwise `start` itself. `start` must be a UTF-8 char boundary in `text`.
fn leading_docs_start(text: &str, start: usize) -> usize {
    let mut cursor = start;
    let mut doc_start = None;
    loop {
        let line_start = text[..cursor].rfind('\n').map_or(0, |index| index + 1);
        if !text[line_start..cursor].trim().is_empty() || line_start == 0 {
            break;
        }
        let prev_end = line_start - 1;
        let prev_start = text[..prev_end].rfind('\n').map_or(0, |index| index + 1);
        let prev = text[prev_start..prev_end].trim_start();
        if prev.trim().is_empty() {
            cursor = prev_start;
            continue;
        }
        if prev.starts_with("///") || prev.starts_with("//!") {
            doc_start = Some(prev_start);
            cursor = prev_start;
            continue;
        }
        if prev.starts_with("/**") || prev.starts_with("/*!") {
            doc_start = Some(prev_start);
            cursor = prev_start;
            continue;
        }
        if prev.ends_with("*/") && !prev.starts_with("/*") {
            let mut after = prev_start;
            let mut opener = None;
            while after > 0 {
                let before_end = after - 1;
                let before_start = text[..before_end].rfind('\n').map_or(0, |index| index + 1);
                let line = text[before_start..before_end].trim_start();
                if line.starts_with("/**") || line.starts_with("/*!") {
                    opener = Some((before_start, true));
                    break;
                }
                if line.starts_with("/*") {
                    opener = Some((before_start, false));
                    break;
                }
                after = before_start;
            }
            if let Some((opener_start, true)) = opener {
                doc_start = Some(opener_start);
                cursor = opener_start;
                continue;
            }
        }
        break;
    }
    if let Some(doc_start) = doc_start {
        return doc_start;
    }
    let line_start = text[..start].rfind('\n').map_or(0, |index| index + 1);
    if text[line_start..start].trim().is_empty() {
        line_start
    } else {
        start
    }
}

/// Appends `;` to a trimmed declaration fragment.
///
/// If the last line contains `//`, the semicolon is placed on a new line so it
/// is not swallowed by the line comment.
fn decl_with_semicolon(slice: &str) -> String {
    let trimmed = slice.trim_end();
    let last_line = trimmed.rsplit('\n').next().unwrap_or(trimmed);
    if last_line.contains("//") {
        format!("{trimmed}\n;")
    } else {
        format!("{trimmed};")
    }
}

/// Renders a function or method declaration without its body.
///
/// `full` and `block` are byte ranges into `text`:
/// the whole item and its body block. Leading docs are included and the body is
/// replaced by a trailing semicolon.
pub(crate) fn fn_decl(text: &str, full: Range<usize>, block: Range<usize>) -> String {
    let start = leading_docs_start(text, full.start);
    decl_with_semicolon(&text[start..block.start])
}

/// Renders a trait declaration with bodyless member declarations.
///
/// `start` is the trait item's token start byte offset;
/// leading docs are found from it. Includes the header through `{`,
/// each member rendered by `trait_member_decl`, and a closing brace.
/// Members for which `trait_member_decl` returns `None` are skipped.
pub(crate) fn trait_decl(text: &str, item_trait: &syn::ItemTrait, start: usize) -> String {
    let start = leading_docs_start(text, start);
    let brace = &item_trait.brace_token;
    let header_end = brace.span.open().byte_range().end;
    let mut out = String::new();
    out.push_str(text[start..header_end].trim_end());
    for member in &item_trait.items {
        let Some(decl) = trait_member_decl(text, member) else {
            continue;
        };
        out.push('\n');
        out.push_str(&decl);
        out.push('\n');
    }
    out.push('}');
    out
}

/// Renders one trait member declaration with docs and without a body.
///
/// Default method bodies become `{ /* body omitted */ }` to preserve the
/// provided-method distinction. Non-function members use `item_slice`.
/// Returns `None` when a needed token range is unavailable.
pub(crate) fn trait_member_decl(text: &str, member: &syn::TraitItem) -> Option<String> {
    match member {
        syn::TraitItem::Fn(trait_fn) => {
            let full = range_of(trait_fn)?;
            let start = leading_docs_start(text, full.start);
            if let Some(block) = &trait_fn.default {
                let block_range = range_of(block)?;
                let signature = text[start..block_range.start].trim_end();
                Some(format!("{signature} {{ /* body omitted */ }}"))
            } else {
                Some(text[start..full.end].trim_end().to_string())
            }
        }
        _ => {
            let full = range_of(member)?;
            Some(item_slice(text, full))
        }
    }
}
