use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use super::Workspace;

#[test]
fn ui_components_avoid_hardcoded_english_default_prop_strings() {
    let root = Workspace::current().0;
    let components_dir = root.join("crates/sdk/vmux_ui/src/components");
    let forbidden = [
        "String::from(\"Select an option\")",
        "\"Select an option\".to_string()",
        "\"Reset\".to_string()",
    ];
    let mut violations = Vec::new();
    walk_rs(&components_dir, &mut |path, source| {
        let prod = source.split("#[cfg(test)]").next().unwrap_or(source);
        for (line_no, line) in prod.lines().enumerate() {
            for pattern in forbidden {
                if line.contains(pattern) {
                    violations.push(format!("{}:{}: {}", path.display(), line_no + 1, pattern));
                }
            }
        }
    });
    assert!(
        violations.is_empty(),
        "localize default component labels through vmux_ui::i18n instead of hardcoded English:\n{}",
        violations.join("\n")
    );
}

#[test]
fn ui_sources_do_not_introduce_new_non_terminal_ansi_or_amber_leaks() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut current: BTreeMap<String, usize> = BTreeMap::new();
    walk_rs(&crates_dir, &mut |path, source| {
        let Ok(rel) = path.strip_prefix(&root) else {
            return;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.contains("/vmux_terminal/") || rel_str.ends_with("/agent_accent.rs") {
            return;
        }
        let prod = source.split("#[cfg(test)]").next().unwrap_or(source);
        let count = count_token_leaks(prod);
        if count > 0 {
            current.insert(rel_str, count);
        }
    });

    let mut regressions = Vec::new();
    for (rel, count) in &current {
        let base_count = git_origin_main_file(&root, rel)
            .map(|src| {
                let prod = src.split("#[cfg(test)]").next().unwrap_or(&src);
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

fn git_origin_main_file(root: &Path, rel: &str) -> Option<String> {
    let output = Command::new("git")
        .args(["show", &format!("origin/main:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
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
