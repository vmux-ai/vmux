use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

fn write_file(root: &Path, relative: &str, contents: &[u8]) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

#[test]
fn fuzzy_matcher_scores_exact_prefix_boundary_and_subsequence_in_deterministic_order() {
    let matcher = FuzzyMatcher::from("handler");
    let candidates = [
        "docs/h/a/n/dler.md",
        "src/my_handler_util.rs",
        "src/handler_service.rs",
        "src/handler.rs",
        "handler",
    ];
    let mut scored: Vec<(i32, &str)> = candidates
        .iter()
        .filter_map(|candidate| {
            Some((
                FuzzyMatch::try_from((&matcher, *candidate)).ok()?.score,
                *candidate,
            ))
        })
        .collect();
    scored.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then(left.1.len().cmp(&right.1.len()))
            .then(left.1.cmp(right.1))
    });
    let ordered: Vec<&str> = scored.into_iter().map(|(_, path)| path).collect();
    assert_eq!(
        ordered,
        vec![
            "handler",
            "src/handler.rs",
            "src/handler_service.rs",
            "src/my_handler_util.rs",
            "docs/h/a/n/dler.md",
        ]
    );
}

#[test]
fn fuzzy_matcher_returns_accurate_highlight_indices_and_score_parity() {
    let matcher = FuzzyMatcher::from("cmd bar");
    let path = "crates/vmux_command/src/command_bar.rs";
    let indexed = IndexedPath::from((path.to_string(), false));
    let folded = indexed
        .folded
        .as_deref()
        .unwrap_or(indexed.relative.as_str());
    let fast_score = FuzzyMatch::try_from((&matcher, folded, indexed.mask))
        .expect("fast path matches")
        .score;
    let full = FuzzyMatch::try_from((&matcher, path)).expect("full path matches");
    assert_eq!(full.score, fast_score);

    let chars: Vec<char> = path.to_lowercase().chars().collect();
    let highlighted: String = full.indices.iter().map(|&idx| chars[idx]).collect();
    assert!(highlighted.contains('c'));
    assert!(highlighted.contains('m'));
    assert!(highlighted.contains('d'));
    assert!(highlighted.contains("bar"));
    let mut sorted = full.indices.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(full.indices, sorted);
}

#[test]
fn fuzzy_matcher_prefilter_never_rejects_unicode_or_ascii_matches() {
    let paths = [
        "crates/pkg_01/src/HandlerImpl42.rs",
        "docs/設定/readme.md",
        "notes/Café/index.ts",
        "notes/İstanbul/router.ts",
        "notes/Größe/view.rs",
    ];
    let queries = [
        "handler",
        "設定",
        "İstanbul",
        "Café",
        "Größe",
        "42",
        "router.ts",
    ];
    for query in queries {
        let matcher = FuzzyMatcher::from(query);
        for path in paths {
            let indexed = IndexedPath::from((path.to_string(), false));
            let folded = indexed
                .folded
                .as_deref()
                .unwrap_or(indexed.relative.as_str());
            let fast = FuzzyMatch::try_from((&matcher, folded, indexed.mask))
                .ok()
                .map(|hit| hit.score);
            let full = FuzzyMatch::try_from((&matcher, path))
                .ok()
                .map(|hit| hit.score);
            assert_eq!(
                fast, full,
                "parity mismatch for query={query:?} path={path:?}"
            );
        }
    }
}

#[test]
fn fuzzy_matcher_tie_breaks_deterministically_by_length_then_lexicographically() {
    let matcher = FuzzyMatcher::from("main");
    let mut index = WorkspaceFileIndex::default();
    for path in ["b/main.rs", "a/main.rs", "deep/dir/main.rs"] {
        index
            .paths
            .push(IndexedPath::from((path.to_string(), false)));
    }
    let WorkspaceFileSearch { hits, total } = WorkspaceFileSearch::from((&index, &matcher, 10));
    assert_eq!(total, 3);
    let names: Vec<&str> = hits.into_iter().map(|(_, p)| p.relative.as_str()).collect();
    assert_eq!(names, vec!["a/main.rs", "b/main.rs", "deep/dir/main.rs"]);
}

#[test]
fn workspace_file_index_respects_gitignore_hidden_max_entries_and_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write_file(dir.path(), ".gitignore", b"ignored/\n*.tmp\n");
    write_file(dir.path(), ".secret", b"hidden");
    write_file(dir.path(), "ignored/skip.rs", b"skip");
    write_file(dir.path(), "scratch.tmp", b"tmp");
    write_file(dir.path(), "src/main.rs", b"fn main() {}");
    write_file(dir.path(), "src/lib.rs", b"pub fn lib() {}");

    let index = WorkspaceFileIndex::from((dir.path(), FileWalkConfig::default()));
    let mut rels: Vec<String> = index
        .paths
        .iter()
        .map(|entry| {
            if entry.is_dir {
                format!("{}/", entry.relative)
            } else {
                entry.relative.clone()
            }
        })
        .collect();
    rels.sort();
    assert_eq!(rels, vec!["src/", "src/lib.rs", "src/main.rs"]);
    assert!(!index.partial);
    assert!(!index.canceled);

    let capped = WorkspaceFileIndex::from((
        dir.path(),
        FileWalkConfig {
            max_entries: Some(1),
            ..FileWalkConfig::default()
        },
    ));
    assert_eq!(capped.paths.len(), 1);
    assert!(capped.partial);
    assert!(!capped.canceled);

    let cancel = AtomicBool::new(true);
    let canceled = WorkspaceFileIndex::from((dir.path(), FileWalkConfig::default(), Some(&cancel)));
    assert!(canceled.paths.is_empty());
    assert!(canceled.partial);
    assert!(canceled.canceled);
}

