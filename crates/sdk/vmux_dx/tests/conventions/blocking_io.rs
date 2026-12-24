use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::{self, Visit};
use syn::{
    Arm, Block, Expr, ExprCall, FieldValue, File, ImplItem, Item, ItemMod, Macro, Stmt, TraitItem,
    UseTree,
};

use super::Workspace;
use super::env_var::{
    evaluate_baseline_growth, expr_attrs, has_test_attr, impl_item_attrs, is_double_colon_at,
    is_path_predecessor, is_punct_at, is_test_only_cfg, item_attrs, load_base_file, parse_baseline,
    skip_angle_generics, trait_item_attrs, unwrap_expr, walk_production_sources,
};

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/blocking_io.baseline";

const EXCLUDED_CRATE_PREFIXES: &[&str] = &[
    "crates/sdk/vmux_dx/",
    "crates/sdk/vmux_path/",
    "crates/sdk/vmux_process/",
    "crates/sdk/vmux_test/",
];

const FS_FUNCTIONS: &[&str] = &[
    "canonicalize",
    "copy",
    "create_dir",
    "create_dir_all",
    "exists",
    "hard_link",
    "metadata",
    "read",
    "read_dir",
    "read_link",
    "read_to_string",
    "remove_dir",
    "remove_dir_all",
    "remove_file",
    "rename",
    "set_permissions",
    "soft_link",
    "symlink_metadata",
    "write",
];

#[test]
fn production_sources_do_not_add_or_retain_stale_blocking_io_calls() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let baseline = parse_baseline(&baseline_text).expect("valid blocking_io.baseline");
    let current = collect_workspace_blocking_io_calls(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "production sources must not add new blocking `std::fs::*` or `std::process::Command::new` calls or retain stale entries in {BASELINE_REL_PATH} (VMX-1009); route filesystem and process I/O through approved storage/platform/job boundaries:\n{}",
        violations.join("\n")
    );
}

#[test]
fn blocking_io_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let current = parse_baseline(&current_text).expect("valid blocking_io.baseline");

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base blocking_io.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn blocking_io_detects_qualified_and_macro_calls_and_ignores_tests_and_methods() {
    let source = r#"
        fn qualified_calls() {
            let _ = std::fs::read_to_string("a");
            let _ = ::std::fs::write("b", b"x");
            let _ = std::fs::create_dir_all("c");
            let _ = std::fs::File::open("d");
            let _ = std::fs::File::create("e");
            let _ = std::fs::OpenOptions::new();
            let _ = std::fs::DirBuilder::new();
            let _ = std::process::Command::new("git");
            let _ = ::std::process::Command::new("sh");
            let _ = matches!(std::fs::metadata("f"), Ok(_));
            let _ = std::fs::Permissions::from_mode(0o755);
            let _ = format!("std::fs::read_to_string(\"IGNORED\")");
            let _ = tokio::fs::read_to_string("async");
            let _ = tokio::process::Command::new("async");
        }
        struct Store;
        impl Store {
            fn read(&self, _p: &str) {}
            fn write(&self, _p: &str) {}
            fn open(&self, _p: &str) {}
        }
        fn ignore_methods(store: &Store) {
            store.read("a");
            store.write("b");
            store.open("c");
        }
        #[cfg(test)]
        fn cfg_test_fn() {
            let _ = std::fs::read_to_string("test");
            let _ = std::process::Command::new("test");
        }
        #[test]
        fn unit_test_fn() {
            let _ = std::fs::write("test", b"x");
        }
        #[cfg(test)]
        mod tests {
            use std::fs;
            use std::process::Command;
            fn in_test_mod() {
                let _ = fs::read("test");
                let _ = Command::new("test");
            }
        }
    "#;
    let parsed = syn::parse_file(source).expect("parse qualified fixture");
    assert_eq!(count_blocking_io_calls(&parsed), 10);

    let test_only = syn::parse_file(
        "#![cfg(test)]\nfn whole_file_test() { let _ = std::fs::read(\"x\"); let _ = std::process::Command::new(\"y\"); }",
    )
    .expect("parse test-only file");
    assert_eq!(count_blocking_io_calls(&test_only), 0);
}

