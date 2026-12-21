use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Expr, ExprLit, Lit, Meta, Token};

use super::Workspace;

const BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/cargo_capability_gates.baseline";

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

    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "any_ios_macos" => Ok(Self::AnyIosMacos),
            "not_ios" => Ok(Self::NotIos),
            _ => Err(format!(
                "unknown gate kind `{raw}` (expected `any_ios_macos` or `not_ios`)"
            )),
        }
    }
}

#[test]
fn cargo_manifests_do_not_add_forbidden_os_capability_gates() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid cargo_capability_gates.baseline");
    let current = collect_workspace_cargo_capability_gates(&root);
    let violations = evaluate_manifest_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "new `[target.'cfg(not(target_os = \"ios\"))']` or `[target.'cfg(any(target_os = \"ios\", target_os = \"macos\"))']` dependency gates in Cargo.toml are forbidden (VMX-983); select capabilities via `host`/`ui`/`cef`/`mobile` Cargo features instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn cargo_capability_gates_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid cargo_capability_gates.baseline");

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base cargo_capability_gates.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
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
        count_forbidden_target_gates(flagged_manifest).expect("parse flagged manifest");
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
    let clean_counts = count_forbidden_target_gates(clean_manifest).expect("parse clean manifest");
    assert!(clean_counts.is_empty());
}

#[test]
fn cargo_capability_gates_ratchet_allows_shrinking_and_rejects_growth() {
    let baseline = parse_baseline(
        "crates/a/Cargo.toml|any_ios_macos|1\ncrates/a/Cargo.toml|not_ios|2\ncrates/b/Cargo.toml|not_ios|1\n",
    )
    .expect("valid baseline");

    let shrunk_current =
        BTreeMap::from([(("crates/a/Cargo.toml".to_string(), GateKind::NotIos), 1)]);
    assert!(evaluate_manifest_ratchet(&shrunk_current, &baseline).is_empty());

    let grown_current = BTreeMap::from([
        (("crates/a/Cargo.toml".to_string(), GateKind::NotIos), 3),
        (
            ("crates/c/Cargo.toml".to_string(), GateKind::AnyIosMacos),
            1,
        ),
    ]);
    let violations = evaluate_manifest_ratchet(&grown_current, &baseline);
    assert_eq!(violations.len(), 2);
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/a/Cargo.toml") && v.contains("not_ios"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/c/Cargo.toml") && v.contains("any_ios_macos"))
    );

    let shrunk_baseline =
        parse_baseline("crates/a/Cargo.toml|not_ios|1\n").expect("valid shrunk baseline");
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/a/Cargo.toml|any_ios_macos|1\ncrates/a/Cargo.toml|not_ios|3\ncrates/b/Cargo.toml|not_ios|1\ncrates/c/Cargo.toml|not_ios|1\n",
    )
    .expect("valid grown baseline");
    let growth = evaluate_baseline_growth(&grown_baseline, &baseline);
    assert_eq!(growth.len(), 2);

    assert!(
        parse_baseline("crates/b/Cargo.toml|not_ios|1\ncrates/a/Cargo.toml|not_ios|1\n").is_err()
    );
    assert!(
        parse_baseline("crates/a/Cargo.toml|not_ios|1\ncrates/a/Cargo.toml|any_ios_macos|1\n")
            .is_err()
    );
    assert!(
        parse_baseline("crates/a/Cargo.toml|not_ios|1\ncrates/a/Cargo.toml|not_ios|1\n").is_err()
    );
    assert!(parse_baseline("crates/a/Cargo.toml|not_ios|0\n").is_err());
    assert!(parse_baseline("crates/a/Cargo.toml|unknown|1\n").is_err());
    assert!(parse_baseline("crates/a/Cargo.toml|1\n").is_err());
    assert!(parse_baseline("crates/a/Cargo.toml|not_ios|1|extra\n").is_err());
}

fn collect_workspace_cargo_capability_gates(root: &Path) -> BTreeMap<(String, GateKind), usize> {
    let mut manifests = Vec::new();
    collect_manifests(&root.join("crates"), &mut manifests);
    manifests.sort();

    let mut counts = BTreeMap::new();
    for manifest_path in manifests {
        let rel = manifest_path
            .strip_prefix(root)
            .unwrap_or(&manifest_path)
            .to_string_lossy()
            .replace('\\', "/");
        let content = fs::read_to_string(&manifest_path).unwrap_or_else(|error| {
            panic!("failed to read {rel}: {error}");
        });
        let manifest_counts = count_forbidden_target_gates(&content).unwrap_or_else(|error| {
            panic!("failed to parse {rel}: {error}");
        });
        for (kind, count) in manifest_counts {
            if count > 0 {
                counts.insert((rel.clone(), kind), count);
            }
        }
    }
    counts
}

fn collect_manifests(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "patches") {
                continue;
            }
            collect_manifests(&path, out);
        } else if name == "Cargo.toml" {
            out.push(path);
        }
    }
}

fn count_forbidden_target_gates(content: &str) -> Result<BTreeMap<GateKind, usize>, String> {
    let table =
        toml::from_str::<toml::Table>(content).map_err(|error| format!("invalid TOML: {error}"))?;
    let mut counts = BTreeMap::new();
    let Some(targets) = table.get("target").and_then(toml::Value::as_table) else {
        return Ok(counts);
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
    Ok(counts)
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

fn evaluate_manifest_ratchet(
    current: &BTreeMap<(String, GateKind), usize>,
    baseline: &BTreeMap<(String, GateKind), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        let allowed = baseline.get(key).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{} [{}]: found {count} forbidden target gate table(s), baseline allows {allowed}",
                key.0,
                key.1.as_str()
            ));
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<(String, GateKind), usize>,
    base: &BTreeMap<(String, GateKind), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        match base.get(key).copied() {
            None => violations.push(format!(
                "{} [{}]: new baseline entry (count {count})",
                key.0,
                key.1.as_str()
            )),
            Some(base_count) if count > base_count => violations.push(format!(
                "{} [{}]: baseline count increased from {base_count} to {count}",
                key.0,
                key.1.as_str()
            )),
            Some(_) => {}
        }
    }
    violations
}

fn parse_baseline(content: &str) -> Result<BTreeMap<(String, GateKind), usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<(&str, GateKind)> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts[0].is_empty() {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<gate_kind>|<count>`)",
                index + 1
            ));
        }
        let path = parts[0];
        let kind = GateKind::parse(parts[1])
            .map_err(|error| format!("line {}: {error} in `{line}`", index + 1))?;
        let count: usize = parts[2].parse().map_err(|_| {
            format!(
                "line {}: invalid count `{}` in `{line}`",
                index + 1,
                parts[2]
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{path}|{}`",
                index + 1,
                kind.as_str()
            ));
        }
        if let Some(prev) = previous
            && (path, kind) <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{path}|{}` after `{}|{}`)",
                index + 1,
                kind.as_str(),
                prev.0,
                prev.1.as_str()
            ));
        }
        previous = Some((path, kind));
        entries.insert((path.to_string(), kind), count);
    }
    Ok(entries)
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if output.status.success() {
        return String::from_utf8(output.stdout).ok();
    }
    None
}

fn resolve_base_ref(root: &Path) -> String {
    Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"))
}
