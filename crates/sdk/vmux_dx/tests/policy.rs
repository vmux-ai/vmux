#![deny(warnings)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;

use syn::ext::IdentExt;
use syn::{File, Item, Path as SynPath};
use tempfile::TempDir;

#[path = "policy/body_shape.rs"]
mod body_shape;
#[path = "../src/compiler_inputs.rs"]
mod compiler_inputs;
#[path = "policy/declarations.rs"]
mod declarations;
#[path = "policy/fixture_support.rs"]
mod fixture_support;
#[path = "policy/inventory.rs"]
mod inventory;
#[path = "policy/resolution.rs"]
mod resolution;
#[path = "policy/tests_compiler_inputs_boundaries.rs"]
mod tests_compiler_inputs_boundaries;
#[path = "policy/tests_fixtures_compiler_inputs.rs"]
mod tests_fixtures_compiler_inputs;
#[path = "policy/tests_shape_and_policy.rs"]
mod tests_shape_and_policy;
#[path = "policy/usage.rs"]
mod usage;

struct CompilerInputFixture(TempDir);

struct Workspace(PathBuf);

struct Repository(TempDir);

#[derive(Clone)]
struct BodyShape {
    key: String,
    name: String,
    fingerprint: String,
    lines: usize,
    production: bool,
    composition: bool,
}

#[derive(Default)]
struct Footprint {
    lines: BTreeSet<usize>,
    test_spans: Vec<((usize, usize), (usize, usize))>,
    closure: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Struct,
    Enum,
    Alias,
    Trait,
    Impl,
    Function,
    Static,
    Const,
    Macro,
}

#[derive(Clone)]
struct Declaration {
    syntax: Option<Item>,
    key: String,
    path: String,
    namespace: String,
    name: String,
    kind: Kind,
    bodies: Vec<BodyShape>,
    plugin_path: Option<String>,
    derive_paths: BTreeSet<String>,
    contract_paths: BTreeSet<String>,
    test: bool,
    production: bool,
    renderer: bool,
    query_options: Option<bool>,
    is_proc_macro_attribute: bool,
}

#[derive(Default)]
struct Inventory {
    sources: BTreeMap<String, String>,
    parsed: BTreeMap<String, (String, Rc<File>)>,
    resolved_namespaces: BTreeMap<String, BTreeSet<String>>,
    entries: BTreeMap<String, Declaration>,
    usage: BTreeMap<String, Usage>,
    names: BTreeMap<String, Vec<String>>,
    symbols: BTreeMap<String, Vec<String>>,
    imports: BTreeMap<String, Imports>,
    module_namespaces: BTreeMap<String, BTreeSet<String>>,
    roots: BTreeSet<String>,
    functions: BTreeMap<String, Vec<String>>,
    registered_keys: BTreeSet<String>,
    lookup_ready: bool,
    local_bindings: RefCell<BTreeMap<(String, String), bool>>,
    lookup_depth: Cell<usize>,
    root_bindings: RefCell<BTreeMap<(String, String), Option<String>>>,
    root_namespaces: RefCell<BTreeMap<(String, String), Option<String>>>,
    root_modules: RefCell<BTreeMap<(String, String), Option<String>>>,
    exported_binding_cache: RefCell<BTreeMap<(String, String), bool>>,
    root_declarations: RefCell<BTreeMap<(String, String), DeclarationLookup>>,
    framework_handle_cache: RefCell<BTreeMap<(String, String), Option<String>>>,
    function_reference_cache: RefCell<BTreeMap<(String, String), Option<String>>>,
    shadowed_roots: RefCell<Option<BTreeSet<String>>>,
    module_or_alias_names: BTreeSet<String>,
    function_or_alias_names: BTreeSet<String>,
    generated_collisions: BTreeSet<String>,
}

struct DeclarationLookup {
    declaration: Option<String>,
    visited: BTreeSet<String>,
}

struct Declarations<'a> {
    path: &'a str,
    scope: Vec<String>,
    inventory: &'a mut Inventory,
    production: bool,
}

struct Namespace(String);

#[derive(Default)]
struct Imports {
    aliases: BTreeMap<String, String>,
    pub_aliases: BTreeMap<String, String>,
    ambiguous: BTreeSet<String>,
    globs: BTreeSet<String>,
    pub_globs: BTreeSet<String>,
    modules: BTreeSet<String>,
    module_sources: BTreeMap<String, Vec<String>>,
    opaque_modules: BTreeSet<String>,
}

#[derive(Clone, PartialEq, Eq)]
enum PluginConfigure {
    Method,
    Function(String),
}

#[derive(Default)]
struct Usage {
    systems: BTreeSet<String>,
    testing: bool,
    plugin: bool,
    registration: bool,
    configure_owner: Option<(String, String)>,
    configure_systems: BTreeMap<(String, String), BTreeSet<String>>,
    namespace: String,
}

struct Configuration<'a>(&'a syn::Expr);

fn format_path(path: &SynPath) -> String {
    let mut parts = Vec::with_capacity(path.segments.len());
    for segment in &path.segments {
        parts.push(segment.ident.unraw().to_string());
    }
    parts.join("::")
}
