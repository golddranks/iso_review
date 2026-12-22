//! Builds a `Model` by walking parsed Rust modules and items.
//!
//! `Model::load` starts at `src/lib.rs` or `src/main.rs`,
//! recursively follows inline and file modules (including `#[path]`),
//! records docs, definitions, module visibility, and function review targets,
//! and skips test functions and `#[cfg(test)]` items.
//! `use` items add bound leaf names (including aliases) to the `module_imports`
//! map keyed by the enclosing module; they are not stored as definitions in the
//! crate model.
//!
//! Methods fall into three roles: loading (`load`, `load_file`, `rel_path`),
//! walking (`walk_items`, `handle_mod`, and item handlers),
//! and recording (`add_def`, `add_def_from_node`, `add_target`, `add_fields`).

use crate::Result;
use crate::model::{CollectedRefs, Def, DefKind, FunctionTarget, Model};
use crate::references::{
    collect_refs, collect_use_names, drop_own_name, generic_names, has_cfg_test_attr,
    has_test_attr, ident_string, impl_type_name, module_path_attr, path_of,
};
use crate::source::{
    docs_from_attrs, fn_decl, item_slice, range_of, trait_decl, trait_member_decl,
};
use quote::ToTokens;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Returns true when an item is gated by `#[cfg(test)]`.
fn item_has_cfg_test(item: &syn::Item) -> bool {
    let attrs = match item {
        syn::Item::Const(item) => &item.attrs,
        syn::Item::Enum(item) => &item.attrs,
        syn::Item::Fn(item) => &item.attrs,
        syn::Item::Impl(item) => &item.attrs,
        syn::Item::Mod(item) => &item.attrs,
        syn::Item::Static(item) => &item.attrs,
        syn::Item::Struct(item) => &item.attrs,
        syn::Item::Trait(item) => &item.attrs,
        syn::Item::Type(item) => &item.attrs,
        syn::Item::Union(item) => &item.attrs,
        syn::Item::Use(item) => &item.attrs,
        _ => return false,
    };
    has_cfg_test_attr(attrs)
}

/// Formats a module visibility as `pub`, `pub(crate)`, or `private`.
fn visibility_label(vis: &syn::Visibility) -> String {
    match vis {
        syn::Visibility::Public(_) => "pub".to_string(),
        syn::Visibility::Restricted(restricted) => {
            let path = restricted
                .path
                .to_token_stream()
                .to_string()
                .replace(' ', "");
            if restricted.in_token.is_some() {
                format!("pub(in {path})")
            } else {
                format!("pub({path})")
            }
        }
        syn::Visibility::Inherited => "private".to_string(),
    }
}

impl Model {
    /// Loads a crate rooted at `crate_dir`.
    ///
    /// Uses `src/lib.rs` when present, otherwise `src/main.rs`,
    /// and returns an error when neither entry file exists.
    pub(crate) fn load(crate_dir: PathBuf) -> Result<Self> {
        let src = crate_dir.join("src");
        let root = if src.join("lib.rs").exists() {
            src.join("lib.rs")
        } else if src.join("main.rs").exists() {
            src.join("main.rs")
        } else {
            return Err(format!(
                "{}: expected src/lib.rs or src/main.rs",
                crate_dir.display()
            )
            .into());
        };
        let is_binary = root.ends_with("main.rs");
        let mut model = Model {
            crate_dir,
            defs: Vec::new(),
            defs_by_name: HashMap::new(),
            targets: Vec::new(),
            module_docs: HashMap::new(),
            module_imports: HashMap::new(),
            module_visibility: HashMap::new(),
            is_binary,
            active_files: HashSet::new(),
            warnings: Vec::new(),
        };
        model.load_file(&root, Vec::new(), src)?;
        Ok(model)
    }

