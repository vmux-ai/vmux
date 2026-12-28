use std::fs;
use std::path::Path;

pub(super) use workspace_index::workspace_index;

#[path = "support/ast.rs"]
pub(super) mod ast;
#[path = "support/git.rs"]
pub(super) mod git;
#[path = "support/ratchet.rs"]
pub(super) mod ratchet;
#[path = "support/workspace_index.rs"]
pub(super) mod workspace_index;

#[test]
fn no_empty_baseline_files() {
    let root = workspace_index().root();
    let dirs = [
        root.join("crates/sdk/vmux_dx/tests/conventions"),
        root.join("crates/sdk/vmux_dx/lints"),
    ];
    let mut empty_baselines = Vec::new();
    for dir in dirs {
        collect_empty_baselines(&dir, root, &mut empty_baselines);
    }
    empty_baselines.sort();

    assert!(
        empty_baselines.is_empty(),
        "empty `.baseline` files must be deleted and promoted to direct zero-debt assertions:\n{}",
        empty_baselines.join("\n")
    );
}

fn collect_empty_baselines(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let entries = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", dir.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| {
            panic!(
                "failed to read directory entry in {}: {error}",
                dir.display()
            )
        });
        let path = entry.path();
        if path.is_dir() {
            collect_empty_baselines(&path, root, out);
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("baseline") {
            continue;
        }
        let content = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        if !has_active_baseline_entry(&content) {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
}

fn has_active_baseline_entry(content: &str) -> bool {
    content.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty() && !trimmed.starts_with('#')
    })
}

#[test]
fn no_empty_baseline_files_ignores_comments_and_blank_lines() {
    assert!(!has_active_baseline_entry(""));
    assert!(!has_active_baseline_entry("   \n\t\n"));
    assert!(!has_active_baseline_entry(
        "# header comment\n  # indented comment\n\n"
    ));
    assert!(has_active_baseline_entry(
        "# header comment\ncrates/sdk/vmux_a/src/lib.rs|1\n"
    ));
}
