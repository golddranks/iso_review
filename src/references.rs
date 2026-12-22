//! Identifier collection, naming, and reference resolution.
//!
//! Collects identifiers from function signatures and bodies, tracks plain,
//! call, member, and method uses separately, and maps names to defs in the
//! crate model with a small module-aware scoring heuristic. General naming,
//! attribute, and path helpers live here because collection and resolution
//! depend on them across the pipeline. `missing_called_functions` checks that
//! same-crate functions used in a target function are present in its resolved
//! references. Crate-visible entry points include `collect_refs`,
//! `drop_own_name`, `generic_names`, `ident_string`, `impl_type_name`,
//! `has_test_attr`, `module_path_attr`, `collect_use_names`, `path_of`,
//! `full_display`, `resolve_references`, and `missing_called_functions`.

use crate::model::{CollectedRefs, DefKind, FunctionTarget, Model};
use proc_macro2::TokenTree;
use quote::ToTokens;
use std::collections::{BTreeSet, HashSet};
use syn::Ident;
use syn::visit::{self, Visit};

/// Visitor that records identifiers, locals, members, and method calls.
#[derive(Default)]
struct RefCollector {
    /// All non-special identifier names seen in the visited syntax.
    refs: BTreeSet<String>,
    /// Names seen in non-member, non-method positions.
    plain_refs: BTreeSet<String>,
    /// Direct callee names from call expressions.
    call_refs: BTreeSet<String>,
    /// Names introduced as bindings or generic parameters.
    locals: HashSet<String>,
    /// Field/accessor names from member accesses and field patterns.
    member_refs: BTreeSet<String>,
    /// Method names from method-call expressions.
    method_refs: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for RefCollector {
    /// Records a plain identifier in `refs` and `plain_refs`.
    fn visit_ident(&mut self, ident: &'ast Ident) {
        let name = ident_string(ident);
        if matches!(name.as_str(), "self" | "super" | "crate" | "Self" | "_") {
            return;
        }
        self.plain_refs.insert(name.clone());
        self.refs.insert(name);
    }

    /// Records a pattern binding as a local name.
    fn visit_pat_ident(&mut self, pat: &'ast syn::PatIdent) {
        self.locals.insert(ident_string(&pat.ident));
        visit::visit_pat_ident(self, pat);
    }

    /// Records a named member without treating it as a plain identifier.
    fn visit_member(&mut self, member: &'ast syn::Member) {
        if let syn::Member::Named(ident) = member {
            let name = ident_string(ident);
            self.member_refs.insert(name.clone());
            self.refs.insert(name);
        }
    }

    /// Records a method-call name and visits receiver, generics, and args.
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = ident_string(&call.method);
        self.method_refs.insert(name.clone());
        self.refs.insert(name);
        visit::visit_expr(self, &call.receiver);
        if let Some(turbofish) = &call.turbofish {
            visit::visit_angle_bracketed_generic_arguments(self, turbofish);
        }
        for arg in &call.args {
            visit::visit_expr(self, arg);
        }
    }

    /// Records the final callee segment from a call expression.
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = &*call.func
            && let Some(segment) = path.path.segments.last()
        {
            let name = ident_string(&segment.ident);
            if !matches!(name.as_str(), "self" | "super" | "crate" | "Self" | "_") {
                self.call_refs.insert(name.clone());
                self.refs.insert(name);
            }
        }
        visit::visit_expr_call(self, call);
    }

    /// Scans macro token streams for plain identifiers, then visits children.
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        collect_ref_tokens(&mac.tokens, &mut self.refs, &mut self.plain_refs);
        visit::visit_macro(self, mac);
    }

    /// Ignores attributes so attribute contents do not add references.
    fn visit_attribute(&mut self, _attr: &'ast syn::Attribute) {}
}

