use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use super::cross_file::resolve_owner_file;
use super::{
    ParsedFileImpls, Workspace, crate_dir_of, is_driver_source, parse_file_impls,
    parsed_crate_fixture, walk_production_sources,
};

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/unit_struct_impl.baseline";

#[test]
fn non_driver_unit_structs_do_not_add_inherent_methods() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid unit_struct_impl.baseline");
    let current = collect_workspace_unit_struct_impls(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "stateless unit structs (`struct Foo;`) outside src/driver.rs or src/driver/ must have 0 inherent methods (VMX-987); move behavior into private Bevy systems:\n{}",
        violations.join("\n")
    );
}

#[test]
fn unit_struct_impl_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid unit_struct_impl.baseline");

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base unit_struct_impl.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn unit_struct_impl_audit_rejects_even_single_method_bags_and_allows_const_only_or_driver() {
    let files = parsed_crate_fixture(&[
        (
            "crates/demo/src/dialog.rs",
            r#"
            struct FolderDialog;
            impl FolderDialog {
                fn pick() -> Option<String> {
                    None
                }
            }

            struct ConstOnly;
            impl ConstOnly {
                const TAG: &'static str = "ok";
            }

            #[cfg(test)]
            mod tests {
                struct TestUnit;
                impl TestUnit {
                    fn helper() {}
                }
            }
            "#,
        ),
        (
            "crates/demo/src/platform/macos.rs",
            r#"
            struct PanicHook;
            impl PanicHook {
                fn install() {}
            }
            "#,
        ),
        (
            "crates/demo/src/driver/legacy.rs",
            r#"
            struct LegacyDriver;
            impl LegacyDriver {
                fn run() {}
            }
            "#,
        ),
    ]);

    let counts = collect_crate_unit_struct_impls("crates/demo", &files);
    assert_eq!(
        counts,
        BTreeMap::from([
            (
                (
                    "crates/demo/src/dialog.rs".to_string(),
                    "FolderDialog".to_string(),
                ),
                1,
            ),
            (
                (
                    "crates/demo/src/platform/macos.rs".to_string(),
                    "PanicHook".to_string(),
                ),
                1,
            ),
        ])
    );
}

#[test]
fn unit_struct_impl_ratchet_allows_shrinking_and_rejects_growth() {
    let baseline = parse_baseline("crates/a/src/f.rs|Alpha|2\ncrates/b/src/f.rs|Beta|1\n")
        .expect("valid baseline");

    let shrunk = BTreeMap::from([(("crates/a/src/f.rs".to_string(), "Alpha".to_string()), 1)]);
    assert!(evaluate_source_ratchet(&shrunk, &baseline).is_empty());

    let grown = BTreeMap::from([
        (("crates/a/src/f.rs".to_string(), "Alpha".to_string()), 3),
        (("crates/c/src/f.rs".to_string(), "Gamma".to_string()), 1),
    ]);
    assert_eq!(evaluate_source_ratchet(&grown, &baseline).len(), 2);

    let shrunk_base = parse_baseline("crates/a/src/f.rs|Alpha|1\n").expect("valid shrunk");
    assert!(evaluate_baseline_growth(&shrunk_base, &baseline).is_empty());

    let grown_base = parse_baseline(
        "crates/a/src/f.rs|Alpha|3\ncrates/b/src/f.rs|Beta|1\ncrates/c/src/f.rs|Gamma|1\n",
    )
    .expect("valid grown");
    assert_eq!(evaluate_baseline_growth(&grown_base, &baseline).len(), 2);

    let promoted_base =
        parse_baseline("crates/b/src/f.rs|Beta|1\ncrates/product/vmux_demo/src/f.rs|Alpha|2\n")
            .expect("valid promoted base");
    let promoted =
        parse_baseline("crates/b/src/f.rs|Beta|1\ncrates/sdk/vmux_demo/src/f.rs|Alpha|2\n")
            .expect("valid promoted");
    assert!(evaluate_baseline_growth(&promoted, &promoted_base).is_empty());

    let promoted_grown =
        parse_baseline("crates/b/src/f.rs|Beta|1\ncrates/sdk/vmux_demo/src/f.rs|Alpha|3\n")
            .expect("valid promoted grown");
    assert_eq!(
        evaluate_baseline_growth(&promoted_grown, &promoted_base).len(),
        1
    );

    let promoted_duplicated = parse_baseline(
        "crates/b/src/f.rs|Beta|1\ncrates/product/vmux_demo/src/f.rs|Alpha|2\ncrates/sdk/vmux_demo/src/f.rs|Alpha|2\n",
    )
    .expect("valid promoted duplicated");
    assert_eq!(
        evaluate_baseline_growth(&promoted_duplicated, &promoted_base).len(),
        1
    );

    assert!(parse_baseline("crates/b/src/f.rs|B|1\ncrates/a/src/f.rs|A|1\n").is_err());
    assert!(parse_baseline("crates/a/src/f.rs|A|0\n").is_err());
    assert!(parse_baseline("crates/a/src/f.rs|A\n").is_err());
}

