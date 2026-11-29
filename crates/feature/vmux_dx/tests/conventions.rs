#![deny(warnings)]

use compiler_inputs::CompilerInputs;
use proc_macro2::TokenTree;
use quote::ToTokens;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Block, Expr, ExprMethodCall, ImplItem, ImplItemFn, Item, ItemFn, Stmt, TraitItemFn,
    Type, UseTree, Visibility,
};
use vmux_feature::manifest::FeatureManifest;

#[path = "../src/compiler_inputs.rs"]
mod compiler_inputs;

struct Workspace(PathBuf);

impl Workspace {
    fn current() -> Self {
        let directory = std::env::current_dir().expect("current test directory");
        for path in directory.ancestors() {
            if path.join("Cargo.toml").is_file() && path.join("crates").is_dir() {
                return Self(path.to_path_buf());
            }
        }
        panic!("source audits must run inside the workspace");
    }
}

#[test]
fn ui_events_are_declared_in_the_owning_feature_page_manifest() {
    let feature_dir = Workspace::current().0.join("crates").join("feature");
    let mut violations = Vec::new();
    let entries = std::fs::read_dir(&feature_dir).expect("feature crates");

    for entry in entries.flatten() {
        let crate_dir = entry.path();
        let manifest_path = crate_dir.join("src/feature.ron");
        if !manifest_path.is_file() {
            continue;
        }
        let source = std::fs::read_to_string(&manifest_path).expect("read feature manifest");
        let manifest = FeatureManifest::try_parse(&source).expect("parse feature manifest");
        if manifest.pages.is_empty() {
            continue;
        }
        let permissions = manifest
            .pages
            .into_iter()
            .flat_map(|page| page.permissions)
            .collect::<BTreeSet<_>>();
        let mut sends = UiSends::default();
        for path in [crate_dir.join("src/ui.rs"), crate_dir.join("src/ui")] {
            walk(&path, &mut |_, source| {
                let Ok(file) = syn::parse_file(source) else {
                    return;
                };
                sends.visit_file(&file);
            });
        }
        for event in sends.0.difference(&permissions) {
            violations.push(format!("{}: {event}", manifest_path.display()));
        }
    }

    assert!(
        violations.is_empty(),
        "UI events sent by a feature must be declared in one of its page manifests:\n{}",
        violations.join("\n")
    );
}

#[derive(Default)]
struct UiSends(BTreeSet<String>);

impl<'ast> Visit<'ast> for UiSends {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        let Expr::Path(function) = call.func.as_ref() else {
            visit::visit_expr_call(self, call);
            return;
        };
        if function
            .path
            .segments
            .last()
            .is_none_or(|part| part.ident != "send")
        {
            visit::visit_expr_call(self, call);
            return;
        }
        if let Some(event) = call.args.first().and_then(sent_type)
            && event.starts_with(|character: char| character.is_ascii_uppercase())
        {
            self.0.insert(event);
        }
        visit::visit_expr_call(self, call);
    }
}

fn sent_type(expression: &Expr) -> Option<String> {
    match expression {
        Expr::Call(call) => {
            let Expr::Path(function) = call.func.as_ref() else {
                return None;
            };
            function
                .path
                .segments
                .iter()
                .rev()
                .nth(1)
                .map(|part| part.ident.to_string())
        }
        Expr::Group(group) => sent_type(&group.expr),
        Expr::Paren(paren) => sent_type(&paren.expr),
        Expr::Path(path) => path.path.segments.last().map(|part| part.ident.to_string()),
        Expr::Reference(reference) => sent_type(&reference.expr),
        Expr::Struct(value) => value
            .path
            .segments
            .last()
            .map(|part| part.ident.to_string()),
        _ => None,
    }
}

#[test]
fn private_plugins_are_not_single_system_wrappers() {
    let crates_dir = Workspace::current().0.join("crates");
    let mut violations = Vec::new();

    walk(&crates_dir, &mut |path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        audit_plugin_sizes(path, &file.items, "crate", &mut violations);
    });

    assert!(
        violations.is_empty(),
        "private plugins with one system belong in their owning plugin:\n{}",
        violations.join("\n")
    );
}

