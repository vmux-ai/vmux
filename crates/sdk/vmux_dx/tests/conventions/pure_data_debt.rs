use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use super::Workspace;

const LEGACY_DEBT_REL_PATH: &str = "crates/sdk/vmux_dx/lints/pure_data.debt";
const DEBT_DIR_REL_PATH: &str = "crates/sdk/vmux_dx/lints/debt/pure_data";

#[test]
fn pure_data_debt_baseline_is_canonical_and_monotonic_against_origin_main() {
    let root = Workspace::current().0;
    assert!(
        !root.join(LEGACY_DEBT_REL_PATH).exists(),
        "monolithic pure_data.debt is retired; keep per-crate files under {DEBT_DIR_REL_PATH}/"
    );
    let current = load_current_debt(&root).expect("valid per-crate pure_data debt files");
    if let Some(base) = load_origin_main_debt(&root) {
        let added = find_added_debt(&current, &base);
        assert!(
            added.is_empty(),
            "pure_data debt is immutable and may only shrink; remove newly added or restored entries:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn pure_data_debt_parser_and_ratchet_enforce_order_uniqueness_and_monotonicity() {
    let valid = "driver_spawn|vmux_ecs::driver::spawn\nimpl|vmux_ecs::generation::Generation\n";
    let parsed = parse_debt_entries(valid, Some("vmux_ecs")).unwrap();
    assert_eq!(parsed.len(), 2);

    assert!(parse_debt_entries("impl|b::B\nimpl|a::A\n", None).is_err());
    assert!(parse_debt_entries("impl|a::A\nimpl|a::A\n", None).is_err());
    assert!(parse_debt_entries("unknown|a::A\n", None).is_err());
    assert!(parse_debt_entries("impl|invalid_no_sep\n", None).is_err());
    assert!(parse_debt_entries("impl|vmux_other::A\n", Some("vmux_ecs")).is_err());

    let mut shrunk = parsed.clone();
    shrunk.remove("impl|vmux_ecs::generation::Generation");
    assert!(find_added_debt(&shrunk, &parsed).is_empty());

    let mut grown = parsed.clone();
    grown.insert("impl|vmux_new::Thing".into());
    assert_eq!(
        find_added_debt(&grown, &parsed),
        vec!["impl|vmux_new::Thing".to_string()]
    );
}

fn load_current_debt(root: &Path) -> Result<BTreeSet<String>, String> {
    let dir = root.join(DEBT_DIR_REL_PATH);
    if !dir.is_dir() {
        return Ok(BTreeSet::new());
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|error| error.to_string())? {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("debt") {
            return Err(format!(
                "unexpected file in pure_data debt dir: {}",
                path.display()
            ));
        }
        files.push(path);
    }
    files.sort();
    let mut combined = BTreeSet::new();
    for path in files {
        let crate_name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| format!("invalid debt filename: {}", path.display()))?;
        let source = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
        if source.trim().is_empty() {
            return Err(format!("remove empty debt file: {}", path.display()));
        }
        let entries = parse_debt_entries(&source, Some(crate_name))
            .map_err(|error| format!("{}: {error}", path.display()))?;
        combined.extend(entries);
    }
    Ok(combined)
}

fn parse_debt_entries(
    source: &str,
    expected_crate: Option<&str>,
) -> Result<BTreeSet<String>, String> {
    let mut entries = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for (index, raw) in source.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            return Err(format!("line {} is blank", index + 1));
        }
        if line != raw {
            return Err(format!("line {} has surrounding whitespace", index + 1));
        }
        let Some((kind, path)) = line.split_once('|') else {
            return Err(format!("line {} missing `|` separator: {line}", index + 1));
        };
        let Some((crate_name, _)) = path.split_once("::") else {
            return Err(format!("line {} has invalid entry: {line}", index + 1));
        };
        if !matches!(kind, "impl" | "driver_spawn" | "driver_state") || crate_name.is_empty() {
            return Err(format!("line {} has invalid entry: {line}", index + 1));
        }
        if let Some(expected) = expected_crate
            && crate_name != expected
        {
            return Err(format!(
                "line {} belongs to `{crate_name}` instead of `{expected}`: {line}",
                index + 1
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {} is unsorted or duplicate: `{line}` after `{prev}`",
                index + 1
            ));
        }
        previous = Some(line);
        entries.insert(line.to_owned());
    }
    Ok(entries)
}

fn find_added_debt(current: &BTreeSet<String>, base: &BTreeSet<String>) -> Vec<String> {
    current.difference(base).cloned().collect()
}

fn load_origin_main_debt(root: &Path) -> Option<BTreeSet<String>> {
    let list = Command::new("git")
        .args([
            "ls-tree",
            "-r",
            "--name-only",
            "origin/main",
            "--",
            DEBT_DIR_REL_PATH,
        ])
        .current_dir(root)
        .output()
        .ok()?;
    if list.status.success() {
        let paths: Vec<_> = String::from_utf8(list.stdout)
            .ok()?
            .lines()
            .filter(|line| line.ends_with(".debt"))
            .map(ToOwned::to_owned)
            .collect();
        if !paths.is_empty() {
            let mut combined = BTreeSet::new();
            for rel in paths {
                let output = Command::new("git")
                    .args(["show", &format!("origin/main:{rel}")])
                    .current_dir(root)
                    .output()
                    .ok()?;
                if !output.status.success() {
                    return None;
                }
                let source = String::from_utf8(output.stdout).ok()?;
                combined.extend(parse_debt_entries(&source, None).ok()?);
            }
            return Some(combined);
        }
    }
    let output = Command::new("git")
        .args(["show", &format!("origin/main:{LEGACY_DEBT_REL_PATH}")])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let source = String::from_utf8(output.stdout).ok()?;
    parse_debt_entries(&source, None).ok()
}