/// Inserts identifiers from a macro token stream into `refs` and `plain`.
///
/// Recurses into token groups and skips identifiers immediately before or after
/// `.` so method and member names in macro calls are handled separately by the
/// member/method collectors.
fn collect_ref_tokens(
    tokens: &proc_macro2::TokenStream,
    refs: &mut BTreeSet<String>,
    plain: &mut BTreeSet<String>,
) {
    let mut iter = tokens.clone().into_iter().peekable();
    let mut previous_was_dot = false;
    while let Some(token) = iter.next() {
        let is_dot = matches!(&token, TokenTree::Punct(punct) if punct.as_char() == '.');
        if let TokenTree::Group(group) = &token {
            collect_ref_tokens(&group.stream(), refs, plain);
        } else if let TokenTree::Ident(ident) = &token {
            let next_is_dot = matches!(
                iter.peek(),
                Some(TokenTree::Punct(punct)) if punct.as_char() == '.'
            );
            if !previous_was_dot && !next_is_dot {
                let name = ident_string(ident);
                if !matches!(name.as_str(), "self" | "super" | "crate" | "Self" | "_") {
                    plain.insert(name.clone());
                    refs.insert(name);
                }
            }
        }
        previous_was_dot = is_dot;
    }
}

/// Collects references from a signature and optional body.
///
/// Generic parameters and `extra_locals` are treated as locals.
/// Locals are removed from `refs`, then member and method names are reinserted
/// so they remain available to reference resolution.
pub(crate) fn collect_refs(
    sig: &syn::Signature,
    block: Option<&syn::Block>,
    generics: &syn::Generics,
    extra_locals: &HashSet<String>,
) -> CollectedRefs {
    let mut collector = RefCollector::default();
    collector.visit_signature(sig);
    if let Some(block) = block {
        collector.visit_block(block);
    }
    for name in generic_names(generics) {
        collector.locals.insert(name);
    }
    for name in extra_locals {
        collector.locals.insert(name.clone());
    }
    let locals = collector.locals;
    let mut refs = collector.refs;
    refs.retain(|name| !locals.contains(name));
    let mut plain_refs = collector.plain_refs;
    plain_refs.retain(|name| !locals.contains(name));
    let mut call_refs = collector.call_refs;
    call_refs.retain(|name| !locals.contains(name));
    for name in collector
        .member_refs
        .iter()
        .chain(collector.method_refs.iter())
    {
        refs.insert(name.clone());
    }
    CollectedRefs {
        refs,
        plain_refs,
        call_refs,
        locals,
        member_refs: collector.member_refs,
        method_refs: collector.method_refs,
    }
}

/// Removes an item's own name unless it is used as a member or method.
pub(crate) fn drop_own_name(refs: &mut CollectedRefs, name: &str) {
    if refs.member_refs.contains(name) || refs.method_refs.contains(name) {
        return;
    }
    refs.refs.remove(name);
    refs.plain_refs.remove(name);
    refs.call_refs.remove(name);
}

/// Returns type and const generic parameter names from `generics`.
///
/// Lifetime parameters are skipped. Names are converted by `ident_string`.
pub(crate) fn generic_names(generics: &syn::Generics) -> HashSet<String> {
    let mut names = HashSet::new();
    for param in &generics.params {
        match param {
            syn::GenericParam::Type(param) => {
                names.insert(ident_string(&param.ident));
            }
            syn::GenericParam::Const(param) => {
                names.insert(ident_string(&param.ident));
            }
            syn::GenericParam::Lifetime(_) => {}
        }
    }
    names
}

/// Returns the textual identifier with a leading `r#` removed.
pub(crate) fn ident_string(ident: &Ident) -> String {
    let text = ident.to_string();
    match text.strip_prefix("r#") {
        Some(stripped) => stripped.to_string(),
        None => text,
    }
}

/// Returns true when an attribute path ends in `test`.
pub(crate) fn has_test_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|seg| ident_string(&seg.ident) == "test")
    })
}

/// Returns true when `attrs` contain a `#[cfg(...)]` including `test`.
pub(crate) fn has_cfg_test_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let syn::Meta::List(list) = &attr.meta else {
            return false;
        };
        cfg_tokens_has_test(list.tokens.clone())
    })
}

/// Checks a `cfg` token stream for a `test` predicate, ignoring `not(...)`.
fn cfg_tokens_has_test(tokens: proc_macro2::TokenStream) -> bool {
    let mut iter = tokens.into_iter().peekable();
    while let Some(token) = iter.next() {
        match token {
            TokenTree::Ident(ident) if ident_string(&ident) == "test" => return true,
            TokenTree::Ident(ident) if ident_string(&ident) == "not" => {
                if matches!(iter.peek(), Some(TokenTree::Group(_))) {
                    iter.next();
                }
            }
            TokenTree::Group(group) if cfg_tokens_has_test(group.stream()) => return true,
            _ => {}
        }
    }
    false
}

