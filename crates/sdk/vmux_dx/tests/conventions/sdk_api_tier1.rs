use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use proc_macro2::{TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprLit, File, ItemStruct, Lit, Macro, Meta, Token};

use super::ratchet_baseline::{evaluate_set_ratchet, relative_path, sdk_crate_dirs};
use super::{Workspace, walk};

const ALLOWED_THREE_WORD_CRATES: &[&str] = &[];

#[test]
fn sdk_no_desktop_feature_or_plugin() {
    let root = Workspace::current().0;
    let mut violations = Vec::new();
    let mut crate_dirs = sdk_crate_dirs(&root)
        .into_iter()
        .filter(|(name, _)| name != "vmux_sdk")
        .map(|(_, dir)| dir)
        .collect::<Vec<_>>();
    if let Ok(entries) = fs::read_dir(root.join("crates/product")) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if dir.is_dir()
                && dir.join("Cargo.toml").is_file()
                && !matches!(
                    dir.file_name().and_then(|name| name.to_str()),
                    Some("vmux_app" | "vmux_contract")
                )
            {
                crate_dirs.push(dir);
            }
        }
    }
    crate_dirs.sort();

    for dir in crate_dirs {
        let manifest_path = dir.join("Cargo.toml");
        if let Ok(content) = fs::read_to_string(&manifest_path) {
            let rel = relative_path(&root, &manifest_path);
            violations.extend(audit_desktop_manifest(&rel, &content));
        }
        for sub in ["src", "tests"] {
            let sub_dir = dir.join(sub);
            if !sub_dir.is_dir() {
                continue;
            }
            walk(&sub_dir, &mut |path, source| {
                let Ok(file) = syn::parse_file(source) else {
                    return;
                };
                let rel = relative_path(&root, path);
                violations.extend(audit_desktop_source(&rel, &file));
            });
        }
    }

    assert!(
        violations.is_empty(),
        "SDK crates (except vmux_sdk) and feature crates must not define or gate on `feature = \"desktop\"` or `*DesktopPlugin`; use `ui` instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn crate_name_max_two_words() {
    let root = Workspace::current().0;
    let actual = collect_long_crate_names(&root.join("crates"));
    let allowed = ALLOWED_THREE_WORD_CRATES
        .iter()
        .map(|name| (*name).to_string())
        .collect::<BTreeSet<_>>();
    assert_eq!(allowed.len(), ALLOWED_THREE_WORD_CRATES.len());

    let violations = evaluate_set_ratchet(&actual, &allowed, "ALLOWED_THREE_WORD_CRATES");
    assert!(
        violations.is_empty(),
        "crate package names must use at most two underscore-separated words (e.g. `vmux_<domain>`):\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_readme_required() {
    let root = Workspace::current().0;
    let missing = sdk_crate_dirs(&root)
        .into_iter()
        .filter(|(_, dir)| !dir.join("README.md").is_file())
        .map(|(name, _)| format!("crates/sdk/{name}/README.md"))
        .collect::<Vec<_>>();
    assert!(
        missing.is_empty(),
        "every crate in crates/sdk/ must include README.md:\n{}",
        missing.join("\n")
    );
}

fn audit_desktop_manifest(rel: &str, content: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let Ok(value) = toml::from_str::<toml::Value>(content) else {
        return violations;
    };
    if let Some(features) = value.get("features").and_then(toml::Value::as_table) {
        for (name, list) in features {
            if name == "desktop" {
                violations.push(format!("{rel}: defines forbidden feature `desktop`"));
            }
            if let Some(items) = list.as_array() {
                for item in items.iter().filter_map(toml::Value::as_str) {
                    if item == "desktop" || item.ends_with("/desktop") {
                        violations.push(format!(
                            "{rel}: feature `{name}` references forbidden `{item}`"
                        ));
                    }
                }
            }
        }
    }
    if let Some(deps) = value.get("dependencies").and_then(toml::Value::as_table) {
        for (dep, spec) in deps {
            if spec
                .get("features")
                .and_then(toml::Value::as_array)
                .is_some_and(|list| list.iter().any(|v| v.as_str() == Some("desktop")))
            {
                violations.push(format!(
                    "{rel}: dependency `{dep}` enables forbidden feature `desktop`"
                ));
            }
        }
    }
    violations
}

struct DesktopSourceVisitor<'a> {
    rel: &'a str,
    violations: Vec<String>,
}