fn collect_workspace_unit_struct_impls(root: &Path) -> BTreeMap<(String, String), usize> {
    let mut crates: BTreeMap<String, BTreeMap<String, ParsedFileImpls>> = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let crate_dir = crate_dir_of(&rel);
        let parsed = parse_file_impls(&file, is_driver_source(rel_path));
        crates.entry(crate_dir).or_default().insert(rel, parsed);
    });

    let mut counts = BTreeMap::new();
    for (crate_dir, files) in &crates {
        counts.extend(collect_crate_unit_struct_impls(crate_dir, files));
    }
    counts
}

fn collect_crate_unit_struct_impls(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedFileImpls>,
) -> BTreeMap<(String, String), usize> {
    let mut defs_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut unit_owners: BTreeSet<(String, String)> = BTreeSet::new();
    for (rel, parsed) in files {
        for ty in &parsed.defined_types {
            defs_by_type
                .entry(ty.clone())
                .or_default()
                .insert(rel.clone());
        }
        for unit in &parsed.unit_structs {
            unit_owners.insert((rel.clone(), unit.clone()));
        }
    }

    let mut counts = BTreeMap::new();
    for (rel, parsed) in files {
        if parsed.is_driver {
            continue;
        }
        for (type_name, stat) in &parsed.impls {
            if stat.methods == 0 {
                continue;
            }
            let remote = parsed.explicit_remote.contains(type_name);
            let owner = resolve_owner_file(crate_dir, rel, type_name, remote, &defs_by_type);
            if !unit_owners.contains(&(owner.clone(), type_name.clone())) {
                continue;
            }
            *counts.entry((owner, type_name.clone())).or_insert(0) += stat.methods;
        }
    }
    counts
}

fn evaluate_source_ratchet(
    current: &BTreeMap<(String, String), usize>,
    baseline: &BTreeMap<(String, String), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        let allowed = baseline.get(key).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{} (`{}`): unit struct has {count} inherent method(s), baseline allows {allowed}",
                key.0, key.1
            ));
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<(String, String), usize>,
    base: &BTreeMap<(String, String), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        match lookup_base_entry(key, current, base) {
            None => violations.push(format!(
                "{} (`{}`): new baseline entry (methods {count})",
                key.0, key.1
            )),
            Some(base_count) if count > base_count => violations.push(format!(
                "{} (`{}`): baseline method count increased from {base_count} to {count}",
                key.0, key.1
            )),
            Some(_) => {}
        }
    }
    violations
}

fn lookup_base_entry(
    key: &(String, String),
    current: &BTreeMap<(String, String), usize>,
    base: &BTreeMap<(String, String), usize>,
) -> Option<usize> {
    if let Some(&count) = base.get(key) {
        return Some(count);
    }
    let rest = key.0.strip_prefix("crates/sdk/")?;
    for old_prefix in ["crates/product/", "crates/product/feature/"] {
        let old_key = (format!("{old_prefix}{rest}"), key.1.clone());
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    None
}

fn parse_baseline(content: &str) -> Result<BTreeMap<(String, String), usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts[0].is_empty() || parts[1].is_empty() {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<type_name>|<count>`)",
                index + 1
            ));
        }
        let count: usize = parts[2].parse().map_err(|_| {
            format!(
                "line {}: invalid count `{}` in `{line}`",
                index + 1,
                parts[2]
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{}|{}`",
                index + 1,
                parts[0],
                parts[1]
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        let key = (parts[0].to_string(), parts[1].to_string());
        if entries.insert(key, count).is_some() {
            return Err(format!(
                "line {}: duplicate baseline key `{}|{}`",
                index + 1,
                parts[0],
                parts[1]
            ));
        }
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
