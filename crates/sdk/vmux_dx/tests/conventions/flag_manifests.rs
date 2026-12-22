use std::collections::{BTreeMap, BTreeSet};

use vmux_feature::flag::Declaration;
use vmux_feature::manifest::{FeatureManifest, ManifestLocation};

use super::Workspace;

#[test]
fn workspace_flag_declarations_references_and_catalog_are_valid() {
    let crates_root = Workspace::current().0.join("crates");
    let mut manifests = Vec::new();
    let mut violations = Vec::new();
    for group in ["product/feature", "product", "product/app", "sdk"] {
        let Ok(entries) = std::fs::read_dir(crates_root.join(group)) else {
            continue;
        };
        for entry in entries.flatten() {
            let crate_dir = entry.path();
            if !crate_dir.is_dir() {
                continue;
            }
            let manifest_path = match ManifestLocation::try_from(crate_dir.as_path()) {
                Ok(ManifestLocation(Some(path))) => path,
                Ok(ManifestLocation(None)) => continue,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let source = match std::fs::read_to_string(&manifest_path) {
                Ok(source) => source,
                Err(error) => {
                    violations.push(format!("cannot read {}: {error}", manifest_path.display()));
                    continue;
                }
            };
            let manifest = match FeatureManifest::try_parse(&source) {
                Ok(manifest) => manifest,
                Err(error) => {
                    violations.push(format!("invalid {}: {error}", manifest_path.display()));
                    continue;
                }
            };
            manifests.push((manifest_path.display().to_string(), manifest));
        }
    }

    let (audit_errors, catalog) = audit_flag_manifests(&manifests);
    violations.extend(audit_errors);
    assert!(
        violations.is_empty(),
        "workspace flag manifest violations:\n{}",
        violations.join("\n")
    );
    assert!(
        !catalog.is_empty(),
        "expected workspace manifests to declare at least one feature flag"
    );

    let json = serde_json::to_string_pretty(&catalog).expect("serialize workspace flag catalog");
    let roundtrip: Vec<Declaration> =
        serde_json::from_str(&json).expect("deserialize workspace flag catalog");
    assert_eq!(roundtrip, catalog);
}

#[test]
fn flag_manifest_audit_catches_duplicates_unknown_refs_and_cycles() {
    let valid_a = FeatureManifest::try_parse(
        r#"(
            name: "alpha",
            flag: Some("alpha.root"),
            flags: [
                (
                    key: "alpha.root",
                    type: Boolean,
                    class: Release,
                    default: Boolean(true),
                    owner: "vmux",
                    description: "Root gate for alpha",
                ),
            ],
            pages: [(url: "vmux://alpha/", title: "Alpha", flag: Some("alpha.root"))],
        )"#,
    )
    .unwrap();
    let valid_b = FeatureManifest::try_parse(
        r#"(
            name: "beta",
            flags: [
                (
                    key: "beta.child",
                    type: Boolean,
                    class: Experiment,
                    default: Boolean(false),
                    owner: "vmux",
                    description: "Child gate depending on alpha",
                    requires: ["alpha.root"],
                ),
            ],
            commands: [(id: "beta.run", label: "Run", group: "Beta", flag: Some("beta.child"))],
            tools: [(name: "beta_tool", description: "Tool", input_schema: (type: Object), flag: Some("beta.child"))],
        )"#,
    )
    .unwrap();
    let (errors, catalog) = audit_flag_manifests(&[
        ("alpha/vmux.ron".into(), valid_a.clone()),
        ("beta/feature.ron".into(), valid_b),
    ]);
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");
    assert_eq!(catalog.len(), 2);
    let encoded = serde_json::to_string(&catalog).unwrap();
    let decoded: Vec<Declaration> = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, catalog);

    let dup_b = FeatureManifest::try_parse(
        r#"(
            flags: [
                (key: "alpha.root", type: Boolean, class: Release, default: Boolean(false)),
            ],
        )"#,
    )
    .unwrap();
    let (dup_errors, _) = audit_flag_manifests(&[
        ("a/feature.ron".into(), valid_a.clone()),
        ("b/feature.ron".into(), dup_b),
    ]);
    assert!(
        dup_errors
            .iter()
            .any(|error| error.contains("duplicate flag `alpha.root`"))
    );

    let bad_refs = FeatureManifest::try_parse(
        r#"(
            flag: Some("missing.root"),
            flags: [
                (key: "orphan.child", type: Boolean, class: Release, default: Boolean(true), requires: ["missing.parent"]),
            ],
            pages: [(url: "vmux://bad/", title: "Bad", flag: Some("missing.page"))],
            commands: [(id: "bad.cmd", label: "Bad", group: "Bad", flag: Some("missing.cmd"))],
            tools: [(name: "bad_tool", description: "Bad", input_schema: (type: Object), flag: Some("missing.tool"))],
        )"#,
    )
    .unwrap();
    let (ref_errors, _) = audit_flag_manifests(&[("bad/vmux.ron".into(), bad_refs)]);
    for expected in [
        "missing.root",
        "missing.parent",
        "missing.page",
        "missing.cmd",
        "missing.tool",
    ] {
        assert!(
            ref_errors.iter().any(|error| error.contains(expected)),
            "expected error mentioning `{expected}`, got {ref_errors:?}"
        );
    }

    let cycle_a = FeatureManifest::try_parse(
        r#"(
            flags: [
                (key: "cycle.a", type: Boolean, class: Release, default: Boolean(true), requires: ["cycle.b"]),
            ],
        )"#,
    )
    .unwrap();
    let cycle_b = FeatureManifest::try_parse(
        r#"(
            flags: [
                (key: "cycle.b", type: Boolean, class: Release, default: Boolean(true), requires: ["cycle.a"]),
            ],
        )"#,
    )
    .unwrap();
    let (cycle_errors, _) = audit_flag_manifests(&[
        ("a/vmux.ron".into(), cycle_a),
        ("b/vmux.ron".into(), cycle_b),
    ]);
    assert!(
        cycle_errors
            .iter()
            .any(|error| error.contains("cyclic flag prerequisite")),
        "expected cycle error, got {cycle_errors:?}"
    );
}