fn audit_plugin_sizes(path: &Path, items: &[Item], scope: &str, violations: &mut Vec<String>) {
    let visibility = items
        .iter()
        .filter_map(|item| {
            let Item::Struct(item) = item else {
                return None;
            };
            Some((item.ident.to_string(), &item.vis))
        })
        .collect::<BTreeMap<_, _>>();

    for item in items {
        let Item::Impl(item) = item else {
            continue;
        };
        let Some((_, trait_path, _)) = &item.trait_ else {
            continue;
        };
        if trait_path
            .segments
            .last()
            .is_none_or(|segment| segment.ident != "Plugin")
        {
            continue;
        }
        let Type::Path(self_type) = item.self_ty.as_ref() else {
            continue;
        };
        let Some(name) = self_type.path.segments.last() else {
            continue;
        };
        let Some(plugin_visibility) = visibility.get(&name.ident.to_string()) else {
            continue;
        };
        if !matches!(plugin_visibility, Visibility::Inherited) {
            continue;
        }
        let mut systems = RegisteredSystems::default();
        let mut composition = PluginComposition::default();
        for member in &item.items {
            let ImplItem::Fn(method) = member else {
                continue;
            };
            systems.visit_block(&method.block);
            composition.visit_block(&method.block);
        }
        if systems.0.len() == 1 && !composition.found {
            violations.push(format!("{} ({scope}): {}", path.display(), name.ident));
        }
    }

    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };
        let Some((_, nested)) = &module.content else {
            continue;
        };
        let nested_scope = format!("{scope}::{}", module.ident);
        audit_plugin_sizes(path, nested, &nested_scope, violations);
    }
}

#[derive(Default)]
struct PluginComposition {
    found: bool,
}

impl<'ast> Visit<'ast> for PluginComposition {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        self.found |= matches!(
            call.method.to_string().as_str(),
            "add_plugins" | "set_runner"
        );
        visit::visit_expr_method_call(self, call);
    }
}

#[test]
fn modules_follow_the_workspace_physical_layout() {
    let crates_dir = Workspace::current().0.join("crates");
    let mut violations = Vec::new();
    audit_module_layout(&crates_dir, &mut violations);

    assert!(
        violations.is_empty(),
        "modules must avoid mod.rs, generic collection names, and one-child directory splits:\n{}",
        violations.join("\n")
    );
}

fn audit_module_layout(dir: &Path, violations: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            let sibling = path.with_extension("rs");
            if sibling.is_file() {
                let children = std::fs::read_dir(&path)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|entry| {
                        entry.path().extension().and_then(|value| value.to_str()) == Some("rs")
                    })
                    .count();
                if children == 1 {
                    violations.push(format!("{}: one-child module directory", path.display()));
                }
            }
            if path.file_name().and_then(|name| name.to_str()) == Some("systems") {
                violations.push(format!("{}: generic systems directory", path.display()));
            }
            audit_driver_dir(&path, violations);
            audit_module_layout(&path, violations);
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name == "mod.rs"
            || matches!(
                name,
                "helper.rs"
                    | "helpers.rs"
                    | "page_state.rs"
                    | "tools.rs"
                    | "util.rs"
                    | "utils.rs"
                    | "view.rs"
            )
        {
            violations.push(path.display().to_string());
        }
        if matches!(name, "page.rs" | "ui_state.rs")
            && path
                .components()
                .any(|component| component.as_os_str() == "feature")
        {
            violations.push(path.display().to_string());
        }
        audit_driver_file(&path, name, violations);
    }
}

fn in_crate_src(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "src")
}

fn audit_driver_dir(path: &Path, violations: &mut Vec<String>) {
    if !in_crate_src(path) {
        return;
    }
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    if name == "drivers"
        || name.ends_with("_driver")
        || name.ends_with("_io")
        || name.ends_with("_native")
    {
        violations.push(format!(
            "{}: non-canonical driver directory; place drivers under src/driver/",
            path.display()
        ));
    }
    if name == "driver"
        && path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|parent| parent.to_str())
            != Some("src")
    {
        violations.push(format!(
            "{}: nested driver directory; place drivers under src/driver/",
            path.display()
        ));
    }
}

fn audit_driver_file(path: &Path, name: &str, violations: &mut Vec<String>) {
    if !in_crate_src(path) {
        return;
    }
    if name.ends_with("_driver.rs") || name.ends_with("_io.rs") || name.ends_with("_native.rs") {
        violations.push(format!(
            "{}: non-canonical driver filename; place drivers in src/driver.rs or src/driver/",
            path.display()
        ));
    }
    if name == "driver.rs"
        && path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|parent| parent.to_str())
            != Some("src")
    {
        violations.push(format!(
            "{}: nested driver module; place drivers at src/driver.rs",
            path.display()
        ));
    }
}

#[derive(Default)]
struct RegisteredSystems(BTreeSet<String>);