    /// Formats `path` relative to `crate_dir` with forward slashes.
    ///
    /// Paths outside the crate are kept after lossy UTF-8 conversion,
    /// with backslashes also normalized to `/`.
    fn rel_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.crate_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// Appends `def` and registers its index under its name.
    ///
    /// Duplicate names accumulate multiple indices in insertion order.
    fn add_def(&mut self, def: Def) {
        let index = self.defs.len();
        self.defs_by_name
            .entry(def.name.clone())
            .or_default()
            .push(index);
        self.defs.push(def);
    }

    /// Records a definition sourced from one AST node.
    ///
    /// Uses the last element of `parts` as the name and stores docs plus the
    /// node's full source slice (non-function items such as types, fields,
    /// variants, consts, and statics). `text` must be the source for `node`;
    /// nodes without a usable range are silently skipped.
    fn add_def_from_node<T: ToTokens>(
        &mut self,
        module: &[String],
        parts: Vec<String>,
        kind: DefKind,
        text: &str,
        rel: &str,
        node: &T,
    ) {
        let Some(full) = range_of(node) else {
            return;
        };
        let name = parts.last().cloned().unwrap_or_default();
        self.add_def(Def {
            name,
            kind,
            module: module.to_vec(),
            path: path_of(module, &parts),
            file: rel.to_string(),
            decl: item_slice(text, full),
        });
    }

    /// Appends a function review target to the model.
    ///
    /// `full` is the item's byte range in `text`; `parts` is the item path
    /// below `module`.
    fn add_target(
        &mut self,
        module: &[String],
        parts: Vec<String>,
        text: &str,
        rel: &str,
        full: Range<usize>,
        refs: CollectedRefs,
    ) {
        self.targets.push(FunctionTarget {
            module: module.to_vec(),
            item_parts: parts,
            file: rel.to_string(),
            source: item_slice(text, full),
            locals: refs.locals,
            ref_idents: refs.refs,
            plain_refs: refs.plain_refs,
            call_refs: refs.call_refs,
            member_refs: refs.member_refs,
            method_refs: refs.method_refs,
        });
    }

    /// Parses one source file and walks its items.
    ///
    /// `source_dir` is the directory used to resolve child modules.
    /// `active_files` prevents recursive file cycles using raw path equality.
    /// A failed load removes the active marker before returning the error,
    /// but earlier model mutations are not rolled back.
    fn load_file(
        &mut self,
        file_path: &Path,
        module: Vec<String>,
        source_dir: PathBuf,
    ) -> Result<()> {
        if !self.active_files.insert(file_path.to_path_buf()) {
            return Ok(());
        }
        let result: Result<()> = (|| {
            let text = fs::read_to_string(file_path)
                .map_err(|e| format!("{}: {e}", file_path.display()))?;
            let file =
                syn::parse_file(&text).map_err(|e| format!("{}: {e}", file_path.display()))?;
            let rel = self.rel_path(file_path);
            let docs = docs_from_attrs(&file.attrs, true);
            self.walk_items(&file.items, &module, &source_dir, &text, &rel)?;
            self.module_docs.insert(module, docs);
            Ok(())
        })();
        self.active_files.remove(file_path);
        result
    }

