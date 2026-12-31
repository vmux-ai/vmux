use std::collections::{BTreeMap, BTreeSet};

use super::support::workspace_index;

#[test]
fn product_ui_sources_do_not_introduce_new_non_ecs_signals() {
    let mut current: BTreeMap<String, usize> = BTreeMap::new();
    for file in workspace_index().rust_files() {
        if !file.is_product
            || file.rel_path.ends_with("/tests.rs")
            || file.rel_path.contains("/tests/")
        {
            continue;
        }
        let prod = file
            .source
            .split("#[cfg(test)]")
            .next()
            .unwrap_or(&file.source);
        let count = count_signals(prod);
        if count > 0 {
            current.insert(file.rel_path.clone(), count);
        }
    }

    let mut candidate_paths = BTreeSet::new();
    for rel in current.keys() {
        candidate_paths.insert(rel.clone());
        if let Some(rest) = rel.strip_prefix("crates/product/app/vmux_tui/src/git_tui/") {
            candidate_paths.insert(format!("crates/sdk/vmux_git/src/tui/{rest}"));
        }
        if let Some(rest) = rel.strip_prefix("crates/product/vmux_board/") {
            candidate_paths.insert(format!("crates/product/vmux_tasks/{rest}"));
        } else if let Some(rest) = rel.strip_prefix("crates/product/vmux_agent/") {
            candidate_paths.insert(format!("crates/product/vmux_acp/{rest}"));
        } else if let Some(rest) = rel.strip_prefix("crates/product/vmux_shell/") {
            candidate_paths.insert(format!("crates/product/vmux_layout/{rest}"));
        }
        if let Some(rest) = rel.strip_prefix("crates/product/app/") {
            candidate_paths.insert(format!("crates/product/{rest}"));
        } else if let Some(rest) = rel.strip_prefix("crates/product/") {
            candidate_paths.insert(format!("crates/product/feature/{rest}"));
        }
    }
    let keys: Vec<String> = candidate_paths.into_iter().collect();
    let base_blobs = workspace_index().load_base_files_batch(&keys);
    let mut regressions = Vec::new();
    for (rel, count) in &current {
        let base_src = base_blobs
            .get(rel)
            .or_else(|| {
                rel.strip_prefix("crates/product/app/vmux_tui/src/git_tui/")
                    .and_then(|rest| base_blobs.get(&format!("crates/sdk/vmux_git/src/tui/{rest}")))
            })
            .or_else(|| {
                rel.strip_prefix("crates/product/vmux_board/")
                    .and_then(|rest| base_blobs.get(&format!("crates/product/vmux_tasks/{rest}")))
            })
            .or_else(|| {
                rel.strip_prefix("crates/product/vmux_agent/")
                    .and_then(|rest| base_blobs.get(&format!("crates/product/vmux_acp/{rest}")))
            })
            .or_else(|| {
                rel.strip_prefix("crates/product/vmux_shell/")
                    .and_then(|rest| base_blobs.get(&format!("crates/product/vmux_layout/{rest}")))
            })
            .or_else(|| {
                rel.strip_prefix("crates/product/app/")
                    .and_then(|rest| base_blobs.get(&format!("crates/product/{rest}")))
            })
            .or_else(|| {
                rel.strip_prefix("crates/product/")
                    .and_then(|rest| base_blobs.get(&format!("crates/product/feature/{rest}")))
            });
        let base_count = base_src
            .map(|src| {
                let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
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

#[test]
fn signal_counter_detects_use_signal_and_signal_new_in_production_code_only() {
    let sample = "let x = use_signal(|| false);\nlet y = Signal::new(1);\n#[cfg(test)]\nmod tests { fn t() { let z = use_signal(|| 0); } }";
    let prod = sample.split("#[cfg(test)]").next().unwrap_or(sample);
    assert_eq!(count_signals(prod), 2);
}

#[test]
fn vmux_ui_hooks_do_not_add_client_query_orchestration() {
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
    for file in workspace_index().rust_files() {
        if !file.rel_path.starts_with("crates/sdk/vmux_ui/src/hooks/") {
            continue;
        }
        let prod = file
            .source
            .split("#[cfg(test)]")
            .next()
            .unwrap_or(&file.source);
        for pattern in forbidden {
            if prod.contains(pattern) {
                offenders.push(format!("{}: contains `{pattern}`", file.abs_path.display()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "vmux_ui hooks must not orchestrate client queries; own query subscriptions, fetching, and lifecycle in Bevy ECS (`vmux_query::Subscription<Q>`):\n{}",
        offenders.join("\n")
    );
}
