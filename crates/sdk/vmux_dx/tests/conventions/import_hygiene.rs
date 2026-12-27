use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use syn::visit::{self, Visit};
use syn::{Attribute, Block, File, Item, ItemExternCrate, ItemUse, Stmt, UseTree};

use super::{Workspace, walk};

const DEEP_PATHS_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/inline_qualified_paths.baseline";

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
fn inline_paths_do_not_reference_prelude() {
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
            let rel = relative_path(&workspace, path);
            collect_inline_prelude_paths(&rel, &file, &mut violations);
        });
    }

    assert!(
        violations.is_empty(),
        "do not write inline `::prelude::` paths; import items at module top instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn deep_inline_qualified_paths_do_not_grow() {
    let workspace = Workspace::current().0;
    let baseline = read_deep_paths_baseline(&workspace.join(DEEP_PATHS_BASELINE_REL_PATH));
    let current = collect_workspace_deep_inline_paths(&workspace);
    let violations = evaluate_deep_paths_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "do not add deep inline qualified paths (`a::b::Item`, >= 2 named module segments) above {DEEP_PATHS_BASELINE_REL_PATH}; import the item or its immediate parent module at module top:\n{}",
        violations.join("\n")
    );
}

#[test]
fn inline_qualified_paths_baseline_is_sorted_valid_and_does_not_grow() {
    let workspace = Workspace::current().0;
    let current = read_deep_paths_baseline(&workspace.join(DEEP_PATHS_BASELINE_REL_PATH));
    if let Some(base_text) = load_base_file(&workspace, DEEP_PATHS_BASELINE_REL_PATH) {
        let base = parse_deep_paths_baseline(&base_text)
            .expect("valid base inline_qualified_paths.baseline");
        let growth = evaluate_deep_paths_baseline_growth(&current, &base);
        assert!(
            growth.is_empty(),
            "do not add or increase entries in {DEEP_PATHS_BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            growth.join("\n")
        );
    }
}

