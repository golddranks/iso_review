//! Data model for the parsed crate.
//!
//! `Model` aggregates definitions, function review targets, module docs,
//! imports, warnings, and active file recursion state.
//! `Def` describes a declaration shown as referenced context;
//! `FunctionTarget` describes one function input. `CollectedRefs` is the
//! collector result copied into a `FunctionTarget`,
//! with `refs` becoming `ref_idents`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

/// Kind of a declaration tracked by the model.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DefKind {
    /// Free function.
    Function,
    /// Inherent, trait-impl, or trait method.
    Method,
    /// Struct definition.
    Struct,
    /// Enum definition.
    Enum,
    /// Union definition.
    Union,
    /// Type alias.
    TypeAlias,
    /// Trait definition.
    Trait,
    /// Constant item.
    Const,
    /// Static item.
    Static,
    /// Associated constant in an impl or trait.
    AssocConst,
    /// Associated type in an impl or trait.
    AssocType,
    /// Named or tuple field.
    Field,
    /// Enum variant.
    Variant,
}

impl DefKind {
    /// Returns the human-readable label used in generated Markdown.
    pub(crate) fn label(self) -> &'static str {
        match self {
            DefKind::Function => "function",
            DefKind::Method => "method",
            DefKind::Struct => "struct",
            DefKind::Enum => "enum",
            DefKind::Union => "union",
            DefKind::TypeAlias => "type alias",
            DefKind::Trait => "trait",
            DefKind::Const => "const",
            DefKind::Static => "static",
            DefKind::AssocConst => "associated const",
            DefKind::AssocType => "associated type",
            DefKind::Field => "field",
            DefKind::Variant => "variant",
        }
    }
}

/// One declaration available as referenced context.
pub(crate) struct Def {
    /// Unqualified item name.
    pub(crate) name: String,
    /// Declaration kind.
    pub(crate) kind: DefKind,
    /// Enclosing module path segments.
    pub(crate) module: Vec<String>,
    /// Module segments followed by item parts, e.g. module, type, method.
    pub(crate) path: Vec<String>,
    /// Source file path relative to the crate root.
    pub(crate) file: String,
    /// Docs and declaration text with function bodies removed.
    pub(crate) decl: String,
}

/// One function input and its collected reference sets.
pub(crate) struct FunctionTarget {
    /// Enclosing module path segments.
    pub(crate) module: Vec<String>,
    /// Item path segments below the module, e.g. `[Type, method]`.
    pub(crate) item_parts: Vec<String>,
    /// Source file path relative to the crate root.
    pub(crate) file: String,
    /// Docs, signature, and body of the target function.
    pub(crate) source: String,
    /// Local bindings, generic names, and caller-provided extra locals.
    pub(crate) locals: HashSet<String>,
    /// Referenced identifiers after local filtering, plus member/method names.
    pub(crate) ref_idents: BTreeSet<String>,
    /// Identifiers seen in non-member, non-method positions.
    pub(crate) plain_refs: BTreeSet<String>,
    /// Direct call target names from call expressions.
    pub(crate) call_refs: BTreeSet<String>,
    /// Field/accessor names used in member positions.
    pub(crate) member_refs: BTreeSet<String>,
    /// Method names used in method-call positions.
    pub(crate) method_refs: BTreeSet<String>,
}

/// Reference sets collected for one function.
pub(crate) struct CollectedRefs {
    /// Referenced identifiers after local filtering, plus member/method names.
    pub(crate) refs: BTreeSet<String>,
    /// Identifiers seen in non-member, non-method positions.
    pub(crate) plain_refs: BTreeSet<String>,
    /// Direct call target names from call expressions.
    pub(crate) call_refs: BTreeSet<String>,
    /// Bindings, generic names, and caller-provided extra locals.
    pub(crate) locals: HashSet<String>,
    /// Identifiers used as fields or variants.
    pub(crate) member_refs: BTreeSet<String>,
    /// Identifiers used as method-call names.
    pub(crate) method_refs: BTreeSet<String>,
}

/// Parsed crate model used to generate inputs and resolve references.
pub(crate) struct Model {
    /// Root directory of the parsed crate.
    pub(crate) crate_dir: PathBuf,
    /// All collected declarations.
    pub(crate) defs: Vec<Def>,
    /// Unqualified name to definition indices; duplicates keep all indices in
    /// insertion order.
    pub(crate) defs_by_name: HashMap<String, Vec<usize>>,
    /// All function review targets.
    pub(crate) targets: Vec<FunctionTarget>,
    /// Documentation keyed by module path segments.
    pub(crate) module_docs: HashMap<Vec<String>, String>,
    /// Names imported in each module, keyed by module path segments.
    pub(crate) module_imports: HashMap<Vec<String>, HashSet<String>>,
    /// Declared module visibility keyed by module path segments.
    pub(crate) module_visibility: HashMap<Vec<String>, String>,
    /// True when the crate root is `src/main.rs`.
    pub(crate) is_binary: bool,
    /// Files currently being loaded, used to break module cycles.
    pub(crate) active_files: HashSet<PathBuf>,
    /// Non-fatal module loading warnings collected during parsing.
    pub(crate) warnings: Vec<String>,
}
