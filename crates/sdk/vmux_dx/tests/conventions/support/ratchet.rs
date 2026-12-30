use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use super::workspace_index::workspace_index;

pub(crate) fn parse_sorted_entries(
    content: &str,
    allow_comments: bool,
    validate: impl Fn(&str) -> Result<(), String>,
) -> Result<BTreeSet<String>, String> {
    let mut entries = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || (allow_comments && line.starts_with('#')) {
            continue;
        }
        let line_no = index + 1;
        validate(line).map_err(|error| format!("line {line_no}: {error}"))?;
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {line_no}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)"
            ));
        }
        previous = Some(line);
        entries.insert(line.to_string());
    }
    Ok(entries)
}

pub(crate) fn parse_sorted_counts(
    content: &str,
    allow_comments: bool,
    validate_key: impl Fn(&str) -> Result<(), String>,
) -> Result<BTreeMap<String, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || (allow_comments && line.starts_with('#')) {
            continue;
        }
        let line_no = index + 1;
        let Some((key, count_str)) = line.rsplit_once('|') else {
            return Err(format!("line {line_no}: invalid baseline entry `{line}`"));
        };
        if key.is_empty() {
            return Err(format!("line {line_no}: invalid baseline entry `{line}`"));
        }
        validate_key(key).map_err(|error| format!("line {line_no}: {error}"))?;
        let count: usize = count_str
            .parse()
            .map_err(|_| format!("line {line_no}: invalid count `{count_str}` in `{line}`"))?;
        if count == 0 {
            return Err(format!(
                "line {line_no}: baseline count must be > 0 for `{key}`"
            ));
        }
        if let Some(prev) = previous
            && key <= prev
        {
            return Err(format!(
                "line {line_no}: baseline must be strictly sorted and deduplicated (`{key}` after `{prev}`)"
            ));
        }
        previous = Some(key);
        entries.insert(key.to_string(), count);
    }
    Ok(entries)
}

pub(crate) fn evaluate_count_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
    item_label: &str,
    baseline_rel_path: &str,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        let allowed = baseline.get(rel).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{rel}: found {count} {item_label}, baseline allows {allowed}"
            ));
        }
    }
    for (rel, &allowed) in baseline {
        let actual = current.get(rel).copied().unwrap_or(0);
        if actual < allowed {
            if actual == 0 {
                violations.push(format!(
                    "{rel}: stale baseline entry (baseline allows {allowed}, source has 0); remove from {baseline_rel_path}"
                ));
            } else {
                violations.push(format!(
                    "{rel}: stale baseline count (baseline allows {allowed}, source has {actual}); ratchet down to {actual} in {baseline_rel_path}"
                ));
            }
        }
    }
    violations
}

pub(crate) fn evaluate_count_baseline_growth(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
    allow_sdk_promotion: bool,
) -> Vec<String> {
    evaluate_count_baseline_growth_with_renames(
        current,
        base,
        allow_sdk_promotion,
        &BTreeMap::new(),
    )
}

pub(crate) fn evaluate_count_baseline_growth_with_renames(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
    allow_sdk_promotion: bool,
    renames: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        let base_count = if allow_sdk_promotion {
            lookup_base_count_with_promotion(rel, current, base, renames)
        } else {
            base.get(rel).copied()
        };
        match base_count {
            None => violations.push(format!("{rel}: new baseline entry (count {count})")),
            Some(prev) if count > prev => violations.push(format!(
                "{rel}: baseline count increased from {prev} to {count}"
            )),
            Some(_) => {}
        }
    }
    violations
}

pub(crate) fn evaluate_set_baseline_growth(
    current: &BTreeSet<String>,
    base: &BTreeSet<String>,
    allow_sdk_promotion: bool,
) -> Vec<String> {
    evaluate_set_baseline_growth_with_renames(current, base, allow_sdk_promotion, &BTreeMap::new())
}

pub(crate) fn evaluate_set_baseline_growth_with_renames(
    current: &BTreeSet<String>,
    base: &BTreeSet<String>,
    allow_sdk_promotion: bool,
    renames: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for entry in current {
        let covered = if allow_sdk_promotion {
            entry_exists_in_base_with_promotion(entry, current, base, renames)
        } else {
            base.contains(entry)
        };
        if !covered {
            violations.push(format!("{entry}: new baseline entry"));
        }
    }
    violations
}