#[test]
fn blocking_io_tracks_imports_aliases_globs_and_shadowing_without_false_positives() {
    let imported = syn::parse_file(
        r#"
        use std::fs::{self, File as StdFile, OpenOptions, read_to_string, write as fs_write};
        use std::process::{self as sys_proc, Command};
        fn imported_calls() {
            let _ = fs::write("a", b"1");
            let _ = fs::File::open("b");
            let _ = StdFile::create("c");
            let _ = OpenOptions::new();
            let _ = read_to_string("d");
            let _ = fs_write("e", b"2");
            let _ = Command::new("git");
            let _ = sys_proc::Command::new("sh");
        }
        mod child {
            use super::{Command, fs};
            fn child_calls() {
                let _ = fs::remove_file("f");
                let _ = Command::new("ls");
            }
        }
        mod block_scoped {
            fn inner() {
                use std::fs as local_fs;
                use std::process::Command as LocalCmd;
                let _ = local_fs::metadata("g");
                let _ = LocalCmd::new("env");
            }
        }
        "#,
    )
    .expect("parse imported fixture");
    assert_eq!(count_blocking_io_calls(&imported), 12);

    let glob_and_shadow = syn::parse_file(
        r#"
        use tokio::fs::File;
        use tokio::process::Command;
        use std::fs::*;
        use std::process::*;
        fn mixed() {
            let _ = read("std_glob");
            let _ = OpenOptions::new();
            let _ = File::open("tokio_shadowed");
            let _ = Command::new("tokio_shadowed");
        }
        mod shadowed_mods {
            use tokio::fs;
            use tokio::process;
            fn async_only() {
                let _ = fs::read_to_string("async");
                let _ = process::Command::new("async");
            }
        }
        mod local_defs {
            fn read(_p: &str) {}
            struct Command;
            impl Command { fn new(_p: &str) {} }
            fn local_calls() {
                read("local");
                Command::new("local");
            }
        }
        "#,
    )
    .expect("parse glob and shadow fixture");
    assert_eq!(count_blocking_io_calls(&glob_and_shadow), 2);

    let clean = syn::parse_file(
        r#"
        fn read(_p: &str) {}
        fn clean_calls() {
            read("local");
            let _ = fs::read_to_string("unimported");
            let _ = Command::new("unimported");
            let _ = File::open("unimported");
            let _ = std::process::exit(0);
            let _ = std::process::id();
        }
        "#,
    )
    .expect("parse clean fixture");
    assert_eq!(count_blocking_io_calls(&clean), 0);
}

#[test]
fn blocking_io_excludes_approved_crates_and_boundary_paths() {
    for excluded in [
        "crates/sdk/vmux_dx/src/updates.rs",
        "crates/sdk/vmux_path/src/lib.rs",
        "crates/sdk/vmux_process/src/login_shell.rs",
        "crates/sdk/vmux_test/src/harness.rs",
        "crates/product/feature/vmux_vault/src/storage.rs",
        "crates/product/feature/vmux_vault/src/storage/store.rs",
        "crates/product/feature/vmux_vault/src/platform.rs",
        "crates/product/feature/vmux_vault/src/platform/macos.rs",
        "crates/product/feature/vmux_extension/src/bin/conformance.rs",
        "crates/product/feature/vmux_vault/src/tests.rs",
        "crates/product/feature/vmux_vault/src/foo_test.rs",
        "crates/product/feature/vmux_vault/src/foo_tests.rs",
        "crates/product/feature/vmux_vault/src/sub/tests/case.rs",
        "crates/product/feature/vmux_vault/tests/integration.rs",
        "crates/sdk/vmux_ui/build.rs",
        "website/src/main.rs",
    ] {
        assert!(is_excluded_path(excluded), "expected excluded: {excluded}");
    }

    for audited in [
        "crates/product/app/vmux_cli/src/main.rs",
        "crates/product/feature/vmux_vault/src/host.rs",
        "crates/product/feature/vmux_vault/src/storage_helper.rs",
        "crates/product/feature/vmux_vault/src/platform_state.rs",
        "crates/sdk/vmux_git/src/core/worktree.rs",
        "crates/sdk/vmux_mcp/src/mcp_gateway/transport.rs",
    ] {
        assert!(!is_excluded_path(audited), "expected audited: {audited}");
    }
}