impl RegisteredSystems {
    fn component_metadata(&mut self, metadata: &syn::Meta) {
        let syn::Meta::List(list) = metadata else {
            return;
        };
        let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return;
        };
        if list.path.is_ident("cfg_attr") {
            let Some(condition) = items.first() else {
                return;
            };
            if Self::configuration(condition) == Some(false) {
                return;
            }
            for nested in items.iter().skip(1) {
                self.component_metadata(nested);
            }
            return;
        }
        if !list.path.is_ident("component") {
            return;
        }
        for item in items {
            let syn::Meta::NameValue(item) = item else {
                continue;
            };
            if item.path.get_ident().is_some_and(|name| {
                matches!(
                    name.to_string().as_str(),
                    "on_add"
                        | "on_insert"
                        | "on_discard"
                        | "on_replace"
                        | "on_remove"
                        | "on_despawn"
                )
            }) {
                collect_paths(&item.value, &mut self.0);
            }
        }
    }

    fn configuration(metadata: &syn::Meta) -> Option<bool> {
        if metadata.path().is_ident("test") {
            return Some(false);
        }
        let syn::Meta::List(list) = metadata else {
            return None;
        };
        let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
        let Ok(arguments) = parser.parse2(list.tokens.clone()) else {
            return None;
        };
        if list.path.is_ident("not") && arguments.len() == 1 {
            return Self::configuration(arguments.first().unwrap()).map(|value| !value);
        }
        let all = list.path.is_ident("all");
        if !all && !list.path.is_ident("any") {
            return None;
        }
        let mut unknown = false;
        for argument in arguments {
            match Self::configuration(&argument) {
                Some(value) if value != all => return Some(!all),
                Some(_) => {}
                None => unknown = true,
            }
        }
        if unknown { None } else { Some(all) }
    }
}

impl<'ast> Visit<'ast> for RegisteredSystems {
    fn visit_attribute(&mut self, attribute: &'ast Attribute) {
        self.component_metadata(&attribute.meta);
        visit::visit_attribute(self, attribute);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        match call.method.to_string().as_str() {
            "add_systems" => {
                if let Some(systems) = call.args.iter().nth(1) {
                    collect_paths(systems, &mut self.0);
                }
            }
            "add_observer" | "run_system_once" => {
                if let Some(system) = call.args.first() {
                    collect_paths(system, &mut self.0);
                }
            }
            _ => {}
        }
        visit::visit_expr_method_call(self, call);
    }
}

#[test]
fn component_lifecycle_hooks_are_registered_framework_entries() {
    let source = syn::parse_file(
        r#"
        #[component(on_insert = bind::<T>, on_discard = retain, on_remove = cleanup)]
        struct Pending<T>(T);
        #[unrelated(on_insert = ignored)]
        struct Other;
        #[cfg_attr(not(test), component(on_discard = production()))]
        struct Active;
        #[cfg_attr(test, component(on_discard = test_only))]
        struct TestOnly;
        #[cfg_attr(all(not(test), feature = "native"), component(on_remove = optional))]
        struct Optional;
        #[cfg_attr(all(test, feature = "native"), component(on_remove = disabled))]
        struct Disabled;
    "#,
    )
    .unwrap();
    let mut registered = RegisteredSystems::default();
    registered.visit_file(&source);
    assert_eq!(
        registered.0,
        BTreeSet::from([
            "bind".to_string(),
            "cleanup".to_string(),
            "retain".to_string(),
            "production".to_string(),
            "optional".to_string(),
        ])
    );
}

fn collect_paths(expression: &Expr, names: &mut BTreeSet<String>) {
    match expression {
        Expr::Array(array) => {
            for element in &array.elems {
                collect_paths(element, names);
            }
        }
        Expr::Call(call) => collect_paths(&call.func, names),
        Expr::Group(group) => collect_paths(&group.expr, names),
        Expr::MethodCall(call) => {
            collect_paths(&call.receiver, names);
            if matches!(
                call.method.to_string().as_str(),
                "run_if" | "distributive_run_if"
            ) {
                for argument in &call.args {
                    collect_paths(argument, names);
                }
            }
        }
        Expr::Paren(paren) => collect_paths(&paren.expr, names),
        Expr::Path(path) => {
            if let Some(segment) = path.path.segments.last() {
                names.insert(segment.ident.to_string());
            }
        }
        Expr::Reference(reference) => collect_paths(&reference.expr, names),
        Expr::Tuple(tuple) => {
            for element in &tuple.elems {
                collect_paths(element, names);
            }
        }
        _ => {}
    }
}

fn walk(dir: &Path, visit: &mut dyn FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            walk(&path, visit);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs")
            && CompilerInputs::current().owner(&path).is_none()
            && let Ok(source) = std::fs::read_to_string(&path)
        {
            visit(&path, &source);
        }
    }
}

