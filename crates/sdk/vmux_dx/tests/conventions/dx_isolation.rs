use std::path::Path;
use std::process::Command;

use quote::ToTokens;
use syn::visit::{self, Visit};
use syn::{Attribute, Item, LitStr};

use super::Workspace;

const FORBIDDEN_DX_LITERALS: &[&str] = &[
    "vmux://",
    "website/public/",
    "vmux_desktop",
    "vmux_mobile",
    "vmux_browser",
    "bevy_cef",
    "vmux_cef",
    "vmux_vm",
];

#[test]
fn dx_production_sources_do_not_hardcode_product_routes_or_website_paths() {
    let root = Workspace::current().0;
    let dx_src = root.join("crates/sdk/vmux_dx/src");
    let mut violations = Vec::new();
    walk_dx_production_sources(&dx_src, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let found = collect_forbidden_literals(&file);
        if found.is_empty() {
            return;
        }
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let base_count = load_base_forbidden_count(&root, &rel);
        if let Some(error) = evaluate_dx_literals(&rel, &found, base_count) {
            violations.push(error);
        }
    });

    assert!(
        violations.is_empty(),
        "vmux_dx production sources must stay decoupled from product vmux:// routes and website/public/ asset paths (move product catalogs to RON/data files):\n{}",
        violations.join("\n")
    );
}

#[test]
fn dx_isolation_rejects_new_product_routes_and_website_paths_while_allowing_tests() {
    let bad = syn::parse_file(
        r#"
        fn route() -> &'static str { "vmux://sessions/" }
        fn output() -> &'static str { "website/public/vmux-demo.jpg" }
        #[cfg(test)]
        mod tests {
            fn fixture() -> &'static str { "vmux://sessions/" }
        }
        "#,
    )
    .unwrap();
    let found = collect_forbidden_literals(&bad);
    assert_eq!(found.len(), 2);
    assert!(evaluate_dx_literals("crates/sdk/vmux_dx/src/foo.rs", &found, 0).is_some());
    assert!(evaluate_dx_literals("crates/sdk/vmux_dx/src/foo.rs", &found, 2).is_none());
    assert!(evaluate_dx_literals("crates/sdk/vmux_dx/src/foo.rs", &found, 1).is_some());

    let clean = syn::parse_file(
        r#"
        const CATALOG: &str = "website/screenshots.ron";
        "#,
    )
    .unwrap();
    assert!(collect_forbidden_literals(&clean).is_empty());
}

fn evaluate_dx_literals(rel: &str, found: &[String], base_count: usize) -> Option<String> {
    if found.len() <= base_count {
        return None;
    }
    Some(format!(
        "{rel}: contains {} product/website literal(s) (baseline {base_count}): {}",
        found.len(),
        found.join(", ")
    ))
}

fn load_base_forbidden_count(root: &Path, rel: &str) -> usize {
    let output = Command::new("git")
        .args(["show", &format!("origin/main:{rel}")])
        .current_dir(root)
        .output()
        .ok();
    let Some(output) = output.filter(|out| out.status.success()) else {
        return 0;
    };
    let Ok(source) = String::from_utf8(output.stdout) else {
        return 0;
    };
    let Ok(file) = syn::parse_file(&source) else {
        return 0;
    };
    collect_forbidden_literals(&file).len()
}

fn collect_forbidden_literals(file: &syn::File) -> Vec<String> {
    let mut collector = ForbiddenLiteralCollector::default();
    for item in &file.items {
        if !is_cfg_test_item(item) {
            collector.visit_item(item);
        }
    }
    collector.found
}

#[derive(Default)]
struct ForbiddenLiteralCollector {
    found: Vec<String>,
}

impl<'ast> Visit<'ast> for ForbiddenLiteralCollector {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_cfg_test_item(item) {
            visit::visit_item(self, item);
        }
    }

    fn visit_lit_str(&mut self, literal: &'ast LitStr) {
        let value = literal.value();
        if FORBIDDEN_DX_LITERALS
            .iter()
            .any(|needle| value.contains(needle))
        {
            self.found.push(format!("{value:?}"));
        }
    }
}

fn is_cfg_test_item(item: &Item) -> bool {
    let attrs: &[Attribute] = match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => return false,
    };
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .to_token_stream()
                .to_string()
                .replace(' ', "")
                .contains("(test)")
    })
}

fn walk_dx_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "tests" | "benches" | "examples" | "lints") {
                continue;
            }
            walk_dx_production_sources(&path, root, visit_file);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs")
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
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