#[test]
fn blocking_io_ratchet_rejects_new_stale_and_baseline_growth_and_allows_shrink_and_promotion() {
    let baseline =
        parse_baseline("crates/product/vmux_a/src/f.rs|2\ncrates/sdk/vmux_b/src/g.rs|1\n")
            .expect("valid baseline");
    assert!(evaluate_source_ratchet(&baseline, &baseline).is_empty());

    let grown = BTreeMap::from([
        ("crates/product/vmux_a/src/f.rs".to_string(), 3),
        ("crates/sdk/vmux_b/src/g.rs".to_string(), 1),
        ("crates/sdk/vmux_c/src/h.rs".to_string(), 1),
    ]);
    let grown_violations = evaluate_source_ratchet(&grown, &baseline);
    assert_eq!(grown_violations.len(), 2);
    assert!(grown_violations[0].contains("crates/product/vmux_a/src/f.rs"));
    assert!(grown_violations[1].contains("baseline allows 0"));

    let shrunk_source = BTreeMap::from([("crates/product/vmux_a/src/f.rs".to_string(), 1)]);
    let stale_violations = evaluate_source_ratchet(&shrunk_source, &baseline);
    assert_eq!(stale_violations.len(), 2);
    assert!(stale_violations.iter().all(|v| v.contains("stale")));

    let shrunk_baseline =
        parse_baseline("crates/product/vmux_a/src/f.rs|1\n").expect("valid shrunk baseline");
    assert!(evaluate_source_ratchet(&shrunk_source, &shrunk_baseline).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/product/vmux_a/src/f.rs|3\ncrates/sdk/vmux_b/src/g.rs|1\ncrates/sdk/vmux_c/src/h.rs|1\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        2
    );

    let promoted = parse_baseline("crates/sdk/vmux_a/src/f.rs|2\ncrates/sdk/vmux_b/src/g.rs|1\n")
        .expect("valid promoted");
    assert!(evaluate_baseline_growth(&promoted, &baseline).is_empty());

    let promoted_grown =
        parse_baseline("crates/sdk/vmux_a/src/f.rs|3\ncrates/sdk/vmux_b/src/g.rs|1\n")
            .expect("valid promoted grown");
    assert_eq!(
        evaluate_baseline_growth(&promoted_grown, &baseline).len(),
        1
    );

    assert!(
        parse_baseline("crates/sdk/vmux_b/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs|0\n").is_err());
    assert!(parse_baseline("website/src/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs\n").is_err());
}

fn collect_workspace_blocking_io_calls(root: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if is_excluded_path(&rel) {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let count = count_blocking_io_calls(&file);
        if count > 0 {
            counts.insert(rel, count);
        }
    });
    counts
}

fn is_excluded_path(rel: &str) -> bool {
    if !rel.starts_with("crates/") || !rel.contains("/src/") || !rel.ends_with(".rs") {
        return true;
    }
    if EXCLUDED_CRATE_PREFIXES
        .iter()
        .any(|prefix| rel.starts_with(prefix))
    {
        return true;
    }
    if rel.contains("/src/storage/")
        || rel.ends_with("/src/storage.rs")
        || rel.contains("/src/platform/")
        || rel.ends_with("/src/platform.rs")
        || rel.contains("/src/bin/")
    {
        return true;
    }
    rel.contains("/tests/")
        || rel.ends_with("/tests.rs")
        || rel.ends_with("_test.rs")
        || rel.ends_with("_tests.rs")
}

fn count_blocking_io_calls(file: &File) -> usize {
    let mut visitor = BlockingIoVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Clone, Default)]
struct BlockingIoImports {
    fs_modules: BTreeSet<String>,
    process_modules: BTreeSet<String>,
    fs_types: BTreeMap<String, String>,
    command_types: BTreeSet<String>,
    fs_fns: BTreeSet<String>,
}

#[derive(Default)]
struct BlockingIoVisitor {
    scopes: Vec<BlockingIoImports>,
    count: usize,
}

impl BlockingIoVisitor {
    fn current_scope(&self) -> Option<&BlockingIoImports> {
        self.scopes.last()
    }
}