    /// Dispatches each parsed item into the model.
    ///
    /// `text` and `rel` describe the source file; `source_dir` locates child
    /// module files. Handles modules, `use` imports, functions,
    /// structs and fields, enums with variants and fields, unions,
    /// type aliases, traits, consts, statics, and impl blocks.
    /// Other item kinds such as macros and foreign blocks are ignored.
    ///
    /// `use` items add bound names to `module_imports[module]`;
    /// they do not create definitions.
    fn walk_items(
        &mut self,
        items: &[syn::Item],
        module: &[String],
        source_dir: &Path,
        text: &str,
        rel: &str,
    ) -> Result<()> {
        for item in items {
            if item_has_cfg_test(item) {
                continue;
            }
            match item {
                syn::Item::Mod(item_mod) => {
                    self.handle_mod(item_mod, module, source_dir, text, rel)?;
                }
                syn::Item::Use(item_use) => {
                    let set = self.module_imports.entry(module.to_vec()).or_default();
                    collect_use_names(&item_use.tree, set);
                }
                syn::Item::Fn(item_fn) => {
                    self.handle_item_fn(item_fn, module, text, rel);
                }
                syn::Item::Struct(item_struct) => {
                    let name = ident_string(&item_struct.ident);
                    self.add_def_from_node(
                        module,
                        vec![name.clone()],
                        DefKind::Struct,
                        text,
                        rel,
                        item_struct,
                    );
                    self.add_fields(module, &[name], &item_struct.fields, text, rel);
                }
                syn::Item::Enum(item_enum) => {
                    let name = ident_string(&item_enum.ident);
                    self.add_def_from_node(
                        module,
                        vec![name.clone()],
                        DefKind::Enum,
                        text,
                        rel,
                        item_enum,
                    );
                    for variant in &item_enum.variants {
                        let variant_name = ident_string(&variant.ident);
                        let parts = vec![name.clone(), variant_name.clone()];
                        self.add_def_from_node(
                            module,
                            parts.clone(),
                            DefKind::Variant,
                            text,
                            rel,
                            variant,
                        );
                        self.add_fields(module, &parts, &variant.fields, text, rel);
                    }
                }
                syn::Item::Union(item_union) => {
                    let name = ident_string(&item_union.ident);
                    self.add_def_from_node(
                        module,
                        vec![name.clone()],
                        DefKind::Union,
                        text,
                        rel,
                        item_union,
                    );
                    self.add_fields(
                        module,
                        &[name],
                        &syn::Fields::Named(item_union.fields.clone()),
                        text,
                        rel,
                    );
                }
                syn::Item::Type(item_type) => {
                    let name = ident_string(&item_type.ident);
                    self.add_def_from_node(
                        module,
                        vec![name],
                        DefKind::TypeAlias,
                        text,
                        rel,
                        item_type,
                    );
                }
                syn::Item::Trait(item_trait) => {
                    self.handle_trait(item_trait, module, text, rel);
                }
                syn::Item::Const(item_const) => {
                    let name = ident_string(&item_const.ident);
                    self.add_def_from_node(
                        module,
                        vec![name],
                        DefKind::Const,
                        text,
                        rel,
                        item_const,
                    );
                }
                syn::Item::Static(item_static) => {
                    let name = ident_string(&item_static.ident);
                    self.add_def_from_node(
                        module,
                        vec![name],
                        DefKind::Static,
                        text,
                        rel,
                        item_static,
                    );
                }
                syn::Item::Impl(item_impl) => {
                    self.handle_impl(item_impl, module, text, rel);
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Records named and tuple fields from `fields`.
    ///
    /// Named fields use their identifier; tuple fields use their index.
    /// Unit fields add nothing.
    fn add_fields(
        &mut self,
        module: &[String],
        parent_parts: &[String],
        fields: &syn::Fields,
        text: &str,
        rel: &str,
    ) {
        match fields {
            syn::Fields::Named(named) => {
                for field in &named.named {
                    let Some(ident) = &field.ident else {
                        continue;
                    };
                    let mut parts = parent_parts.to_vec();
                    parts.push(ident_string(ident));
                    self.add_def_from_node(module, parts, DefKind::Field, text, rel, field);
                }
            }
            syn::Fields::Unnamed(unnamed) => {
                for (index, field) in unnamed.unnamed.iter().enumerate() {
                    let mut parts = parent_parts.to_vec();
                    parts.push(index.to_string());
                    self.add_def_from_node(module, parts, DefKind::Field, text, rel, field);
                }
            }
            syn::Fields::Unit => {}
        }
    }

    /// Handles a module declaration, inline or file-backed.
    ///
    /// Inline modules walk their content under `source_dir/<name>` (or the
    /// `#[path]` directory); external modules resolve through `#[path]`,
    /// `<name>.rs`, or `<name>/mod.rs`.
    fn handle_mod(
        &mut self,
        item_mod: &syn::ItemMod,
        module: &[String],
        source_dir: &Path,
        text: &str,
        rel: &str,
    ) -> Result<()> {
        let name = ident_string(&item_mod.ident);
        let mut mod_path = module.to_vec();
        mod_path.push(name.clone());
        self.module_visibility
            .insert(mod_path.clone(), visibility_label(&item_mod.vis));

        let path_attr = module_path_attr(&item_mod.attrs);
        if let Some((_, mod_items)) = &item_mod.content {
            let docs = docs_from_attrs(&item_mod.attrs, true);
            let child_dir = match path_attr {
                Some(rel_file) => source_dir.join(rel_file),
                None => source_dir.join(&name),
            };
            self.walk_items(mod_items, &mod_path, &child_dir, text, rel)?;
            self.module_docs.insert(mod_path, docs);
            return Ok(());
        }

        let (file, child_dir) = if let Some(rel_file) = path_attr {
            let file = source_dir.join(rel_file);
            if !file.exists() {
                self.warnings
                    .push(format!("module `{name}` not found at {}", file.display()));
                return Ok(());
            }
            let child_dir = file
                .parent()
                .map(|parent| parent.join(&name))
                .unwrap_or_else(|| source_dir.join(&name));
            (file, child_dir)
        } else {
            let flat = source_dir.join(format!("{name}.rs"));
            let nested = source_dir.join(&name).join("mod.rs");
            if flat.exists() {
                (flat, source_dir.join(&name))
            } else if nested.exists() {
                (nested, source_dir.join(&name))
            } else {
                self.warnings.push(format!(
                    "module `{name}` not found under {}",
                    source_dir.display()
                ));
                return Ok(());
            }
        };
        self.load_file(&file, mod_path, child_dir)
    }

    /// Records a free function and its review target.
    ///
    /// Test-attributed functions and nodes without usable ranges are skipped.
    /// The function name is dropped from its own references unless it is also
    /// used as a member or method.
    fn handle_item_fn(&mut self, item_fn: &syn::ItemFn, module: &[String], text: &str, rel: &str) {
        if has_test_attr(&item_fn.attrs) {
            return;
        }
        let name = ident_string(&item_fn.sig.ident);
        let Some(full) = range_of(item_fn) else {
            return;
        };
        let Some(block) = range_of(&item_fn.block) else {
            return;
        };
        let decl = fn_decl(text, full.clone(), block);
        self.add_def(Def {
            name: name.clone(),
            kind: DefKind::Function,
            module: module.to_vec(),
            path: path_of(module, std::slice::from_ref(&name)),
            file: rel.to_string(),
            decl,
        });
        let empty = HashSet::new();
        let mut refs = collect_refs(
            &item_fn.sig,
            Some(&item_fn.block),
            &item_fn.sig.generics,
            &empty,
        );
        drop_own_name(&mut refs, &name);
        self.add_target(module, vec![name], text, rel, full, refs);
    }

    /// Handles an `impl` block's methods, consts, and types.
    ///
    /// Methods are recorded as review targets; consts and types are recorded as
    /// defs. Associated items are qualified by the receiver type name,
    /// and the trait path of trait impls is not included in those paths.
    /// Other impl item kinds are ignored.
    fn handle_impl(&mut self, item_impl: &syn::ItemImpl, module: &[String], text: &str, rel: &str) {
        let type_name = impl_type_name(&item_impl.self_ty);
        let extra_locals = generic_names(&item_impl.generics);
        for impl_item in &item_impl.items {
            match impl_item {
                syn::ImplItem::Fn(method) => {
                    self.handle_impl_fn(method, &type_name, module, text, rel, &extra_locals);
                }
                syn::ImplItem::Const(assoc_const) => {
                    let name = ident_string(&assoc_const.ident);
                    self.add_def_from_node(
                        module,
                        vec![type_name.clone(), name],
                        DefKind::AssocConst,
                        text,
                        rel,
                        impl_item,
                    );
                }
                syn::ImplItem::Type(assoc_type) => {
                    let name = ident_string(&assoc_type.ident);
                    self.add_def_from_node(
                        module,
                        vec![type_name.clone(), name],
                        DefKind::AssocType,
                        text,
                        rel,
                        impl_item,
                    );
                }
                _ => {}
            }
        }
    }

    /// Records one impl method and its review target.
    ///
    /// `extra_locals` carries impl generic parameter names so they are treated
    /// as locals. Test methods and range-less nodes are skipped.
    fn handle_impl_fn(
        &mut self,
        method: &syn::ImplItemFn,
        type_name: &str,
        module: &[String],
        text: &str,
        rel: &str,
        extra_locals: &HashSet<String>,
    ) {
        if has_test_attr(&method.attrs) {
            return;
        }
        let name = ident_string(&method.sig.ident);
        let Some(full) = range_of(method) else {
            return;
        };
        let Some(block) = range_of(&method.block) else {
            return;
        };
        let parts = vec![type_name.to_string(), name];
        let decl = fn_decl(text, full.clone(), block);
        self.add_def(Def {
            name: parts[1].clone(),
            kind: DefKind::Method,
            module: module.to_vec(),
            path: path_of(module, &parts),
            file: rel.to_string(),
            decl,
        });
        let mut refs = collect_refs(
            &method.sig,
            Some(&method.block),
            &method.sig.generics,
            extra_locals,
        );
        drop_own_name(&mut refs, &parts[1]);
        self.add_target(module, parts, text, rel, full, refs);
    }

    /// Records a trait, its members, and targets for default methods.
    ///
    /// Unlike `handle_impl`, this records the trait itself as a def and creates
    /// targets only for methods with default bodies;
    /// required methods get declarations but no target.
    /// Trait generics are passed as extra locals when collecting references.
    /// Test methods and members without declaration text are skipped.
    fn handle_trait(
        &mut self,
        item_trait: &syn::ItemTrait,
        module: &[String],
        text: &str,
        rel: &str,
    ) {
        let trait_name = ident_string(&item_trait.ident);
        let Some(full) = range_of(item_trait) else {
            return;
        };
        let decl = trait_decl(text, item_trait, full.start);
        self.add_def(Def {
            name: trait_name.clone(),
            kind: DefKind::Trait,
            module: module.to_vec(),
            path: path_of(module, std::slice::from_ref(&trait_name)),
            file: rel.to_string(),
            decl,
        });

        let extra_locals = generic_names(&item_trait.generics);
        for member in &item_trait.items {
            match member {
                syn::TraitItem::Fn(trait_fn) => {
                    if has_test_attr(&trait_fn.attrs) {
                        continue;
                    }
                    let name = ident_string(&trait_fn.sig.ident);
                    let Some(member_decl) = trait_member_decl(text, member) else {
                        continue;
                    };
                    let parts = vec![trait_name.clone(), name];
                    self.add_def(Def {
                        name: parts[1].clone(),
                        kind: DefKind::Method,
                        module: module.to_vec(),
                        path: path_of(module, &parts),
                        file: rel.to_string(),
                        decl: member_decl,
                    });
                    if let Some(block) = &trait_fn.default {
                        let Some(fn_full) = range_of(trait_fn) else {
                            continue;
                        };
                        let mut refs = collect_refs(
                            &trait_fn.sig,
                            Some(block),
                            &trait_fn.sig.generics,
                            &extra_locals,
                        );
                        if let Some(own_name) = parts.last() {
                            drop_own_name(&mut refs, own_name);
                        }
                        self.add_target(module, parts, text, rel, fn_full, refs);
                    }
                }
                syn::TraitItem::Const(assoc_const) => {
                    let name = ident_string(&assoc_const.ident);
                    self.add_def_from_node(
                        module,
                        vec![trait_name.clone(), name],
                        DefKind::AssocConst,
                        text,
                        rel,
                        member,
                    );
                }
                syn::TraitItem::Type(assoc_type) => {
                    let name = ident_string(&assoc_type.ident);
                    self.add_def_from_node(
                        module,
                        vec![trait_name.clone(), name],
                        DefKind::AssocType,
                        text,
                        rel,
                        member,
                    );
                }
                _ => {}
            }
        }
    }
}
