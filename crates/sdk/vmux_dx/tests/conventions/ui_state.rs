use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use super::Workspace;

#[test]
fn product_ui_sources_do_not_introduce_new_non_ecs_signals() {
    let root = Workspace::current().0;
    let product_dir = root.join("crates/product");
    let mut current: BTreeMap<String, usize> = BTreeMap::new();
    walk_rs(&product_dir, &mut |path, source| {
        let Ok(rel) = path.strip_prefix(&root) else {
            return;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.ends_with("/tests.rs") || rel_str.contains("/tests/") {
            return;
        }
        let prod = source.split("#[cfg(test)]").next().unwrap_or(source);
        let count = count_signals(prod);
        if count > 0 {
            current.insert(rel_str, count);
        }
    });

    let mut regressions = Vec::new();
    for (rel, count) in &current {
        let base_count = git_origin_main_file(&root, rel)
            .map(|src| {
                let prod = src.split("#[cfg(test)]").next().unwrap_or(&src);
                count_signals(prod)
            })
            .unwrap_or(0);
        if *count > base_count {
            regressions.push(format!(
                "{rel}: {count} non-ECS signal(s) (`use_signal` / `Signal::new`), origin/main had {base_count}"
            ));
        }
    }
    assert!(
        regressions.is_empty(),
        "do not introduce non-ECS UI state (`use_signal` / `Signal::new`) in crates/product/; model state as canonical Bevy ECS components projected via UiState and mutated via typed UiEvent requests:\n{}",
        regressions.join("\n")
    );
}

fn count_signals(source: &str) -> usize {
    const PATTERNS: &[&str] = &["use_signal(", "use_signal::<", "Signal::new("];
    source
        .lines()
        .map(|line| {
            PATTERNS
                .iter()
                .map(|pat| line.matches(pat).count())
                .sum::<usize>()
        })
        .sum()
}

fn git_origin_main_file(root: &Path, rel: &str) -> Option<String> {
    let mut candidates = vec![rel.to_string()];
    if let Some(rest) = rel.strip_prefix("crates/product/app/") {
        candidates.push(format!("crates/product/{rest}"));
    }
    for candidate in candidates {
        let output = Command::new("git")
            .args(["show", &format!("origin/main:{candidate}")])
            .current_dir(root)
            .output()
            .ok()?;
        if output.status.success() {
            return String::from_utf8(output.stdout).ok();
        }
    }
    None
}

fn walk_rs(dir: &Path, visit: &mut dyn FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("target") {
                continue;
            }
            walk_rs(&path, visit);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs")
            && let Ok(source) = std::fs::read_to_string(&path)
        {
            visit(&path, &source);
        }
    }
}

#[test]
fn signal_counter_detects_use_signal_and_signal_new_in_production_code_only() {
    let sample = "let x = use_signal(|| false);\nlet y = Signal::new(1);\n#[cfg(test)]\nmod tests { fn t() { let z = use_signal(|| 0); } }";
    let prod = sample.split("#[cfg(test)]").next().unwrap_or(sample);
    assert_eq!(count_signals(prod), 2);
}

#[test]
fn vmux_ui_hooks_do_not_add_client_query_orchestration() {
    let root = Workspace::current().0;
    let hooks_dir = root.join("crates/sdk/vmux_ui/src/hooks");
    let forbidden = [
        "pub fn use_query(",
        "pub fn use_query::<",
        "pub fn use_infinite_query(",
        "pub fn use_mutation(",
        "pub trait QueryBinding",
        "pub trait InfiniteQueryBinding",
        "pub trait MutationBinding",
    ];
    let mut offenders = Vec::new();
    walk_rs(&hooks_dir, &mut |path, source| {
        let prod = source.split("#[cfg(test)]").next().unwrap_or(source);
        for pattern in forbidden {
            if prod.contains(pattern) {
                offenders.push(format!("{}: contains `{pattern}`", path.display()));
            }
        }
    });
    assert!(
        offenders.is_empty(),
        "vmux_ui hooks must not orchestrate client queries; own query subscriptions, fetching, and lifecycle in Bevy ECS (`vmux_query::QuerySubscription<Q>`):\n{}",
        offenders.join("\n")
    );
}