/// Returns the string value of the first `#[path = "..."]` attribute.
pub(crate) fn module_path_attr(attrs: &[syn::Attribute]) -> Option<String> {
    for attr in attrs {
        if !attr.path().is_ident("path") {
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
        return Some(lit.value());
    }
    None
}

/// Adds names brought into scope by a `use` tree into `out`.
///
/// Paths ignore most segments; `use path::{self}` resolves to the final
/// segment. Globs add nothing; renames insert the alias.
pub(crate) fn collect_use_names(tree: &syn::UseTree, out: &mut HashSet<String>) {
    collect_use_names_with_prefix(tree, None, out);
}

/// Recursively collects `use` names while tracking the preceding path segment.
fn collect_use_names_with_prefix(
    tree: &syn::UseTree,
    prefix: Option<&syn::Ident>,
    out: &mut HashSet<String>,
) {
    match tree {
        syn::UseTree::Path(path) => {
            collect_use_names_with_prefix(&path.tree, Some(&path.ident), out);
        }
        syn::UseTree::Name(name) => {
            let ident = if ident_string(&name.ident) == "self" {
                prefix.unwrap_or(&name.ident)
            } else {
                &name.ident
            };
            out.insert(ident_string(ident));
        }
        syn::UseTree::Rename(rename) => {
            out.insert(ident_string(&rename.rename));
        }
        syn::UseTree::Glob(_) => {}
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_use_names_with_prefix(item, prefix, out);
            }
        }
    }
}

/// Derives a simple type name for an `impl` receiver type.
///
/// Uses the final path segment when present; otherwise strips non-name
/// characters from the token text.
pub(crate) fn impl_type_name(ty: &syn::Type) -> String {
    if let syn::Type::Path(path) = ty
        && let Some(segment) = path.path.segments.last()
    {
        return ident_string(&segment.ident);
    }
    ty.to_token_stream()
        .to_string()
        .chars()
        .filter(|ch| ch.is_alphanumeric() || *ch == '_')
        .collect()
}

/// Joins a module path and item parts into one path vector.
pub(crate) fn path_of(module: &[String], parts: &[String]) -> Vec<String> {
    let mut path = module.to_vec();
    path.extend(parts.iter().cloned());
    path
}

/// Formats a path vector as `crate::...`.
///
/// Segments are appended verbatim; an empty final segment yields `::` suffix.
pub(crate) fn full_display(path: &[String]) -> String {
    let mut out = String::from("crate");
    for segment in path {
        out.push_str("::");
        out.push_str(segment);
    }
    out
}

/// Returns true when `prefix` is an element-wise prefix of `module`.
fn is_module_prefix(prefix: &[String], module: &[String]) -> bool {
    prefix.len() <= module.len() && module[..prefix.len()] == *prefix
}