impl<'ast> Visit<'ast> for BlockingIoVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if is_test_only_cfg(&file.attrs) {
            return;
        }
        self.scopes.push(collect_module_imports(&file.items, None));
        visit::visit_file(self, file);
        self.scopes.pop();
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if is_test_only_cfg(&module.attrs) || has_test_attr(&module.attrs) {
            return;
        }
        if let Some((_, items)) = &module.content {
            let scope = collect_module_imports(items, self.current_scope());
            self.scopes.push(scope);
            visit::visit_item_mod(self, module);
            self.scopes.pop();
        }
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_trait_item(self, item);
        }
    }

    fn visit_block(&mut self, block: &'ast Block) {
        let has_local_item = block
            .stmts
            .iter()
            .any(|stmt| matches!(stmt, Stmt::Item(item) if !is_test_only_cfg(item_attrs(item))));
        if has_local_item {
            let parent = self.current_scope();
            let mut scope = parent.cloned().unwrap_or_default();
            let items: Vec<&Item> = block
                .stmts
                .iter()
                .filter_map(|stmt| match stmt {
                    Stmt::Item(item) => Some(item),
                    _ => None,
                })
                .collect();
            apply_items_to_scope(&items, &mut scope, parent);
            self.scopes.push(scope);
            visit::visit_block(self, block);
            self.scopes.pop();
        } else {
            visit::visit_block(self, block);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let attrs = match stmt {
            Stmt::Local(local) => local.attrs.as_slice(),
            Stmt::Macro(stmt_macro) => stmt_macro.attrs.as_slice(),
            Stmt::Expr(expr, _) => expr_attrs(expr),
            Stmt::Item(_) => &[],
        };
        if !is_test_only_cfg(attrs) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if !is_test_only_cfg(expr_attrs(expr)) {
            visit::visit_expr(self, expr);
        }
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Some(scope) = self.current_scope()
            && is_blocking_io_call(call, scope)
        {
            self.count += 1;
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if let Some(scope) = self.current_scope() {
            self.count += count_blocking_io_calls_in_tokens(mac.tokens.clone(), scope);
        }
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        if !is_test_only_cfg(&field.attrs) {
            visit::visit_field_value(self, field);
        }
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if !is_test_only_cfg(&arm.attrs) {
            visit::visit_arm(self, arm);
        }
    }
}

fn collect_module_imports(items: &[Item], parent: Option<&BlockingIoImports>) -> BlockingIoImports {
    let mut scope = BlockingIoImports::default();
    let refs: Vec<&Item> = items.iter().collect();
    apply_items_to_scope(&refs, &mut scope, parent);
    scope
}

fn apply_items_to_scope(
    items: &[&Item],
    scope: &mut BlockingIoImports,
    parent: Option<&BlockingIoImports>,
) {
    for globs_only in [true, false] {
        for item in items {
            if let Item::Use(item_use) = item
                && !is_test_only_cfg(&item_use.attrs)
            {
                let mut prefix = Vec::new();
                collect_use_tree(&mut prefix, &item_use.tree, scope, parent, globs_only);
            }
        }
    }
    for item in items {
        if is_test_only_cfg(item_attrs(item)) {
            continue;
        }
        match item {
            Item::Fn(item_fn) => {
                scope.fs_fns.remove(&item_fn.sig.ident.to_string());
            }
            Item::Struct(node) => {
                let name = node.ident.to_string();
                scope.fs_types.remove(&name);
                scope.command_types.remove(&name);
            }
            Item::Enum(node) => {
                let name = node.ident.to_string();
                scope.fs_types.remove(&name);
                scope.command_types.remove(&name);
            }
            Item::Type(node) => {
                let name = node.ident.to_string();
                scope.fs_types.remove(&name);
                scope.command_types.remove(&name);
            }
            Item::Mod(node) => {
                let name = node.ident.to_string();
                scope.fs_modules.remove(&name);
                scope.process_modules.remove(&name);
            }
            _ => {}
        }
    }
}

fn collect_use_tree(
    prefix: &mut Vec<String>,
    tree: &UseTree,
    scope: &mut BlockingIoImports,
    parent: Option<&BlockingIoImports>,
    globs_only: bool,
) {
    match tree {
        UseTree::Path(use_path) => {
            prefix.push(use_path.ident.to_string());
            collect_use_tree(prefix, &use_path.tree, scope, parent, globs_only);
            prefix.pop();
        }
        UseTree::Group(use_group) => {
            for item in &use_group.items {
                collect_use_tree(prefix, item, scope, parent, globs_only);
            }
        }
        UseTree::Name(use_name) if !globs_only => {
            record_use_binding(prefix, &use_name.ident.to_string(), None, scope, parent);
        }
        UseTree::Rename(use_rename) if !globs_only => {
            let alias = use_rename.rename.to_string();
            if alias != "_" {
                record_use_binding(
                    prefix,
                    &use_rename.ident.to_string(),
                    Some(&alias),
                    scope,
                    parent,
                );
            }
        }
        UseTree::Glob(_) if globs_only => apply_use_glob(prefix, scope, parent),
        _ => {}
    }
}

fn apply_use_glob(
    prefix: &[String],
    scope: &mut BlockingIoImports,
    parent: Option<&BlockingIoImports>,
) {
    match prefix {
        [root, module] if root == "std" && module == "fs" => {
            scope
                .fs_fns
                .extend(FS_FUNCTIONS.iter().map(|name| (*name).to_string()));
            for ty in ["File", "OpenOptions", "DirBuilder"] {
                scope.fs_types.insert(ty.to_string(), ty.to_string());
            }
        }
        [root, module] if root == "std" && module == "process" => {
            scope.command_types.insert("Command".to_string());
        }
        [root] if root == "std" => {
            scope.fs_modules.insert("fs".to_string());
            scope.process_modules.insert("process".to_string());
        }
        [root] if root == "super" => {
            if let Some(parent) = parent {
                scope.fs_modules.extend(parent.fs_modules.iter().cloned());
                scope
                    .process_modules
                    .extend(parent.process_modules.iter().cloned());
                for (key, value) in &parent.fs_types {
                    scope.fs_types.insert(key.clone(), value.clone());
                }
                scope
                    .command_types
                    .extend(parent.command_types.iter().cloned());
                scope.fs_fns.extend(parent.fs_fns.iter().cloned());
            }
        }
        _ => {}
    }
}

fn record_use_binding(
    prefix: &[String],
    orig: &str,
    alias: Option<&str>,
    scope: &mut BlockingIoImports,
    parent: Option<&BlockingIoImports>,
) {
    let bound = if orig == "self" {
        alias
            .or_else(|| prefix.last().map(String::as_str))
            .unwrap_or("self")
    } else {
        alias.unwrap_or(orig)
    };
    clear_binding(scope, bound);
    match prefix {
        [root] if root == "std" && orig == "fs" => {
            scope.fs_modules.insert(bound.to_string());
        }
        [root] if root == "std" && orig == "process" => {
            scope.process_modules.insert(bound.to_string());
        }
        [root, module] if root == "std" && module == "fs" => {
            if orig == "self" {
                scope.fs_modules.insert(bound.to_string());
            } else if is_fs_io_type(orig) {
                scope.fs_types.insert(bound.to_string(), orig.to_string());
            } else if is_fs_fn(orig) {
                scope.fs_fns.insert(bound.to_string());
            }
        }
        [root, module] if root == "std" && module == "process" => {
            if orig == "self" {
                scope.process_modules.insert(bound.to_string());
            } else if orig == "Command" {
                scope.command_types.insert(bound.to_string());
            }
        }
        [root] if root == "super" => {
            if let Some(parent) = parent {
                if parent.fs_modules.contains(orig) {
                    scope.fs_modules.insert(bound.to_string());
                }
                if parent.process_modules.contains(orig) {
                    scope.process_modules.insert(bound.to_string());
                }
                if let Some(ty) = parent.fs_types.get(orig) {
                    scope.fs_types.insert(bound.to_string(), ty.clone());
                }
                if parent.command_types.contains(orig) {
                    scope.command_types.insert(bound.to_string());
                }
                if parent.fs_fns.contains(orig) {
                    scope.fs_fns.insert(bound.to_string());
                }
            }
        }
        _ => {}
    }
}

fn clear_binding(scope: &mut BlockingIoImports, name: &str) {
    scope.fs_modules.remove(name);
    scope.process_modules.remove(name);
    scope.fs_types.remove(name);
    scope.command_types.remove(name);
    scope.fs_fns.remove(name);
}

fn is_blocking_io_call(call: &ExprCall, scope: &BlockingIoImports) -> bool {
    let Expr::Path(expr_path) = unwrap_expr(&call.func) else {
        return false;
    };
    if expr_path.qself.is_some() {
        return false;
    }
    let segments: Vec<String> = expr_path
        .path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    is_blocking_io_path(&segments, expr_path.path.leading_colon.is_some(), scope)
}

fn count_blocking_io_calls_in_tokens(tokens: TokenStream, scope: &BlockingIoImports) -> usize {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let mut count = 0;
    for (index, tree) in trees.iter().enumerate() {
        if let TokenTree::Group(group) = tree {
            count += count_blocking_io_calls_in_tokens(group.stream(), scope);
            continue;
        }
        let TokenTree::Ident(first_ident) = tree else {
            continue;
        };
        if index > 0 && is_punct_at(&trees, index - 1, '.') {
            continue;
        }
        let has_leading_colon = index >= 2 && is_double_colon_at(&trees, index - 2);
        if has_leading_colon && index >= 3 && is_path_predecessor(&trees[index - 3]) {
            continue;
        }
        let mut segments = vec![first_ident.to_string()];
        let mut cursor = index + 1;
        while is_double_colon_at(&trees, cursor) {
            match trees.get(cursor + 2) {
                Some(TokenTree::Ident(next_ident)) => {
                    segments.push(next_ident.to_string());
                    cursor += 3;
                }
                Some(TokenTree::Punct(punct)) if punct.as_char() == '<' => {
                    let Some(after) = skip_angle_generics(&trees, cursor + 2) else {
                        break;
                    };
                    cursor = after;
                    break;
                }
                _ => break,
            }
        }
        if matches!(
            trees.get(cursor),
            Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis
        ) && is_blocking_io_path(&segments, has_leading_colon, scope)
        {
            count += 1;
        }
    }
    count
}

fn is_blocking_io_path(
    segments: &[String],
    leading_colon: bool,
    scope: &BlockingIoImports,
) -> bool {
    match segments {
        [root, module, ty, assoc] => {
            root == "std"
                && ((module == "fs" && is_fs_io_type_call(ty, assoc))
                    || (module == "process" && ty == "Command" && assoc == "new"))
        }
        [root, module, func] => {
            if root == "std" && module == "fs" {
                true
            } else if !leading_colon {
                (scope.fs_modules.contains(root.as_str()) && is_fs_io_type_call(module, func))
                    || (scope.process_modules.contains(root.as_str())
                        && module == "Command"
                        && func == "new")
            } else {
                false
            }
        }
        [first, second] if !leading_colon => {
            scope.fs_modules.contains(first.as_str())
                || (scope.command_types.contains(first.as_str()) && second == "new")
                || scope
                    .fs_types
                    .get(first.as_str())
                    .is_some_and(|orig| is_fs_io_type_call(orig, second))
        }
        [func] if !leading_colon => scope.fs_fns.contains(func.as_str()),
        _ => false,
    }
}

fn is_fs_fn(name: &str) -> bool {
    FS_FUNCTIONS.contains(&name)
}

fn is_fs_io_type(name: &str) -> bool {
    matches!(name, "File" | "OpenOptions" | "DirBuilder")
}

fn is_fs_io_type_call(orig_type: &str, method: &str) -> bool {
    match orig_type {
        "File" => matches!(
            method,
            "open" | "create" | "create_new" | "options" | "open_buffered" | "create_buffered"
        ),
        "OpenOptions" | "DirBuilder" => method == "new",
        _ => false,
    }
}

fn evaluate_source_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        let allowed = baseline.get(rel).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{rel}: found {count} production blocking I/O call(s), baseline allows {allowed}"
            ));
        }
    }
    for (rel, &allowed) in baseline {
        let actual = current.get(rel).copied().unwrap_or(0);
        if actual < allowed {
            if actual == 0 {
                violations.push(format!(
                    "{rel}: stale baseline entry (baseline allows {allowed}, source has 0); remove from {BASELINE_REL_PATH}"
                ));
            } else {
                violations.push(format!(
                    "{rel}: stale baseline count (baseline allows {allowed}, source has {actual}); ratchet down to {actual} in {BASELINE_REL_PATH}"
                ));
            }
        }
    }
    violations
}