#[test]
fn files_do_not_mix_imported_and_qualified_paths_for_one_type() {
    let workspace = Workspace::current().0;
    let mut violations = Vec::new();

    for root in [workspace.join("crates"), workspace.join("website")] {
        walk(&root, &mut |path, source| {
            let file = match syn::parse_file(source) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(format!("{}: {error}", path.display()));
                    return;
                }
            };
            audit_imports(path, &file.items, "crate", &mut violations);
        });
    }

    assert!(
        violations.is_empty(),
        "use either an import or a qualified path for one type within a file:\n{}",
        violations.join("\n")
    );
}

#[test]
fn imports_are_declared_at_module_top() {
    let workspace = Workspace::current().0;
    let mut violations = Vec::new();

    for root in [workspace.join("crates"), workspace.join("website")] {
        walk(&root, &mut |path, source| {
            let file = match syn::parse_file(source) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(format!("{}: {error}", path.display()));
                    return;
                }
            };
            audit_import_placement(path, &file.items, "crate", &mut violations);
        });
    }

    assert!(
        violations.is_empty(),
        "imports must appear before every other item in their module and never inside a function:\n{}",
        violations.join("\n")
    );
}

#[test]
fn functions_are_declared_at_module_scope() {
    let workspace = Workspace::current().0;
    let mut violations = Vec::new();

    for root in [workspace.join("crates"), workspace.join("website")] {
        walk(&root, &mut |path, source| {
            if test_source(path) {
                return;
            }
            let file = match syn::parse_file(source) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(format!("{}: {error}", path.display()));
                    return;
                }
            };
            let mut audit = NestedFunctions {
                path,
                callable_depth: 0,
                violations: &mut violations,
            };
            audit.visit_file(&file);
        });
    }

    assert!(
        violations.is_empty(),
        "functions must be declared at module scope:\n{}",
        violations.join("\n")
    );
}

#[test]
fn shared_contract_and_ecs_crates_do_not_export_loose_functions() {
    let workspace = Workspace::current().0;
    let mut violations = Vec::new();

    for root in [
        workspace.join("crates/util/vmux_api/src"),
        workspace.join("crates/util/vmux_ecs/src"),
    ] {
        walk(&root, &mut |path, source| {
            if test_source(path) {
                return;
            }
            let file = match syn::parse_file(source) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(format!("{}: {error}", path.display()));
                    return;
                }
            };
            audit_public_functions(path, &file.items, "crate", &mut violations);
        });
    }

    assert!(
        violations.is_empty(),
        "vmux_api and vmux_ecs must expose types and type-owned behavior, not loose functions:\n{}",
        violations.join("\n")
    );
}

fn audit_public_functions(path: &Path, items: &[Item], scope: &str, violations: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Fn(function)
                if !cfg_test(&function.attrs) && !matches!(function.vis, Visibility::Inherited) =>
            {
                violations.push(format!(
                    "{}:{} ({scope}): {}",
                    path.display(),
                    function.sig.fn_token.span.start().line,
                    function.sig.ident
                ));
            }
            Item::Mod(module) if !cfg_test(&module.attrs) => {
                let Some((_, nested)) = &module.content else {
                    continue;
                };
                let nested_scope = format!("{scope}::{}", module.ident);
                audit_public_functions(path, nested, &nested_scope, violations);
            }
            _ => {}
        }
    }
}

struct NestedFunctions<'a> {
    path: &'a Path,
    callable_depth: usize,
    violations: &'a mut Vec<String>,
}

impl NestedFunctions<'_> {
    fn record(&mut self, function: &ItemFn) {
        self.violations.push(format!(
            "{}:{}: {}",
            self.path.display(),
            function.sig.fn_token.span.start().line,
            function.sig.ident
        ));
    }
}

impl<'ast> Visit<'ast> for NestedFunctions<'_> {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if !cfg_test(&module.attrs) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, function: &'ast ItemFn) {
        if cfg_test(&function.attrs) {
            return;
        }
        if self.callable_depth > 0 {
            self.record(function);
        }
        self.callable_depth += 1;
        visit::visit_item_fn(self, function);
        self.callable_depth -= 1;
    }

    fn visit_impl_item_fn(&mut self, function: &'ast ImplItemFn) {
        if cfg_test(&function.attrs) {
            return;
        }
        self.callable_depth += 1;
        visit::visit_impl_item_fn(self, function);
        self.callable_depth -= 1;
    }

    fn visit_trait_item_fn(&mut self, function: &'ast TraitItemFn) {
        if cfg_test(&function.attrs) {
            return;
        }
        self.callable_depth += 1;
        visit::visit_trait_item_fn(self, function);
        self.callable_depth -= 1;
    }
}

