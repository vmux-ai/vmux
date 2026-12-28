use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::support::{git, ratchet, workspace_index};

pub(super) fn sdk_crate_dirs(root: &Path) -> Vec<(String, PathBuf)> {
    let mut crates = Vec::new();
    let Ok(entries) = fs::read_dir(root.join("crates/sdk")) else {
        return crates;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() || !dir.join("Cargo.toml").is_file() {
            continue;
        }
        if let Some(name) = dir.file_name().and_then(|value| value.to_str()) {
            crates.push((name.to_string(), dir));
        }
    }
    crates.sort();
    crates
}

pub(super) fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(super) fn read_counts_baseline(path: &Path) -> BTreeMap<String, usize> {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    parse_sorted_counts(&text).unwrap_or_else(|error| panic!("invalid {}: {error}", path.display()))
}

pub(super) fn read_set_baseline(path: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    parse_sorted_set(&text).unwrap_or_else(|error| panic!("invalid {}: {error}", path.display()))
}

pub(super) fn parse_sorted_counts(content: &str) -> Result<BTreeMap<String, usize>, String> {
    ratchet::parse_sorted_counts(content, false, |key| {
        if key.contains('|') {
            return Err(format!("invalid baseline key `{key}`"));
        }
        Ok(())
    })
}

pub(super) fn parse_sorted_set(content: &str) -> Result<BTreeSet<String>, String> {
    ratchet::parse_sorted_entries(content, false, |_| Ok(()))
}

pub(super) fn evaluate_count_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
    baseline_rel: &str,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &actual) in current {
        match baseline.get(key).copied() {
            None => violations.push(format!("{key}: {actual} (not in {baseline_rel})")),
            Some(allowed) if actual > allowed => {
                violations.push(format!("{key}: grew from {allowed} to {actual}"))
            }
            Some(_) => {}
        }
    }
    violations
}

pub(super) fn evaluate_set_ratchet(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
    baseline_rel: &str,
) -> Vec<String> {
    current
        .difference(baseline)
        .map(|entry| format!("{entry} (not in {baseline_rel})"))
        .collect()
}

pub(super) fn evaluate_counts_baseline_growth(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Vec<String> {
    ratchet::evaluate_count_baseline_growth(current, base, false)
}

pub(super) fn evaluate_set_baseline_growth(
    current: &BTreeSet<String>,
    base: &BTreeSet<String>,
) -> Vec<String> {
    ratchet::evaluate_set_baseline_growth(current, base, false)
}

pub(super) fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let index = workspace_index();
    if root == index.root() {
        return index.load_base_file(rel);
    }
    let base_ref = git::resolve_merge_base(root);
    git::read_git_blob(root, &base_ref, rel)
}

pub(super) fn assert_counts_baseline_shrink_only(root: &Path, rel: &str) {
    let current = read_counts_baseline(&root.join(rel));
    if let Some(base_text) = load_base_file(root, rel) {
        let base = parse_sorted_counts(&base_text)
            .unwrap_or_else(|error| panic!("invalid base {rel}: {error}"));
        let growth = evaluate_counts_baseline_growth(&current, &base);
        assert!(
            growth.is_empty(),
            "do not add or increase entries in {rel}; this baseline is shrink-only:\n{}",
            growth.join("\n")
        );
    }
}

pub(super) fn assert_set_baseline_shrink_only(root: &Path, rel: &str) {
    let current = read_set_baseline(&root.join(rel));
    if let Some(base_text) = load_base_file(root, rel) {
        let base = parse_sorted_set(&base_text)
            .unwrap_or_else(|error| panic!("invalid base {rel}: {error}"));
        let growth = evaluate_set_baseline_growth(&current, &base);
        assert!(
            growth.is_empty(),
            "do not add entries to {rel}; this baseline is shrink-only:\n{}",
            growth.join("\n")
        );
    }
}

#[test]
fn ratchet_baseline_rejects_growth_and_allows_shrink() {
    let counts_base = parse_sorted_counts("vmux_a|3\nvmux_b|1\n").expect("valid counts");
    assert!(parse_sorted_counts("vmux_b|1\nvmux_a|2\n").is_err());
    assert!(parse_sorted_counts("vmux_a|0\n").is_err());

    let grown_counts = BTreeMap::from([
        ("vmux_a".to_string(), 4),
        ("vmux_b".to_string(), 1),
        ("vmux_c".to_string(), 1),
    ]);
    assert_eq!(
        evaluate_count_ratchet(&grown_counts, &counts_base, "test.baseline").len(),
        2
    );
    assert_eq!(
        evaluate_counts_baseline_growth(&grown_counts, &counts_base).len(),
        2
    );

    let shrunk_counts = BTreeMap::from([("vmux_a".to_string(), 2)]);
    assert!(evaluate_count_ratchet(&shrunk_counts, &counts_base, "test.baseline").is_empty());
    assert!(evaluate_counts_baseline_growth(&shrunk_counts, &counts_base).is_empty());

    let set_base = parse_sorted_set("a|X\nb|Y\n").expect("valid set");
    assert!(parse_sorted_set("b|Y\na|X\n").is_err());

    let grown_set = BTreeSet::from(["a|X".to_string(), "c|Z".to_string()]);
    assert_eq!(
        evaluate_set_ratchet(&grown_set, &set_base, "test.baseline"),
        vec!["c|Z (not in test.baseline)".to_string()]
    );
    assert_eq!(
        evaluate_set_baseline_growth(&grown_set, &set_base),
        vec!["c|Z: new baseline entry".to_string()]
    );

    let shrunk_set = BTreeSet::from(["a|X".to_string()]);
    assert!(evaluate_set_ratchet(&shrunk_set, &set_base, "test.baseline").is_empty());
    assert!(evaluate_set_baseline_growth(&shrunk_set, &set_base).is_empty());
}
