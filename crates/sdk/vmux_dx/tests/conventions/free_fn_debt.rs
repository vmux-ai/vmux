use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use super::Workspace;

const DEBT_REL_PATH: &str = "crates/sdk/vmux_dx/lints/free_fn.debt";

#[test]
fn free_fn_debt_baseline_is_canonical_and_monotonic_against_origin_main() {
    let root = Workspace::current().0;
    let debt_path = root.join(DEBT_REL_PATH);
    let current = if debt_path.is_file() {
        let source = std::fs::read_to_string(&debt_path).expect("read free_fn.debt");
        parse_debt_entries(&source).expect("valid free_fn.debt")
    } else {
        BTreeSet::new()
    };
    if let Some(base) = load_origin_main_debt(&root) {
        let added = find_added_debt(&current, &base);
        assert!(
            added.is_empty(),
            "free_fn.debt is immutable and may only shrink; remove newly added or restored entries:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn free_fn_debt_parser_and_ratchet_enforce_order_uniqueness_and_monotonicity() {
    let valid = "free_fn|vmux_a::helper\nfree_fn|vmux_b::format\n";
    let parsed = parse_debt_entries(valid).unwrap();
    assert_eq!(parsed.len(), 2);

    assert!(parse_debt_entries("free_fn|b::b\nfree_fn|a::a\n").is_err());
    assert!(parse_debt_entries("free_fn|a::a\nfree_fn|a::a\n").is_err());
    assert!(parse_debt_entries("impl|a::A\n").is_err());
    assert!(parse_debt_entries("free_fn|invalid_no_sep\n").is_err());

    let mut shrunk = parsed.clone();
    shrunk.remove("free_fn|vmux_a::helper");
    assert!(find_added_debt(&shrunk, &parsed).is_empty());

    let mut grown = parsed.clone();
    grown.insert("free_fn|vmux_c::extra".into());
    assert_eq!(
        find_added_debt(&grown, &parsed),
        vec!["free_fn|vmux_c::extra".to_string()]
    );
}

fn parse_debt_entries(source: &str) -> Result<BTreeSet<String>, String> {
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
        if kind != "free_fn" || !path.contains("::") {
            return Err(format!("line {} has invalid entry: {line}", index + 1));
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
    let output = Command::new("git")
        .args(["show", &format!("origin/main:{DEBT_REL_PATH}")])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let source = String::from_utf8(output.stdout).ok()?;
    parse_debt_entries(&source).ok()
}