fn cfg_test(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        if !attribute.path().is_ident("cfg") {
            return false;
        }
        let syn::Meta::List(list) = &attribute.meta else {
            return false;
        };
        list.tokens
            .to_string()
            .split(|character: char| !character.is_alphanumeric() && character != '_')
            .any(|segment| segment == "test")
    })
}

fn test_source(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == "tests")
        || path.file_stem().and_then(|name| name.to_str()) == Some("tests")
}

fn audit_import_placement(path: &Path, items: &[Item], scope: &str, violations: &mut Vec<String>) {
    let mut body_started = false;
    for item in items {
        match item {
            Item::Use(import) => {
                if body_started {
                    violations.push(format!(
                        "{}:{} ({scope}): import follows another item",
                        path.display(),
                        import.use_token.span.start().line
                    ));
                }
            }
            Item::ExternCrate(_) => {}
            _ => body_started = true,
        }

        let Item::Mod(module) = item else {
            continue;
        };
        let Some((_, nested)) = &module.content else {
            continue;
        };
        let nested_scope = format!("{scope}::{}", module.ident);
        audit_import_placement(path, nested, &nested_scope, violations);
    }

    let mut block_imports = BlockImports {
        path,
        scope,
        violations,
    };
    for item in items {
        if !matches!(item, Item::Mod(_) | Item::Use(_)) {
            block_imports.visit_item(item);
        }
    }
}

struct BlockImports<'a> {
    path: &'a Path,
    scope: &'a str,
    violations: &'a mut Vec<String>,
}

impl<'ast> Visit<'ast> for BlockImports<'_> {
    fn visit_block(&mut self, block: &'ast Block) {
        for statement in &block.stmts {
            let Stmt::Item(Item::Use(import)) = statement else {
                continue;
            };
            self.violations.push(format!(
                "{}:{} ({}): import inside a function or block",
                self.path.display(),
                import.use_token.span.start().line,
                self.scope
            ));
        }
        visit::visit_block(self, block);
    }
}

fn audit_imports(path: &Path, items: &[Item], scope: &str, violations: &mut Vec<String>) {
    let mut imports = BTreeMap::<String, Vec<Vec<String>>>::new();
    for item in items {
        if let Item::Use(item) = item {
            collect_imports(Vec::new(), &item.tree, &mut imports);
        }
    }

    let mut paths = QualifiedPaths::default();
    for item in items {
        if !matches!(item, Item::Use(_) | Item::Mod(_)) {
            paths.visit_item(item);
        }
    }

    for (name, imported_paths) in imports {
        for imported in imported_paths {
            if paths
                .0
                .iter()
                .any(|qualified| qualified.starts_with(&imported))
            {
                violations.push(format!(
                    "{} ({scope}): `{name}` is both imported and written as `{}`",
                    path.display(),
                    imported.join("::")
                ));
            }
        }
    }

    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };
        let Some((_, items)) = &module.content else {
            continue;
        };
        let nested = format!("{scope}::{}", module.ident);
        audit_imports(path, items, &nested, violations);
    }
}

fn collect_imports(
    mut prefix: Vec<String>,
    tree: &UseTree,
    imports: &mut BTreeMap<String, Vec<Vec<String>>>,
) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            collect_imports(prefix, &path.tree, imports);
        }
        UseTree::Name(name) => {
            let local = name.ident.to_string();
            if local == "self" {
                if let Some(local) = prefix.last() {
                    imports.entry(local.clone()).or_default().push(prefix);
                }
                return;
            }
            prefix.push(local.clone());
            imports.entry(local).or_default().push(prefix);
        }
        UseTree::Group(group) => {
            for item in &group.items {
                collect_imports(prefix.clone(), item, imports);
            }
        }
        UseTree::Glob(_) | UseTree::Rename(_) => {}
    }
}

#[test]
fn build_scripts_read_manifest_dir_at_runtime() {
    let crates_dir = Workspace::current().0.join("crates");
    let mut violations = Vec::new();
    audit_build_scripts(&crates_dir, &mut violations);

    assert!(
        violations.is_empty(),
        "build scripts must read CARGO_MANIFEST_DIR at runtime via std::env::var_os so cached build scripts stay valid across worktrees:\n{}",
        violations.join("\n")
    );
}

fn audit_build_scripts(dir: &Path, violations: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            audit_build_scripts(&path, violations);
        } else if path.file_name().and_then(|name| name.to_str()) == Some("build.rs")
            && let Ok(source) = std::fs::read_to_string(&path)
            && let Ok(file) = syn::parse_file(&source)
        {
            let mut finder = CompileTimeManifestDir {
                path: &path,
                violations,
            };
            finder.visit_file(&file);
        }
    }
}