#[test]
fn inline_prelude_path_detection_ignores_use_and_attributes() {
    let file = syn::parse_file(
        r#"
        use bevy::prelude::*;
        use crate::prelude::Widget;

        #[derive(bevy_ecs::prelude::Component)]
        #[require(moonshine_save::prelude::Save)]
        struct Thing;

        fn ok() {
            let prelude = 1usize;
            let _ = prelude;
            let _ = format!("bevy::prelude::App");
        }

        fn bad(_app: &mut vmux_sdk::prelude::App) {
            let _ = prelude::Widget;
            let _ = vmux_cef::prelude::IpcPlugin;
            let _ = bevy_ecs::prelude::Query::<bevy_ecs::prelude::Entity>::default();
        }
        "#,
    )
    .unwrap();

    let mut violations = Vec::new();
    collect_inline_prelude_paths("crates/example/src/lib.rs", &file, &mut violations);
    assert_eq!(violations.len(), 5, "{violations:?}");
    assert!(
        violations
            .iter()
            .any(|v| v.contains("vmux_sdk::prelude::App"))
    );
    assert!(violations.iter().any(|v| v.contains("prelude::Widget")));
    assert!(
        violations
            .iter()
            .any(|v| v.contains("vmux_cef::prelude::IpcPlugin"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("bevy_ecs::prelude::Query"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("bevy_ecs::prelude::Entity"))
    );
}

#[test]
fn deep_inline_qualified_path_detection_matches_named_module_segment_rule() {
    let file = syn::parse_file(
        r#"
        use std::fs;
        use std::io;

        #[derive(serde::Deserialize)]
        #[vmux_api::ui_event]
        struct Allowed {
            a: io::Result<String>,
            b: crate::Bar,
            c: crate::foo::Bar,
            d: super::super::Foo,
            e: super::super::foo::Bar,
        }

        fn allowed() {
            let _ = fs::read_to_string("a");
            let _ = Type::ASSOC;
            let _ = Enum::Variant::sub();
            let _ = foo::Type::method();
            let _ = crate::Foo::bar();
            let _ = quote::quote! { std::collections::HashMap::new() };
        }

        fn deep() {
            let _: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            let _ = std::fs::read_to_string("a");
            let _ = bevy::winit::WinitPlugin::default();
            let _ = crate::a::b::Baz;
            let _ = super::a::b::Qux;
        }
        "#,
    )
    .unwrap();

    let paths = collect_deep_inline_paths(&file);
    assert_eq!(
        paths,
        vec![
            "std::collections::HashMap",
            "std::collections::HashMap::new",
            "std::fs::read_to_string",
            "bevy::winit::WinitPlugin::default",
            "crate::a::b::Baz",
            "super::a::b::Qux",
        ]
    );
}

#[test]
fn deep_inline_qualified_paths_ratchet_rejects_growth_and_allows_shrink() {
    let base = parse_deep_paths_baseline("crates/product/vmux_a/src/f.rs|2\nwebsite/src/g.rs|1\n")
        .expect("valid baseline");
    assert!(evaluate_deep_paths_ratchet(&base, &base).is_empty());

    let grown = BTreeMap::from([
        ("crates/product/vmux_a/src/f.rs".to_string(), 3),
        ("crates/sdk/vmux_b/src/h.rs".to_string(), 1),
        ("website/src/g.rs".to_string(), 1),
    ]);
    assert_eq!(evaluate_deep_paths_ratchet(&grown, &base).len(), 2);

    let shrunk = BTreeMap::from([("crates/product/vmux_a/src/f.rs".to_string(), 1)]);
    assert!(evaluate_deep_paths_ratchet(&shrunk, &base).is_empty());

    let shrunk_base = parse_deep_paths_baseline("crates/product/vmux_a/src/f.rs|1\n").unwrap();
    assert!(evaluate_deep_paths_ratchet(&shrunk, &shrunk_base).is_empty());
    assert!(evaluate_deep_paths_baseline_growth(&shrunk_base, &base).is_empty());

    let grown_base = parse_deep_paths_baseline(
        "crates/product/vmux_a/src/f.rs|3\ncrates/sdk/vmux_b/src/h.rs|1\nwebsite/src/g.rs|1\n",
    )
    .unwrap();
    assert_eq!(
        evaluate_deep_paths_baseline_growth(&grown_base, &base).len(),
        2
    );

    let promoted =
        parse_deep_paths_baseline("crates/sdk/vmux_a/src/f.rs|2\nwebsite/src/g.rs|1\n").unwrap();
    assert!(evaluate_deep_paths_baseline_growth(&promoted, &base).is_empty());

    for invalid in [
        "website/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n",
        "crates/sdk/vmux_a/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n",
        "crates/sdk/vmux_a/src/a.rs|0\n",
        "scripts/a.rs|1\n",
        "crates/sdk/vmux_a/src/a.rs\n",
    ] {
        assert!(parse_deep_paths_baseline(invalid).is_err(), "{invalid}");
    }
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

#[derive(Default)]
struct QualifiedPaths(Vec<Vec<String>>);

impl<'ast> Visit<'ast> for QualifiedPaths {
    fn visit_item_mod(&mut self, _module: &'ast syn::ItemMod) {}

    fn visit_item_use(&mut self, _item: &'ast ItemUse) {}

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

fn relative_path(workspace: &Path, path: &Path) -> String {
    path.strip_prefix(workspace)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn collect_inline_prelude_paths(rel: &str, file: &File, violations: &mut Vec<String>) {
    let mut visitor = InlinePreludePaths { rel, violations };
    visitor.visit_file(file);
}

struct InlinePreludePaths<'a> {
    rel: &'a str,
    violations: &'a mut Vec<String>,
}

impl<'ast> Visit<'ast> for InlinePreludePaths<'_> {
    fn visit_attribute(&mut self, _attr: &'ast Attribute) {}

    fn visit_item_extern_crate(&mut self, _item: &'ast ItemExternCrate) {}

    fn visit_item_use(&mut self, _item: &'ast ItemUse) {}

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if references_prelude(path) {
            self.violations.push(format!(
                "{}:{}: inline path references `prelude`: `{}`",
                self.rel,
                path_line(path),
                format_path(path),
            ));
        }
        visit::visit_path(self, path);
    }
}

fn references_prelude(path: &syn::Path) -> bool {
    let prefix_len = path.segments.len().saturating_sub(1);
    path.segments
        .iter()
        .take(prefix_len)
        .any(|segment| segment.ident == "prelude")
}

fn collect_workspace_deep_inline_paths(workspace: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for root in [workspace.join("crates"), workspace.join("website")] {
        walk(&root, &mut |path, source| {
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            let count = collect_deep_inline_paths(&file).len();
            if count > 0 {
                counts.insert(relative_path(workspace, path), count);
            }
        });
    }
    counts
}

fn collect_deep_inline_paths(file: &File) -> Vec<String> {
    let mut visitor = DeepInlinePaths::default();
    visitor.visit_file(file);
    visitor.0
}

#[derive(Default)]
struct DeepInlinePaths(Vec<String>);

impl<'ast> Visit<'ast> for DeepInlinePaths {
    fn visit_attribute(&mut self, _attr: &'ast Attribute) {}

    fn visit_item_extern_crate(&mut self, _item: &'ast ItemExternCrate) {}

    fn visit_item_use(&mut self, _item: &'ast ItemUse) {}

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if is_deep_inline_path(path) {
            self.0.push(format_path(path));
        }
        visit::visit_path(self, path);
    }
}

fn is_deep_inline_path(path: &syn::Path) -> bool {
    let len = path.segments.len();
    if len < 3 {
        return false;
    }
    let mut named_module_segments = 0usize;
    for segment in path.segments.iter().take(len - 1) {
        if !segment.arguments.is_empty() {
            break;
        }
        let raw = segment.ident.to_string();
        let ident = raw.strip_prefix("r#").unwrap_or(&raw);
        if !ident.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
            break;
        }
        if !matches!(ident, "self" | "super" | "crate") {
            named_module_segments += 1;
            if named_module_segments >= 2 {
                return true;
            }
        }
    }
    false
}

fn path_line(path: &syn::Path) -> usize {
    path.segments
        .first()
        .map_or(1, |segment| segment.ident.span().start().line)
}

fn format_path(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

fn evaluate_deep_paths_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &actual) in current {
        match baseline.get(rel).copied() {
            None => violations.push(format!(
                "{rel}: {actual} deep inline qualified path(s) (not in {DEEP_PATHS_BASELINE_REL_PATH})"
            )),
            Some(allowed) if actual > allowed => violations.push(format!(
                "{rel}: deep inline qualified paths grew from {allowed} to {actual}"
            )),
            Some(_) => {}
        }
    }
    violations
}

fn evaluate_deep_paths_baseline_growth(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        match lookup_base_entry(rel, current, base) {
            None => violations.push(format!("{rel}: new baseline entry (count {count})")),
            Some(base_count) if count > base_count => violations.push(format!(
                "{rel}: baseline count increased from {base_count} to {count}"
            )),
            Some(_) => {}
        }
    }
    violations
}

fn lookup_base_entry(
    key: &str,
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Option<usize> {
    if let Some(&count) = base.get(key) {
        return Some(count);
    }
    if let Some(rest) = key.strip_prefix("crates/sdk/") {
        for old_prefix in ["crates/product/", "crates/product/feature/"] {
            let old_key = format!("{old_prefix}{rest}");
            if !current.contains_key(&old_key)
                && let Some(&count) = base.get(&old_key)
            {
                return Some(count);
            }
        }
    }
    if let Some(rest) = key.strip_prefix("crates/product/app/") {
        let old_key = format!("crates/product/{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    None
}

fn read_deep_paths_baseline(path: &Path) -> BTreeMap<String, usize> {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    parse_deep_paths_baseline(&text)
        .unwrap_or_else(|error| panic!("invalid {}: {error}", path.display()))
}

fn parse_deep_paths_baseline(content: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let line_no = index + 1;
        let Some((path, count_str)) = line.split_once('|') else {
            return Err(format!("line {line_no}: invalid baseline entry `{line}`"));
        };
        if !(path.starts_with("crates/") || path.starts_with("website/"))
            || !path.ends_with(".rs")
            || count_str.contains('|')
        {
            return Err(format!("line {line_no}: invalid baseline entry `{line}`"));
        }
        let count: usize = count_str
            .parse()
            .map_err(|_| format!("line {line_no}: invalid count `{count_str}`"))?;
        if count == 0 {
            return Err(format!("line {line_no}: count must be > 0 for `{path}`"));
        }
        if let Some(prev) = previous
            && path <= prev
        {
            return Err(format!("line {line_no}: unsorted `{path}` after `{prev}`"));
        }
        previous = Some(path);
        entries.insert(path.to_string(), count);
    }
    Ok(entries)
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"));
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).ok())
        .flatten()
}