impl<'ast> Visit<'ast> for DesktopSourceVisitor<'_> {
    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if (attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr"))
            && let Meta::List(list) = &attr.meta
            && tokens_have_desktop_feature(list.tokens.clone())
        {
            self.violations.push(format!(
                "{}: uses forbidden `feature = \"desktop\"` cfg",
                self.rel
            ));
        }
        visit::visit_attribute(self, attr);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if mac.path.is_ident("cfg") && tokens_have_desktop_feature(mac.tokens.clone()) {
            self.violations.push(format!(
                "{}: uses forbidden `cfg!(feature = \"desktop\")`",
                self.rel
            ));
        }
        visit::visit_macro(self, mac);
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        let name = item.ident.to_string();
        if name.ends_with("DesktopPlugin") {
            self.violations.push(format!(
                "{}: declares forbidden `*DesktopPlugin` `{name}`",
                self.rel
            ));
        }
        visit::visit_item_struct(self, item);
    }
}

fn audit_desktop_source(rel: &str, file: &File) -> Vec<String> {
    let mut visitor = DesktopSourceVisitor {
        rel,
        violations: Vec::new(),
    };
    visitor.visit_file(file);
    visitor.violations
}

fn tokens_have_desktop_feature(tokens: TokenStream) -> bool {
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    if let Ok(metas) = parser.parse2(tokens.clone()) {
        return metas.iter().any(meta_has_desktop_feature);
    }
    for tree in tokens {
        if let TokenTree::Group(group) = tree
            && tokens_have_desktop_feature(group.stream())
        {
            return true;
        }
    }
    false
}

fn meta_has_desktop_feature(meta: &Meta) -> bool {
    match meta {
        Meta::NameValue(nv) => {
            nv.path.is_ident("feature")
                && matches!(
                    &nv.value,
                    Expr::Lit(ExprLit {
                        lit: Lit::Str(value),
                        ..
                    }) if value.value() == "desktop"
                )
        }
        Meta::List(list) => tokens_have_desktop_feature(list.tokens.clone()),
        Meta::Path(_) => false,
    }
}

fn collect_long_crate_names(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return names;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|value| value.to_str()) == Some("target") {
                continue;
            }
            names.extend(collect_long_crate_names(&path));
        } else if path.file_name().and_then(|value| value.to_str()) == Some("Cargo.toml")
            && let Ok(content) = fs::read_to_string(&path)
            && let Some(name) = manifest_long_crate_name(&content)
        {
            names.insert(name);
        }
    }
    names
}

fn manifest_long_crate_name(content: &str) -> Option<String> {
    let value = toml::from_str::<toml::Value>(content).ok()?;
    let name = value
        .get("package")
        .and_then(|pkg| pkg.get("name"))
        .and_then(toml::Value::as_str)?;
    (name.split('_').count() >= 3).then(|| name.to_string())
}

#[test]
fn sdk_api_tier1_detectors_catch_violations_and_allow_clean_code() {
    let bad_manifest = "[package]\nname = \"vmux_foo_bar\"\n[features]\ndesktop = []\n";
    assert_eq!(
        manifest_long_crate_name(bad_manifest),
        Some("vmux_foo_bar".to_string())
    );
    assert_eq!(audit_desktop_manifest("Cargo.toml", bad_manifest).len(), 1);
    assert_eq!(
        manifest_long_crate_name("[package]\nname = \"vmux_foo\"\n"),
        None
    );

    let bad_src = syn::parse_file(
        r#"
        #[cfg(feature = "desktop")]
        pub struct FooDesktopPlugin;
        "#,
    )
    .expect("parse fixture");
    assert_eq!(audit_desktop_source("src/lib.rs", &bad_src).len(), 2);

    let clean_src = syn::parse_file(
        r#"
        #[cfg(feature = "ui")]
        pub struct FooPlugin;
        fn label() -> &'static str { "desktop" }
        "#,
    )
    .expect("parse clean fixture");
    assert!(audit_desktop_source("src/lib.rs", &clean_src).is_empty());
}