struct CompileTimeManifestDir<'a> {
    path: &'a Path,
    violations: &'a mut Vec<String>,
}

impl<'ast> Visit<'ast> for CompileTimeManifestDir<'_> {
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let is_env_macro = mac.path.segments.last().is_some_and(|segment| {
            matches!(segment.ident.to_string().as_str(), "env" | "option_env")
        });
        if is_env_macro
            && let Ok(literal) = syn::parse2::<syn::LitStr>(mac.tokens.clone())
            && literal.value() == "CARGO_MANIFEST_DIR"
        {
            self.violations.push(format!(
                "{}:{}: compile-time env!(\"CARGO_MANIFEST_DIR\") in build.rs",
                self.path.display(),
                literal.span().start().line
            ));
        }
        visit::visit_macro(self, mac);
    }
}

#[derive(Default)]
struct QualifiedPaths(Vec<Vec<String>>);

impl<'ast> Visit<'ast> for QualifiedPaths {
    fn visit_item_mod(&mut self, _module: &'ast syn::ItemMod) {}

    fn visit_item_use(&mut self, _item: &'ast syn::ItemUse) {}

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path.segments.len() > 1 {
            self.0.push(
                path.segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect(),
            );
        }
        visit::visit_path(self, path);
    }
}

const NON_DRIVER_IMPL_MAX_LINES: usize = 100;
const NON_DRIVER_UNIT_IMPL_MAX_LINES: usize = 15;
const NON_DRIVER_UNIT_IMPL_MAX_METHODS: usize = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InherentImplStats {
    methods: usize,
    lines: usize,
    fingerprint: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NonDriverImplViolationKind {
    UnitStructBag,
    OversizedImpl,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NonDriverImplAudit {
    type_name: String,
    kind: NonDriverImplViolationKind,
    methods: usize,
    lines: usize,
    fingerprint: String,
}

#[test]
fn non_driver_inherent_impls_stay_minimal_and_avoid_unit_struct_bags() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    let mut base_cache: BTreeMap<String, BTreeMap<String, InherentImplStats>> = BTreeMap::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        if is_driver_source(rel_path) {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let audits = audit_non_driver_impls(&file);
        if audits.is_empty() {
            return;
        }
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let base = base_cache
            .entry(rel.clone())
            .or_insert_with(|| load_base_inherent_impls(&root, &rel));
        for audit in audits {
            if let Some(error) = evaluate_non_driver_impl(&rel, &audit, base.get(&audit.type_name))
            {
                violations.push(error);
            }
        }
    });

    assert!(
        violations.is_empty(),
        "big inherent impls and unit-struct method bags are only allowed under src/driver.rs or src/driver/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn non_driver_impl_audit_rejects_unit_struct_bags_and_oversized_impls() {
    let unit_bag = syn::parse_file(
        r#"
        struct CliFormatter;
        impl CliFormatter {
            fn render(text: &str) -> String { text.to_string() }
            fn error(text: &str) -> String { text.to_string() }
        }
        "#,
    )
    .unwrap();
    let unit_audits = audit_non_driver_impls(&unit_bag);
    assert_eq!(unit_audits.len(), 1);
    assert_eq!(unit_audits[0].type_name, "CliFormatter");
    assert_eq!(
        unit_audits[0].kind,
        NonDriverImplViolationKind::UnitStructBag
    );

    let mut big_methods = String::new();
    for i in 0..40 {
        big_methods.push_str(&format!(
            "fn m{i}(&self) -> usize {{\n    let a = {i};\n    a + 1\n}}\n"
        ));
    }
    let big_component = syn::parse_file(&format!(
        "struct Title(String);\nimpl Title {{\n{big_methods}}}\n"
    ))
    .unwrap();
    let big_audits = audit_non_driver_impls(&big_component);
    assert_eq!(big_audits.len(), 1);
    assert_eq!(big_audits[0].type_name, "Title");
    assert_eq!(
        big_audits[0].kind,
        NonDriverImplViolationKind::OversizedImpl
    );
    assert!(big_audits[0].lines > NON_DRIVER_IMPL_MAX_LINES);

    let small_component = syn::parse_file(
        r#"
        struct Title(String);
        impl Title {
            fn from_prompt(text: &str) -> Option<Self> {
                (!text.is_empty()).then(|| Self(text.to_string()))
            }
        }
        #[cfg(test)]
        mod tests {
            struct TestBag;
            impl TestBag {
                fn a() {}
                fn b() {}
            }
        }
        "#,
    )
    .unwrap();
    assert!(audit_non_driver_impls(&small_component).is_empty());

    assert!(is_driver_source(Path::new(
        "crates/app/vmux_cli/src/driver.rs"
    )));
    assert!(is_driver_source(Path::new(
        "crates/feature/vmux_acp/src/driver/acp.rs"
    )));
    assert!(!is_driver_source(Path::new(
        "crates/app/vmux_cli/src/agent/format.rs"
    )));
    assert!(!is_driver_source(Path::new(
        "crates/feature/vmux_session/src/session.rs"
    )));
}

#[test]
fn non_driver_impl_ratchet_allows_unchanged_or_shrinking_legacy_and_rejects_growth() {
    let audit = NonDriverImplAudit {
        type_name: "Legacy".into(),
        kind: NonDriverImplViolationKind::OversizedImpl,
        methods: 6,
        lines: 140,
        fingerprint: "fp-current".into(),
    };
    let same = InherentImplStats {
        methods: 6,
        lines: 140,
        fingerprint: "fp-current".into(),
    };
    assert!(evaluate_non_driver_impl("crates/x/src/a.rs", &audit, Some(&same)).is_none());

    let larger_base = InherentImplStats {
        methods: 7,
        lines: 160,
        fingerprint: "fp-old".into(),
    };
    assert!(evaluate_non_driver_impl("crates/x/src/a.rs", &audit, Some(&larger_base)).is_none());

    let smaller_base = InherentImplStats {
        methods: 5,
        lines: 120,
        fingerprint: "fp-old".into(),
    };
    assert!(evaluate_non_driver_impl("crates/x/src/a.rs", &audit, Some(&smaller_base)).is_some());

    let modified_same_size = InherentImplStats {
        methods: 6,
        lines: 140,
        fingerprint: "fp-different".into(),
    };
    assert!(
        evaluate_non_driver_impl("crates/x/src/a.rs", &audit, Some(&modified_same_size)).is_some()
    );
    assert!(evaluate_non_driver_impl("crates/x/src/a.rs", &audit, None).is_some());
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths = entries
        .flatten()
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "tests" | "benches" | "examples" | "lints") {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs") || name == "build.rs" {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = std::fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}

fn is_driver_source(rel: &Path) -> bool {
    let stem = rel
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if stem == "driver" || matches!(stem, "macos" | "linux" | "windows" | "unix") {
        return true;
    }
    rel.parent().is_some_and(|parent| {
        parent.components().any(|component| {
            component
                .as_os_str()
                .to_str()
                .is_some_and(|name| matches!(name, "driver" | "storage"))
        })
    })
}

fn load_base_inherent_impls(root: &Path, rel: &str) -> BTreeMap<String, InherentImplStats> {
    let output = Command::new("git")
        .args(["show", &format!("origin/main:{rel}")])
        .current_dir(root)
        .output();
    let Ok(output) = output else {
        return BTreeMap::new();
    };
    if !output.status.success() {
        return BTreeMap::new();
    }
    let Ok(source) = String::from_utf8(output.stdout) else {
        return BTreeMap::new();
    };
    let Ok(file) = syn::parse_file(&source) else {
        return BTreeMap::new();
    };
    collect_inherent_impls(&file).0
}

fn evaluate_non_driver_impl(
    rel: &str,
    audit: &NonDriverImplAudit,
    base: Option<&InherentImplStats>,
) -> Option<String> {
    if let Some(base) = base {
        let base_exceeded = match audit.kind {
            NonDriverImplViolationKind::UnitStructBag => {
                base.lines > NON_DRIVER_UNIT_IMPL_MAX_LINES
                    || base.methods > NON_DRIVER_UNIT_IMPL_MAX_METHODS
            }
            NonDriverImplViolationKind::OversizedImpl => base.lines > NON_DRIVER_IMPL_MAX_LINES,
        };
        let unchanged = base.fingerprint == audit.fingerprint;
        let shrank = audit.lines < base.lines;
        if base_exceeded && (unchanged || shrank) {
            return None;
        }
    }
    let detail = match audit.kind {
        NonDriverImplViolationKind::UnitStructBag => format!(
            "{rel}: unit struct `{}` has an inherent impl with {} methods ({} production token lines; max {} method and {} lines outside src/driver.rs or src/driver/)",
            audit.type_name,
            audit.methods,
            audit.lines,
            NON_DRIVER_UNIT_IMPL_MAX_METHODS,
            NON_DRIVER_UNIT_IMPL_MAX_LINES,
        ),
        NonDriverImplViolationKind::OversizedImpl => format!(
            "{rel}: inherent impl on `{}` has {} production token lines across {} methods (max {} outside src/driver.rs or src/driver/)",
            audit.type_name, audit.lines, audit.methods, NON_DRIVER_IMPL_MAX_LINES,
        ),
    };
    Some(detail)
}

fn audit_non_driver_impls(file: &syn::File) -> Vec<NonDriverImplAudit> {
    let (stats, unit_structs) = collect_inherent_impls(file);
    let mut audits = Vec::new();
    for (type_name, stat) in stats {
        if unit_structs.contains(&type_name)
            && (stat.methods > NON_DRIVER_UNIT_IMPL_MAX_METHODS
                || stat.lines > NON_DRIVER_UNIT_IMPL_MAX_LINES)
        {
            audits.push(NonDriverImplAudit {
                type_name,
                kind: NonDriverImplViolationKind::UnitStructBag,
                methods: stat.methods,
                lines: stat.lines,
                fingerprint: stat.fingerprint,
            });
            continue;
        }
        if stat.lines > NON_DRIVER_IMPL_MAX_LINES {
            audits.push(NonDriverImplAudit {
                type_name,
                kind: NonDriverImplViolationKind::OversizedImpl,
                methods: stat.methods,
                lines: stat.lines,
                fingerprint: stat.fingerprint,
            });
        }
    }
    audits
}

fn collect_inherent_impls(
    file: &syn::File,
) -> (BTreeMap<String, InherentImplStats>, BTreeSet<String>) {
    let mut collector = InherentImplCollector::default();
    collector.collect_items(&file.items);
    let mut stats = BTreeMap::new();
    for (type_name, acc) in collector.impls {
        let mut hasher = Sha256::new();
        hasher.update(acc.tokens.as_bytes());
        let digest = hasher.finalize();
        let mut fingerprint = String::with_capacity(16);
        for byte in &digest[..8] {
            fingerprint.push_str(&format!("{byte:02x}"));
        }
        stats.insert(
            type_name,
            InherentImplStats {
                methods: acc.methods,
                lines: acc.lines.len(),
                fingerprint,
            },
        );
    }
    (stats, collector.unit_structs)
}

#[derive(Default)]
struct ImplAccumulator {
    methods: usize,
    lines: BTreeSet<usize>,
    tokens: String,
}

#[derive(Default)]
struct InherentImplCollector {
    unit_structs: BTreeSet<String>,
    impls: BTreeMap<String, ImplAccumulator>,
}

impl InherentImplCollector {
    fn collect_items(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Mod(module) => {
                    if is_test_cfg(&module.attrs) {
                        continue;
                    }
                    if let Some((_, nested)) = &module.content {
                        self.collect_items(nested);
                    }
                }
                Item::Struct(item_struct) => {
                    if is_test_cfg(&item_struct.attrs) {
                        continue;
                    }
                    if matches!(item_struct.fields, syn::Fields::Unit) {
                        self.unit_structs.insert(item_struct.ident.to_string());
                    }
                }
                Item::Impl(item_impl) => {
                    if is_test_cfg(&item_impl.attrs) || item_impl.trait_.is_some() {
                        continue;
                    }
                    let Some(type_name) = impl_type_name(&item_impl.self_ty) else {
                        continue;
                    };
                    let entry = self.impls.entry(type_name).or_default();
                    for member in &item_impl.items {
                        let ImplItem::Fn(method) = member else {
                            continue;
                        };
                        if is_test_cfg(&method.attrs) {
                            continue;
                        }
                        entry.methods += 1;
                        let stream = method.to_token_stream();
                        collect_token_lines(stream.clone(), &mut entry.lines);
                        entry.tokens.push_str(&stream.to_string());
                        entry.tokens.push('\n');
                    }
                }
                _ => {}
            }
        }
    }
}

fn impl_type_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        Type::Group(group) => impl_type_name(&group.elem),
        Type::Paren(paren) => impl_type_name(&paren.elem),
        _ => None,
    }
}

fn collect_token_lines(stream: proc_macro2::TokenStream, lines: &mut BTreeSet<usize>) {
    for tree in stream {
        match tree {
            TokenTree::Group(group) => {
                let open = group.span_open();
                let close = group.span_close();
                if open.start().line > 0 {
                    lines.insert(open.start().line);
                }
                if close.end().line > 0 {
                    lines.insert(close.end().line);
                }
                collect_token_lines(group.stream(), lines);
            }
            other => {
                let span = other.span();
                if span.start().line > 0 {
                    for line in span.start().line..=span.end().line {
                        lines.insert(line);
                    }
                }
            }
        }
    }
}

fn is_test_cfg(attrs: &[Attribute]) -> bool {
    for attr in attrs {
        if attr.path().is_ident("test") {
            return true;
        }
        if attr.path().is_ident("cfg") {
            let tokens = attr.meta.to_token_stream().to_string();
            if tokens.contains("test") {
                return true;
            }
        }
    }
    false
}
