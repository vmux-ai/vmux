use std::collections::BTreeMap;

use super::support::workspace_index;

#[test]
fn ui_components_avoid_hardcoded_english_default_prop_strings() {
    let forbidden = [
        "String::from(\"Select an option\")",
        "\"Select an option\".to_string()",
        "\"Reset\".to_string()",
    ];
    let mut violations = Vec::new();
    for file in workspace_index().rust_files() {
        if !file
            .rel_path
            .starts_with("crates/sdk/vmux_ui/src/components/")
        {
            continue;
        }
        let prod = file
            .source
            .split("#[cfg(test)]")
            .next()
            .unwrap_or(&file.source);
        for (line_no, line) in prod.lines().enumerate() {
            for pattern in forbidden {
                if line.contains(pattern) {
                    violations.push(format!(
                        "{}:{}: {}",
                        file.abs_path.display(),
                        line_no + 1,
                        pattern
                    ));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "localize default component labels through vmux_ui::i18n instead of hardcoded English:\n{}",
        violations.join("\n")
    );
}

#[test]
fn ui_sources_do_not_introduce_new_non_terminal_ansi_or_amber_leaks() {
    let mut current: BTreeMap<String, usize> = BTreeMap::new();
    for file in workspace_index().rust_files() {
        if !file.is_in_crates
            || file.rel_path.contains("/vmux_terminal/")
            || file.rel_path.ends_with("/agent_accent.rs")
        {
            continue;
        }
        let prod = file
            .source
            .split("#[cfg(test)]")
            .next()
            .unwrap_or(&file.source);
        let count = count_token_leaks(prod);
        if count > 0 {
            current.insert(file.rel_path.clone(), count);
        }
    }

    let keys: Vec<String> = current.keys().cloned().collect();
    let base_blobs = workspace_index().load_base_files_batch(&keys);
    let mut regressions = Vec::new();
    for (rel, count) in &current {
        let base_count = base_blobs
            .get(rel)
            .map(|src| {
                let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
                count_token_leaks(prod)
            })
            .unwrap_or(0);
        if *count > base_count {
            regressions.push(format!(
                "{rel}: {count} non-terminal ansi-*/amber-* occurrences (origin/main had {base_count})"
            ));
        }
    }
    assert!(
        regressions.is_empty(),
        "do not introduce non-terminal ansi-* or raw amber-* Tailwind classes; use semantic destructive/warning/success/info tokens:\n{}",
        regressions.join("\n")
    );
}

fn count_token_leaks(source: &str) -> usize {
    const TOKENS: &[&str] = &[
        "text-ansi-",
        "bg-ansi-",
        "border-ansi-",
        "ring-ansi-",
        "text-amber-",
        "bg-amber-",
        "border-amber-",
        "ring-amber-",
    ];
    source
        .lines()
        .map(|line| {
            TOKENS
                .iter()
                .map(|tok| line.matches(tok).count())
                .sum::<usize>()
        })
        .sum()
}