pub(crate) fn read_baseline_file(baseline_rel_path: &str) -> String {
    let path = workspace_index().root().join(baseline_rel_path);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()))
}

pub(crate) fn assert_count_baseline_not_grown_vs_merge_base(
    baseline_rel_path: &str,
    allow_comments: bool,
    allow_sdk_promotion: bool,
    validate_key: impl Fn(&str) -> Result<(), String>,
) -> BTreeMap<String, usize> {
    let current_text = read_baseline_file(baseline_rel_path);
    let current = parse_sorted_counts(&current_text, allow_comments, &validate_key)
        .unwrap_or_else(|error| panic!("valid {baseline_rel_path}: {error}"));
    if let Some(base_text) = workspace_index().load_base_file(baseline_rel_path) {
        let base = parse_sorted_counts(&base_text, allow_comments, &validate_key)
            .unwrap_or_else(|error| panic!("valid base {baseline_rel_path}: {error}"));
        let renames = if allow_sdk_promotion {
            workspace_index().git_renames()
        } else {
            &BTreeMap::new()
        };
        let added = evaluate_count_baseline_growth_with_renames(
            &current,
            &base,
            allow_sdk_promotion,
            renames,
        );
        assert!(
            added.is_empty(),
            "do not add or increase entries in {baseline_rel_path}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
    current
}

pub(crate) fn assert_set_baseline_not_grown_vs_merge_base(
    baseline_rel_path: &str,
    allow_comments: bool,
    allow_sdk_promotion: bool,
    validate: impl Fn(&str) -> Result<(), String>,
) -> BTreeSet<String> {
    let current_text = read_baseline_file(baseline_rel_path);
    let current = parse_sorted_entries(&current_text, allow_comments, &validate)
        .unwrap_or_else(|error| panic!("valid {baseline_rel_path}: {error}"));
    if let Some(base_text) = workspace_index().load_base_file(baseline_rel_path) {
        let base = parse_sorted_entries(&base_text, allow_comments, &validate)
            .unwrap_or_else(|error| panic!("valid base {baseline_rel_path}: {error}"));
        let renames = if allow_sdk_promotion {
            workspace_index().git_renames()
        } else {
            &BTreeMap::new()
        };
        let added = evaluate_set_baseline_growth_with_renames(
            &current,
            &base,
            allow_sdk_promotion,
            renames,
        );
        assert!(
            added.is_empty(),
            "do not add entries to {baseline_rel_path}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
    current
}

fn renamed_entry_key(entry: &str, renames: &BTreeMap<String, String>) -> Option<String> {
    if let Some(old) = renames.get(entry) {
        return Some(old.clone());
    }
    if let Some((path, rest)) = entry.split_once('|')
        && let Some(old) = renames.get(path)
    {
        return Some(format!("{old}|{rest}"));
    }
    if let Some((path, rest)) = entry.split_once("::")
        && let Some(old) = renames.get(path)
    {
        return Some(format!("{old}::{rest}"));
    }
    None
}

pub(crate) fn restored_sdk_domain_prefix_key(entry: &str) -> Option<String> {
    let (path, sep, type_name) = if let Some((path, type_name)) = entry.split_once('|') {
        (path, "|", type_name)
    } else if let Some((path, type_name)) = entry.split_once("::") {
        (path, "::", type_name)
    } else {
        return None;
    };
    if type_name.is_empty() || type_name.contains('|') || type_name.contains("::") {
        return None;
    }
    let after_sdk = path.strip_prefix("crates/sdk/vmux_")?;
    let (domain, _) = after_sdk.split_once('/')?;
    if domain.is_empty() {
        return None;
    }
    let mut prefix = String::new();
    for word in domain.split('_') {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            prefix.push(first.to_ascii_uppercase());
            prefix.push_str(chars.as_str());
        }
    }
    if prefix.is_empty() {
        return None;
    }
    Some(format!("{path}{sep}{prefix}{type_name}"))
}

fn lookup_base_count_with_promotion(
    rel: &str,
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
    renames: &BTreeMap<String, String>,
) -> Option<usize> {
    if let Some(&count) = base.get(rel) {
        return Some(count);
    }
    if let Some(old_key) = renamed_entry_key(rel, renames)
        && !current.contains_key(&old_key)
        && let Some(&count) = base.get(&old_key)
    {
        return Some(count);
    }
    if let Some(old_key) = restored_sdk_domain_prefix_key(rel)
        && !current.contains_key(&old_key)
        && let Some(&count) = base.get(&old_key)
    {
        return Some(count);
    }
    for (new_key, old_key) in [
        (
            "crates/sdk/vmux_ecs/src/task/io.rs|AsyncIoTask",
            "crates/sdk/vmux_ecs/src/task/io.rs|IoTask",
        ),
        (
            "crates/sdk/vmux_ecs/src/task/io.rs|AsyncIoTaskSet",
            "crates/sdk/vmux_ecs/src/task/io.rs|IoTaskSet",
        ),
        (
            "crates/sdk/vmux_ecs/src/task/tokio_task.rs|AsyncRuntime",
            "crates/sdk/vmux_ecs/src/task/tokio_task.rs|TokioRuntime",
        ),
        (
            "crates/sdk/vmux_ecs/src/task/tokio_task.rs|AsyncTaskHandle",
            "crates/sdk/vmux_ecs/src/task/tokio_task.rs|TokioTaskHandle",
        ),
        (
            "crates/sdk/vmux_job/src/worker.rs|CancelToken",
            "crates/sdk/vmux_job/src/blocking.rs|CancelToken",
        ),
        (
            "crates/sdk/vmux_job/src/worker.rs",
            "crates/sdk/vmux_job/src/blocking.rs",
        ),
        (
            "crates/sdk/vmux_job/src/worker.rs|WorkerPool",
            "crates/sdk/vmux_job/src/blocking.rs|BlockingPool",
        ),
        (
            "crates/sdk/vmux_job/src/worker.rs|WorkerPools",
            "crates/sdk/vmux_job/src/blocking.rs|BlockingPools",
        ),
        (
            "crates/sdk/vmux_job/src/worker.rs|WorkerRuntime",
            "crates/sdk/vmux_job/src/blocking.rs|BlockingRuntime",
        ),
        (
            "crates/sdk/vmux_job/src/worker.rs|WorkerTask",
            "crates/sdk/vmux_job/src/blocking.rs|BlockingTask",
        ),
    ] {
        if rel == new_key
            && !current.contains_key(old_key)
            && let Some(&count) = base.get(old_key)
        {
            return Some(count);
        }
    }
    if rel == "vmux_manifest"
        && !current.contains_key("vmux_feature")
        && let Some(&count) = base.get("vmux_feature")
    {
        return Some(count);
    }
    if let Some(rest) = rel.strip_prefix("crates/sdk/vmux_manifest/") {
        let old_key = format!("crates/sdk/vmux_feature/{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    if let Some(rest) = rel.strip_prefix("crates/sdk/") {
        for old_prefix in ["crates/product/", "crates/product/feature/"] {
            let old_key = format!("{old_prefix}{rest}");
            if !current.contains_key(&old_key)
                && let Some(&count) = base.get(&old_key)
            {
                return Some(count);
            }
        }
    }
    for (new_prefix, old_prefix) in [
        ("crates/product/vmux_board/", "crates/product/vmux_tasks/"),
        ("crates/product/vmux_agent/", "crates/product/vmux_acp/"),
    ] {
        if let Some(rest) = rel.strip_prefix(new_prefix) {
            let old_key = format!("{old_prefix}{rest}");
            if !current.contains_key(&old_key)
                && let Some(&count) = base.get(&old_key)
            {
                return Some(count);
            }
        }
    }
    if let Some(rest) = rel.strip_prefix("crates/product/app/") {
        let old_key = format!("crates/product/{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    } else if let Some(rest) = rel.strip_prefix("crates/product/") {
        let old_key = format!("crates/product/feature/{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    if let Some(rest) = rel.strip_prefix("crates/sdk/vmux_git/src/storage.rs|") {
        let old_key = format!("crates/sdk/vmux_worktree/src/storage.rs|{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    if let Some(rest) = rel.strip_prefix("crates/sdk/vmux_git/src/worktree.rs") {
        let old_key = format!("crates/sdk/vmux_worktree/src/lib.rs{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    if let Some(rest) = rel.strip_prefix("crates/sdk/vmux_git/src/worktree/") {
        let old_key = format!("crates/sdk/vmux_worktree/src/{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    None
}

fn entry_exists_in_base_with_promotion(
    entry: &str,
    current: &BTreeSet<String>,
    base: &BTreeSet<String>,
    renames: &BTreeMap<String, String>,
) -> bool {
    if base.contains(entry) {
        return true;
    }
    if let Some(old_entry) = renamed_entry_key(entry, renames)
        && !current.contains(&old_entry)
        && base.contains(&old_entry)
    {
        return true;
    }
    if let Some(old_entry) = restored_sdk_domain_prefix_key(entry)
        && !current.contains(&old_entry)
        && base.contains(&old_entry)
    {
        return true;
    }
    if let Some(rest) = entry.strip_prefix("crates/sdk/vmux_manifest/") {
        let old_entry = format!("crates/sdk/vmux_feature/{rest}");
        if !current.contains(&old_entry) && base.contains(&old_entry) {
            return true;
        }
    }
    if let Some(rest) = entry.strip_prefix("crates/sdk/") {
        for old_prefix in ["crates/product/", "crates/product/feature/"] {
            let old_entry = format!("{old_prefix}{rest}");
            if !current.contains(&old_entry) && base.contains(&old_entry) {
                return true;
            }
        }
    }
    for (new_prefix, old_prefix) in [
        ("crates/product/vmux_board/", "crates/product/vmux_tasks/"),
        ("crates/product/vmux_agent/", "crates/product/vmux_acp/"),
    ] {
        if let Some(rest) = entry.strip_prefix(new_prefix) {
            let old_entry = format!("{old_prefix}{rest}");
            if !current.contains(&old_entry) && base.contains(&old_entry) {
                return true;
            }
        }
    }
    if let Some(rest) = entry.strip_prefix("crates/product/app/") {
        let old_entry = format!("crates/product/{rest}");
        if !current.contains(&old_entry) && base.contains(&old_entry) {
            return true;
        }
    } else if let Some(rest) = entry.strip_prefix("crates/product/") {
        let old_entry = format!("crates/product/feature/{rest}");
        if !current.contains(&old_entry) && base.contains(&old_entry) {
            return true;
        }
    }
    if let Some(rest) = entry.strip_prefix("crates/sdk/vmux_git/src/storage.rs|") {
        let old_entry = format!("crates/sdk/vmux_worktree/src/storage.rs|{rest}");
        if !current.contains(&old_entry) && base.contains(&old_entry) {
            return true;
        }
    }
    if let Some(rest) = entry.strip_prefix("crates/sdk/vmux_git/src/worktree.rs") {
        let old_entry = format!("crates/sdk/vmux_worktree/src/lib.rs{rest}");
        if !current.contains(&old_entry) && base.contains(&old_entry) {
            return true;
        }
    }
    if let Some(rest) = entry.strip_prefix("crates/sdk/vmux_git/src/worktree/") {
        let old_entry = format!("crates/sdk/vmux_worktree/src/{rest}");
        if !current.contains(&old_entry) && base.contains(&old_entry) {
            return true;
        }
    }
    false
}

#[test]
fn ratchet_baseline_helpers_enforce_sort_shrink_stale_and_sdk_promotion() {
    let validate_rs = |key: &str| {
        if key.starts_with("crates/") && key.ends_with(".rs") {
            Ok(())
        } else {
            Err(format!("invalid path `{key}`"))
        }
    };

    let base = parse_sorted_counts(
        "# header comment\ncrates/product/vmux_a/src/f.rs|2\ncrates/sdk/vmux_b/src/g.rs|1\n",
        true,
        validate_rs,
    )
    .expect("valid count baseline");
    assert!(evaluate_count_ratchet(&base, &base, "site(s)", "demo.baseline").is_empty());

    let grown = BTreeMap::from([
        ("crates/product/vmux_a/src/f.rs".to_string(), 3),
        ("crates/sdk/vmux_b/src/g.rs".to_string(), 1),
        ("crates/sdk/vmux_c/src/h.rs".to_string(), 1),
    ]);
    assert_eq!(
        evaluate_count_ratchet(&grown, &base, "site(s)", "demo.baseline").len(),
        2
    );

    let shrunk = BTreeMap::from([("crates/product/vmux_a/src/f.rs".to_string(), 1)]);
    let stale = evaluate_count_ratchet(&shrunk, &base, "site(s)", "demo.baseline");
    assert_eq!(stale.len(), 2);
    assert!(stale.iter().all(|msg| msg.contains("stale")));

    let promoted = parse_sorted_counts(
        "crates/sdk/vmux_a/src/f.rs|2\ncrates/sdk/vmux_b/src/g.rs|1\n",
        false,
        validate_rs,
    )
    .expect("valid promoted");
    assert!(evaluate_count_baseline_growth(&promoted, &base, true).is_empty());
    assert_eq!(
        evaluate_count_baseline_growth(&promoted, &base, false).len(),
        1
    );

    let app_relocated = parse_sorted_counts(
        "crates/product/app/vmux_a/src/f.rs|2\ncrates/sdk/vmux_b/src/g.rs|1\n",
        false,
        validate_rs,
    )
    .expect("valid app relocated");
    assert!(evaluate_count_baseline_growth(&app_relocated, &base, true).is_empty());

    let promoted_grown = parse_sorted_counts(
        "crates/sdk/vmux_a/src/f.rs|3\ncrates/sdk/vmux_b/src/g.rs|1\n",
        false,
        validate_rs,
    )
    .expect("valid promoted grown");
    assert_eq!(
        evaluate_count_baseline_growth(&promoted_grown, &base, true).len(),
        1
    );

    for invalid in [
        "crates/sdk/b.rs|1\ncrates/sdk/a.rs|1\n",
        "crates/sdk/a.rs|1\ncrates/sdk/a.rs|1\n",
        "crates/sdk/a.rs|0\n",
        "crates/sdk/a.rs\n",
        "website/a.rs|1\n",
    ] {
        assert!(
            parse_sorted_counts(invalid, false, validate_rs).is_err(),
            "{invalid}"
        );
    }

    let base_set = parse_sorted_entries(
        "crates/product/vmux_a/src/f.rs::Alpha\ncrates/sdk/vmux_b/src/g.rs::Beta\n",
        false,
        |_| Ok(()),
    )
    .expect("valid set baseline");
    let promoted_set = parse_sorted_entries(
        "crates/sdk/vmux_a/src/f.rs::Alpha\ncrates/sdk/vmux_b/src/g.rs::Beta\n",
        false,
        |_| Ok(()),
    )
    .expect("valid promoted set");
    assert!(evaluate_set_baseline_growth(&promoted_set, &base_set, true).is_empty());
    assert_eq!(
        evaluate_set_baseline_growth(&promoted_set, &base_set, false).len(),
        1
    );
    let app_relocated_set = parse_sorted_entries(
        "crates/product/app/vmux_a/src/f.rs::Alpha\ncrates/sdk/vmux_b/src/g.rs::Beta\n",
        false,
        |_| Ok(()),
    )
    .expect("valid app relocated set");
    assert!(evaluate_set_baseline_growth(&app_relocated_set, &base_set, true).is_empty());
    assert!(parse_sorted_entries("b\na\n", false, |_| Ok(())).is_err());
    assert!(parse_sorted_entries("a\na\n", false, |_| Ok(())).is_err());

    let validate_composite = |key: &str| {
        let Some((path, name)) = key.split_once('|') else {
            return Err(format!("missing type separator in `{key}`"));
        };
        if path.starts_with("crates/") && path.ends_with(".rs") && !name.is_empty() {
            Ok(())
        } else {
            Err(format!("invalid composite key `{key}`"))
        }
    };
    let composite_base = parse_sorted_counts(
        "crates/product/vmux_a/src/f.rs|Alpha|2\ncrates/sdk/vmux_b/src/g.rs|Beta|1\n",
        false,
        validate_composite,
    )
    .expect("valid composite count baseline");
    let composite_promoted = parse_sorted_counts(
        "crates/sdk/vmux_a/src/f.rs|Alpha|2\ncrates/sdk/vmux_b/src/g.rs|Beta|1\n",
        false,
        validate_composite,
    )
    .expect("valid composite promoted");
    assert!(evaluate_count_baseline_growth(&composite_promoted, &composite_base, true).is_empty());
    assert_eq!(
        evaluate_count_baseline_growth(&composite_promoted, &composite_base, false).len(),
        1
    );

    let renames = BTreeMap::from([(
        "crates/sdk/vmux_new/src/moved.rs".to_string(),
        "crates/sdk/vmux_old/src/orig.rs".to_string(),
    )]);
    let renamed_base = BTreeMap::from([("crates/sdk/vmux_old/src/orig.rs".to_string(), 2)]);
    let renamed_cur = BTreeMap::from([("crates/sdk/vmux_new/src/moved.rs".to_string(), 2)]);
    assert!(
        evaluate_count_baseline_growth_with_renames(&renamed_cur, &renamed_base, true, &renames)
            .is_empty()
    );
    let renamed_grown = BTreeMap::from([("crates/sdk/vmux_new/src/moved.rs".to_string(), 3)]);
    assert_eq!(
        evaluate_count_baseline_growth_with_renames(&renamed_grown, &renamed_base, true, &renames)
            .len(),
        1
    );
    let renamed_pipe_base =
        BTreeMap::from([("crates/sdk/vmux_old/src/orig.rs|Foo".to_string(), 2)]);
    let renamed_pipe_cur =
        BTreeMap::from([("crates/sdk/vmux_new/src/moved.rs|Foo".to_string(), 2)]);
    assert!(
        evaluate_count_baseline_growth_with_renames(
            &renamed_pipe_cur,
            &renamed_pipe_base,
            true,
            &renames
        )
        .is_empty()
    );
    let renamed_set_base = BTreeSet::from([
        "crates/sdk/vmux_old/src/orig.rs|Foo".to_string(),
        "crates/sdk/vmux_old/src/orig.rs::Bar".to_string(),
    ]);
    let renamed_set_cur = BTreeSet::from([
        "crates/sdk/vmux_new/src/moved.rs|Foo".to_string(),
        "crates/sdk/vmux_new/src/moved.rs::Bar".to_string(),
    ]);
    assert!(
        evaluate_set_baseline_growth_with_renames(
            &renamed_set_cur,
            &renamed_set_base,
            true,
            &renames
        )
        .is_empty()
    );
    let renamed_set_dup = BTreeSet::from([
        "crates/sdk/vmux_old/src/orig.rs|Foo".to_string(),
        "crates/sdk/vmux_new/src/moved.rs|Foo".to_string(),
    ]);
    assert_eq!(
        evaluate_set_baseline_growth_with_renames(
            &renamed_set_dup,
            &renamed_set_base,
            true,
            &renames
        )
        .len(),
        1
    );

    let prefixed_base =
        BTreeMap::from([("crates/sdk/vmux_http/src/lib.rs|HttpServer".to_string(), 7)]);
    let stripped_cur = BTreeMap::from([("crates/sdk/vmux_http/src/lib.rs|Server".to_string(), 7)]);
    assert!(evaluate_count_baseline_growth(&stripped_cur, &prefixed_base, true).is_empty());
    let stripped_grown =
        BTreeMap::from([("crates/sdk/vmux_http/src/lib.rs|Server".to_string(), 8)]);
    assert_eq!(
        evaluate_count_baseline_growth(&stripped_grown, &prefixed_base, true).len(),
        1
    );
    let stripped_dup = BTreeMap::from([
        ("crates/sdk/vmux_http/src/lib.rs|HttpServer".to_string(), 7),
        ("crates/sdk/vmux_http/src/lib.rs|Server".to_string(), 7),
    ]);
    assert_eq!(
        evaluate_count_baseline_growth(&stripped_dup, &prefixed_base, true).len(),
        1
    );
}