/// Resolves identifiers in `target` to definition indices in `model`.
///
/// Scores candidates from lowest to highest priority:
/// `0` for an associated item whose parent matches a referenced identifier or
/// the target parent, `1` for a module-prefix match, `2` for an imported name,
/// and `3` otherwise. Returns all candidate indices tied for the lowest score,
/// sorted and deduplicated.
pub(crate) fn resolve_references(model: &Model, target: &FunctionTarget) -> Vec<usize> {
    let own_path = path_of(&target.module, &target.item_parts);
    let own_parent = if target.item_parts.len() >= 2 {
        target.item_parts.first().map(String::as_str)
    } else {
        None
    };
    let mut imported = HashSet::new();
    for len in 0..=target.module.len() {
        if let Some(names) = model.module_imports.get(&target.module[..len]) {
            imported.extend(names.iter().cloned());
        }
    }

    let mut chosen = BTreeSet::new();
    for ident in &target.ref_idents {
        let is_plain = target.plain_refs.contains(ident);
        let is_call = target.call_refs.contains(ident);
        let is_member = target.member_refs.contains(ident);
        let is_method = target.method_refs.contains(ident);
        if target.locals.contains(ident) && !is_member && !is_method {
            continue;
        }
        let Some(candidates) = model.defs_by_name.get(ident) else {
            continue;
        };
        let base: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| {
                let def = &model.defs[index];
                let is_own_path =
                    def.path == own_path && matches!(def.kind, DefKind::Function | DefKind::Method);
                !is_own_path
            })
            .collect();
        let mut handled = false;
        if is_plain || is_call {
            handled = true;
            let mut pool = base.clone();
            pool.retain(|&index| model.defs[index].kind != DefKind::Field);
            add_best_matches(
                model,
                target,
                own_parent,
                &imported,
                ident,
                pool,
                &mut chosen,
            );
        }
        if is_member {
            handled = true;
            let mut pool = base.clone();
            pool.retain(|&index| {
                matches!(model.defs[index].kind, DefKind::Field | DefKind::Variant)
            });
            add_best_matches(
                model,
                target,
                own_parent,
                &imported,
                ident,
                pool,
                &mut chosen,
            );
        }
        if is_method {
            handled = true;
            let mut pool = base.clone();
            pool.retain(|&index| model.defs[index].kind == DefKind::Method);
            add_best_matches(
                model,
                target,
                own_parent,
                &imported,
                ident,
                pool,
                &mut chosen,
            );
        }
        if !handled {
            add_best_matches(
                model,
                target,
                own_parent,
                &imported,
                ident,
                base,
                &mut chosen,
            );
        }
    }
    chosen.into_iter().collect()
}

/// Returns function and method names used by `target` that are absent from its
/// resolved references.
///
/// Only same-crate function and method declarations count;
/// the target function itself is excluded. Used to verify that every called or
/// referenced same-crate function appears under referenced items.
pub(crate) fn missing_called_functions(model: &Model, target: &FunctionTarget) -> Vec<String> {
    let refs = resolve_references(model, target);
    let resolved: HashSet<&str> = refs
        .iter()
        .filter(|&&index| matches!(model.defs[index].kind, DefKind::Function | DefKind::Method))
        .map(|&index| model.defs[index].name.as_str())
        .collect();
    let own_path = path_of(&target.module, &target.item_parts);
    let names = target
        .plain_refs
        .iter()
        .chain(target.call_refs.iter())
        .chain(target.method_refs.iter());
    let mut missing = BTreeSet::new();
    for name in names {
        if resolved.contains(name.as_str()) {
            continue;
        }
        let has_candidates = model.defs_by_name.get(name).is_some_and(|candidates| {
            candidates.iter().any(|&index| {
                let def = &model.defs[index];
                matches!(def.kind, DefKind::Function | DefKind::Method) && def.path != own_path
            })
        });
        if has_candidates {
            missing.insert(name.clone());
        }
    }
    missing.into_iter().collect()
}

/// Adds all lowest-scoring candidates from `pool` to `chosen`.
#[allow(clippy::too_many_arguments)]
fn add_best_matches(
    model: &Model,
    target: &FunctionTarget,
    own_parent: Option<&str>,
    imported: &HashSet<String>,
    ident: &str,
    pool: Vec<usize>,
    chosen: &mut BTreeSet<usize>,
) {
    let mut scored: Vec<(u8, usize)> = Vec::new();
    for index in pool {
        let def = &model.defs[index];
        let mut score = 3u8;
        if is_module_prefix(&def.module, &target.module) {
            score = 1;
        }
        if imported.contains(ident) {
            score = score.min(2);
        }
        let associated = matches!(
            def.kind,
            DefKind::Method
                | DefKind::AssocConst
                | DefKind::AssocType
                | DefKind::Field
                | DefKind::Variant
        );
        if associated && def.path.len() >= 2 {
            let parent = &def.path[def.path.len() - 2];
            let parent_matches =
                target.ref_idents.contains(parent) || own_parent == Some(parent.as_str());
            if parent_matches {
                score = 0;
            }
        }
        scored.push((score, index));
    }
    if let Some(best) = scored.iter().map(|(score, _)| *score).min() {
        for (score, index) in scored {
            if score == best {
                chosen.insert(index);
            }
        }
    }
}