#[test]
fn content_search_matches_literal_regex_whole_word_utf16_and_skips_binary_and_ignored() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write_file(dir.path(), ".gitignore", b"ignored.txt\n");
    write_file(dir.path(), "ignored.txt", b"needle");
    write_file(dir.path(), "blob.bin", b"need\0le needle");
    write_file(
        dir.path(),
        "src/lib.rs",
        "first\nlet \u{1F600} = \"needle\";  \nlet needles = 1;\n".as_bytes(),
    );

    let cancel = AtomicBool::new(false);
    let search = ContentSearch::try_from((
        dir.path().to_path_buf(),
        "needle",
        ContentSearchConfig {
            case_sensitive: true,
            whole_word: true,
            ..ContentSearchConfig::default()
        },
    ))
    .unwrap();
    let result = ContentSearchResult::from((&search, &cancel));
    assert!(!result.capped);
    assert!(!result.canceled);
    assert_eq!(result.files.len(), 1);
    let hits = &result.files[0].matches;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 2);
    assert_eq!(hits[0].col, 10);
    assert_eq!(hits[0].end_col, 16);
    assert_eq!(hits[0].preview, "let \u{1F600} = \"needle\";");
}

#[test]
fn content_search_honors_cancellation_and_rejects_empty_or_invalid_queries() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write_file(dir.path(), "a.rs", b"needle\n");
    write_file(dir.path(), "b.rs", b"needle\n");

    assert_eq!(
        ContentSearch::try_from((
            dir.path().to_path_buf(),
            "   ",
            ContentSearchConfig::default(),
        ))
        .err(),
        Some(ContentSearchError::EmptyQuery)
    );
    assert!(matches!(
        ContentSearch::try_from((
            dir.path().to_path_buf(),
            "[unclosed",
            ContentSearchConfig {
                regex: true,
                ..ContentSearchConfig::default()
            },
        )),
        Err(ContentSearchError::InvalidPattern(_))
    ));

    let search = ContentSearch::try_from((
        dir.path().to_path_buf(),
        "needle",
        ContentSearchConfig::default(),
    ))
    .unwrap();
    let pre_canceled = AtomicBool::new(true);
    let canceled = ContentSearchResult::from((&search, &pre_canceled));
    assert!(canceled.canceled);
    assert!(canceled.files.is_empty());

    let mid_cancel = AtomicBool::new(false);
    let mut streamed = 0usize;
    let ContentSearchStream {
        canceled: was_canceled,
        ..
    } = ContentSearchStream::from((
        &search,
        &mid_cancel,
        |path: &Path| fs::read_to_string(path).ok(),
        |_file: ContentSearchFile| {
            streamed += 1;
            mid_cancel.store(true, Ordering::Relaxed);
        },
    ));
    assert_eq!(streamed, 1);
    assert!(was_canceled);
}

#[test]
fn file_walk_find_first_skips_hidden_and_directories() {
    let dir = tempfile::tempdir().unwrap();
    write_file(dir.path(), ".hidden.md", b"hidden");
    write_file(dir.path(), "notes/guide.md", b"# Guide");
    write_file(dir.path(), "notes/code.rs", b"fn main() {}");

    let found = FileWalkMatch::try_from((
        FileWalkConfig {
            include_dirs: false,
            max_entries: None,
            ..FileWalkConfig::default()
        },
        dir.path(),
        |path: &Path, is_dir: bool| {
            !is_dir && path.extension().and_then(|ext| ext.to_str()) == Some("md")
        },
    ))
    .ok()
    .map(|found| found.0);
    assert_eq!(found, Some(dir.path().join("notes/guide.md")));
}

#[test]
fn content_search_enforces_per_file_and_global_match_caps() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    write_file(dir.path(), "a.rs", b"hit\nhit\nhit\nhit\n");
    write_file(dir.path(), "b.rs", b"hit\nhit\nhit\n");

    let cancel = AtomicBool::new(false);
    let search = ContentSearch::try_from((
        dir.path().to_path_buf(),
        "hit",
        ContentSearchConfig {
            max_matches: 3,
            max_matches_per_file: 2,
            ..ContentSearchConfig::default()
        },
    ))
    .unwrap();
    let result = ContentSearchResult::from((&search, &cancel));
    let total_hits: usize = result.files.iter().map(|file| file.matches.len()).sum();
    assert_eq!(total_hits, 3);
    assert!(result.files.iter().any(|file| file.capped));
}