fn audit_flag_manifests(
    manifests: &[(String, FeatureManifest)],
) -> (Vec<String>, Vec<Declaration>) {
    let mut violations = Vec::new();
    let mut declared: BTreeMap<String, (String, Declaration)> = BTreeMap::new();

    for (owner, manifest) in manifests {
        for flag in &manifest.flags {
            if let Some((first_owner, _)) = declared.get(&flag.key) {
                violations.push(format!(
                    "duplicate flag `{}` declared in `{first_owner}` and `{owner}`",
                    flag.key
                ));
            } else {
                declared.insert(flag.key.clone(), (owner.clone(), flag.clone()));
            }
        }
    }

    for (owner, manifest) in manifests {
        if let Some(flag) = &manifest.flag
            && !declared.contains_key(flag)
        {
            violations.push(format!(
                "{owner}: feature manifest references undeclared flag `{flag}`"
            ));
        }
        for page in &manifest.pages {
            if let Some(flag) = &page.flag
                && !declared.contains_key(flag)
            {
                violations.push(format!(
                    "{owner}: page `{}` references undeclared flag `{flag}`",
                    page.url
                ));
            }
        }
        for command in &manifest.commands {
            if let Some(flag) = &command.flag
                && !declared.contains_key(flag)
            {
                violations.push(format!(
                    "{owner}: command `{}` references undeclared flag `{flag}`",
                    command.id
                ));
            }
        }
        for tool in &manifest.tools {
            if let Some(flag) = &tool.flag
                && !declared.contains_key(flag)
            {
                violations.push(format!(
                    "{owner}: tool `{}` references undeclared flag `{flag}`",
                    tool.name
                ));
            }
        }
    }

    for (key, (owner, declaration)) in &declared {
        for dep in &declaration.requires {
            if !declared.contains_key(dep) {
                violations.push(format!(
                    "{owner}: flag `{key}` requires undeclared flag `{dep}`"
                ));
            }
        }
    }

    let mut visited = BTreeSet::new();
    let mut on_stack = BTreeSet::new();
    for start in declared.keys() {
        if visited.contains(start.as_str()) {
            continue;
        }
        let mut stack: Vec<(&str, usize)> = vec![(start.as_str(), 0)];
        on_stack.insert(start.as_str());
        while let Some((current, next_idx)) = stack.pop() {
            let requires = &declared[current].1.requires;
            if next_idx >= requires.len() {
                on_stack.remove(current);
                visited.insert(current);
                continue;
            }
            let dep = requires[next_idx].as_str();
            stack.push((current, next_idx + 1));
            if on_stack.contains(dep) {
                violations.push(format!(
                    "cyclic flag prerequisite detected: `{current}` -> `{dep}`"
                ));
            } else if declared.contains_key(dep) && !visited.contains(dep) {
                on_stack.insert(dep);
                stack.push((dep, 0));
            }
        }
    }

    let catalog = declared
        .into_values()
        .map(|(_, declaration)| declaration)
        .collect();
    (violations, catalog)
}
