use std::collections::BTreeMap;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Expr, ExprLit, Lit, Meta, Token};

use super::support::workspace_index;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GateKind {
    AnyIosMacos,
    NotIos,
}

impl GateKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::AnyIosMacos => "any_ios_macos",
            Self::NotIos => "not_ios",
        }
    }
}

#[test]
fn cargo_manifests_do_not_add_forbidden_os_capability_gates() {
    let violations: Vec<String> = collect_workspace_cargo_capability_gates()
        .into_iter()
        .map(|((rel, kind), count)| {
            format!(
                "{rel} [{}]: found {count} forbidden target gate table(s)",
                kind.as_str()
            )
        })
        .collect();

    assert!(
        violations.is_empty(),
        "new `[target.'cfg(not(target_os = \"ios\"))']` or `[target.'cfg(any(target_os = \"ios\", target_os = \"macos\"))']` dependency gates in Cargo.toml are forbidden (VMX-983); select capabilities via `host`/`ui`/`cef`/`mobile` Cargo features instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn cargo_capability_gates_detects_forbidden_targets_and_ignores_valid_os_gates() {
    let flagged_manifest = r#"
[package]
name = "vmux_sample"

[target.'cfg(not(target_os = "ios"))'.dependencies]
foo = "1"

[target.'cfg(not(target_os = "ios"))'.dev-dependencies]
bar = "1"

[target.'cfg(all(unix, not(target_os = "ios")))'.build-dependencies]
baz = "1"

[target.'cfg(any(target_os = "ios", target_os = "macos"))'.dependencies]
ui_apple = "1"

[target."cfg(any(target_os = \"macos\", target_os = \"ios\"))".dev-dependencies.extra]
version = "1"
"#;
    let flagged_counts =
        count_forbidden_target_gates_str(flagged_manifest).expect("parse flagged manifest");
    assert_eq!(
        flagged_counts,
        BTreeMap::from([(GateKind::AnyIosMacos, 2), (GateKind::NotIos, 3)])
    );

    let clean_manifest = r#"
[package]
name = "vmux_clean"

[target.'cfg(target_os = "macos")'.dependencies]
objc2 = "0.6"

[target.'cfg(target_os = "windows")'.dependencies]
windows-sys = "0.59"

[target.'cfg(target_os = "linux")'.dependencies]
x11rb = "0.13"

[target.'cfg(target_os = "ios")'.dependencies]
objc2-ui-kit = "0.3"

[target.'cfg(target_os = "android")'.dependencies]
jni = "0.21"

[target.'cfg(unix)'.dependencies]
libc = "0.2"

[target.'cfg(any(target_os = "macos", target_os = "windows"))'.dependencies]
desktop_ffi = "1"

[target.'cfg(all(target_os = "macos", target_arch = "aarch64"))'.dependencies]
apple_silicon = "1"

[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
tokio = "1"

[target.'cfg(not(target_family = "wasm"))'.dependencies]
time = "0.3"

[target.x86_64-unknown-linux-gnu.dependencies]
linux_triple = "1"
"#;
    let clean_counts =
        count_forbidden_target_gates_str(clean_manifest).expect("parse clean manifest");
    assert!(clean_counts.is_empty());
}

fn collect_workspace_cargo_capability_gates() -> BTreeMap<(String, GateKind), usize> {
    let mut counts = BTreeMap::new();
    for manifest in workspace_index().manifests() {
        for (kind, count) in count_forbidden_target_gates(&manifest.table) {
            if count > 0 {
                counts.insert((manifest.rel_path.clone(), kind), count);
            }
        }
    }
    counts
}

fn count_forbidden_target_gates_str(content: &str) -> Result<BTreeMap<GateKind, usize>, String> {
    let table =
        toml::from_str::<toml::Table>(content).map_err(|error| format!("invalid TOML: {error}"))?;
    Ok(count_forbidden_target_gates(&table))
}

fn count_forbidden_target_gates(table: &toml::Table) -> BTreeMap<GateKind, usize> {
    let mut counts = BTreeMap::new();
    let Some(targets) = table.get("target").and_then(toml::Value::as_table) else {
        return counts;
    };
    for (target_spec, target_value) in targets {
        let Some(target_table) = target_value.as_table() else {
            continue;
        };
        let section_count = ["dependencies", "dev-dependencies", "build-dependencies"]
            .iter()
            .filter(|section| {
                target_table
                    .get(**section)
                    .and_then(toml::Value::as_table)
                    .is_some()
            })
            .count();
        if section_count == 0 {
            continue;
        }
        for kind in classify_target_cfg(target_spec) {
            *counts.entry(kind).or_insert(0) += section_count;
        }
    }
    counts
}

fn classify_target_cfg(target_spec: &str) -> Vec<GateKind> {
    let Ok(Meta::List(list)) = syn::parse_str::<Meta>(target_spec) else {
        return Vec::new();
    };
    if !list.path.is_ident("cfg") {
        return Vec::new();
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens) else {
        return Vec::new();
    };
    let mut kinds = Vec::new();
    if items.iter().any(meta_has_any_ios_macos) {
        kinds.push(GateKind::AnyIosMacos);
    }
    if items.iter().any(meta_has_not_ios) {
        kinds.push(GateKind::NotIos);
    }
    kinds
}

fn meta_has_not_ios(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("not") {
        if items.len() == 1 && is_target_os(&items[0], "ios") {
            return true;
        }
        return items.iter().any(meta_has_not_ios);
    }
    if list.path.is_ident("all") || list.path.is_ident("any") {
        return items.iter().any(meta_has_not_ios);
    }
    false
}

fn meta_has_any_ios_macos(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("any") {
        let has_ios = items.iter().any(|item| is_target_os(item, "ios"));
        let has_macos = items.iter().any(|item| is_target_os(item, "macos"));
        if has_ios && has_macos {
            return true;
        }
        return items.iter().any(meta_has_any_ios_macos);
    }
    if list.path.is_ident("all") || list.path.is_ident("not") {
        return items.iter().any(meta_has_any_ios_macos);
    }
    false
}

fn is_target_os(meta: &Meta, expected: &str) -> bool {
    let Meta::NameValue(nv) = meta else {
        return false;
    };
    if !nv.path.is_ident("target_os") {
        return false;
    }
    matches!(
        &nv.value,
        Expr::Lit(ExprLit {
            lit: Lit::Str(lit),
            ..
        }) if lit.value() == expected
    )
}
