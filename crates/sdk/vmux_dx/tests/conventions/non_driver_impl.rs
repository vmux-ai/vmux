use quote::ToTokens;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use syn::{
    Attribute, Fields, File, ImplItem, ImplItemFn, Item, ItemEnum, ItemType, ItemUnion, Type,
};

use super::Workspace;
use super::file_size::collect_token_lines;

const NON_DRIVER_IMPL_MAX_LINES: usize = 100;
const NON_DRIVER_UNIT_IMPL_MAX_LINES: usize = 15;
const NON_DRIVER_UNIT_IMPL_MAX_METHODS: usize = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InherentImplStats {
    methods: usize,
    lines: usize,
    fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TypeOwnerKey {
    owner: String,
    type_name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CrossFileImplStats {
    methods: usize,
    lines: usize,
    files: BTreeSet<String>,
    fingerprint: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NonDriverImplViolationKind {
    UnitStructBag,
    OversizedImpl,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NonDriverImplAudit {
    type_name: String,
    kind: NonDriverImplViolationKind,
    methods: usize,
    lines: usize,
    fingerprint: String,
}

#[derive(Clone, Debug, Default)]
struct ParsedFileImpls {
    is_driver: bool,
    defined_types: BTreeSet<String>,
    unit_structs: BTreeSet<String>,
    explicit_remote: BTreeSet<String>,
    impls: BTreeMap<String, InherentImplStats>,
}

#[test]
fn non_driver_inherent_impls_stay_minimal_and_avoid_unit_struct_bags() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let base_ref = resolve_base_ref(&root);
    let mut crates: BTreeMap<String, BTreeMap<String, ParsedFileImpls>> = BTreeMap::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let crate_dir = crate_dir_of(&rel);
        let parsed = parse_file_impls(&file, is_driver_source(rel_path));
        crates.entry(crate_dir).or_default().insert(rel, parsed);
    });

    let mut current_cross_by_crate = BTreeMap::new();
    let mut crates_needing_base = BTreeSet::new();
    for (crate_dir, files) in &crates {
        let has_per_file = files
            .values()
            .any(|parsed| !parsed.is_driver && !audit_parsed_non_driver_impls(parsed).is_empty());
        let aggregated = aggregate_crate_cross_file_impls(crate_dir, files);
        if has_per_file || aggregated.values().any(|stat| stat.files.len() >= 2) {
            crates_needing_base.insert(crate_dir.clone());
        }
        current_cross_by_crate.insert(crate_dir.clone(), aggregated);
    }

    let base_crates = load_base_crates_files(&root, &base_ref, &crates_needing_base);
    let mut violations = Vec::new();
    for crate_dir in &crates_needing_base {
        let Some(files) = crates.get(crate_dir) else {
            continue;
        };
        let base_files = base_crates.get(crate_dir);
        collect_per_file_violations(files, base_files, &mut violations);
        if let Some(current_cross) = current_cross_by_crate.get(crate_dir) {
            let base_cross = base_files
                .map(|map| aggregate_crate_cross_file_impls(crate_dir, map))
                .unwrap_or_default();
            for (key, stat) in current_cross {
                if let Some(error) = evaluate_cross_file_impl(key, stat, base_cross.get(key)) {
                    violations.push(error);
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "big inherent impls, cross-file split inherent impls, and unit-struct method bags are only allowed under src/driver.rs or src/driver/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn non_driver_impl_audit_rejects_unit_struct_bags_and_oversized_impls() {
    let unit_bag = syn::parse_file(
        "struct CliFormatter;\nimpl CliFormatter { fn render(t: &str) -> String { t.into() } fn error(t: &str) -> String { t.into() } }",
    )
    .unwrap();
    let unit_audits = audit_non_driver_impls(&unit_bag);
    assert_eq!(unit_audits.len(), 1);
    assert_eq!(unit_audits[0].type_name, "CliFormatter");
    assert_eq!(
        unit_audits[0].kind,
        NonDriverImplViolationKind::UnitStructBag
    );

    let big_methods = repeated_methods("m", 40);
    let big_component = syn::parse_file(&format!(
        "struct Title(String);\nimpl Title {{\n{big_methods}}}\n"
    ))
    .unwrap();
    let big_audits = audit_non_driver_impls(&big_component);
    assert_eq!(big_audits.len(), 1);
    assert_eq!(big_audits[0].type_name, "Title");
    assert_eq!(
        big_audits[0].kind,
        NonDriverImplViolationKind::OversizedImpl
    );
    assert!(big_audits[0].lines > NON_DRIVER_IMPL_MAX_LINES);

    let small_component = syn::parse_file(
        "struct Title(String);\nimpl Title { fn from_prompt(t: &str) -> Option<Self> { (!t.is_empty()).then(|| Self(t.into())) } }\n#[cfg(test)] mod tests { struct TestBag; impl TestBag { fn a() {} fn b() {} } }",
    )
    .unwrap();
    assert!(audit_non_driver_impls(&small_component).is_empty());

    for (path, expected) in [
        ("crates/app/vmux_cli/src/driver.rs", true),
        ("crates/feature/vmux_acp/src/driver/acp.rs", true),
        ("crates/app/vmux_cli/src/agent/format.rs", false),
        ("crates/feature/vmux_session/src/session.rs", false),
    ] {
        assert_eq!(is_driver_source(Path::new(path)), expected);
    }
}

#[test]
fn non_driver_impl_ratchet_allows_unchanged_or_shrinking_legacy_and_rejects_growth() {
    let audit = NonDriverImplAudit {
        type_name: "Legacy".into(),
        kind: NonDriverImplViolationKind::OversizedImpl,
        methods: 6,
        lines: 140,
        fingerprint: "fp-current".into(),
    };
    let cases = [
        (Some(impl_stat(6, 140, "fp-current")), false),
        (Some(impl_stat(7, 160, "fp-old")), false),
        (Some(impl_stat(5, 120, "fp-old")), true),
        (Some(impl_stat(6, 140, "fp-different")), true),
        (None, true),
    ];
    for (base, expect_error) in cases {
        let result = evaluate_non_driver_impl("crates/x/src/a.rs", &audit, base.as_ref());
        assert_eq!(result.is_some(), expect_error);
    }
}

#[test]
fn cross_file_aggregation_catches_split_evasion_and_preserves_distinct_same_named_types() {
    let part_a = repeated_methods("a", 15);
    let part_b = repeated_methods("b", 15);
    let oversized_files = parsed_crate_fixture(&[
        (
            "crates/demo/src/foo.rs",
            &format!("struct Foo(usize);\nimpl Foo {{\n{part_a}}}\n"),
        ),
        (
            "crates/demo/src/foo/extra.rs",
            &format!("impl Foo {{\n{part_b}}}\n"),
        ),
    ]);
    for parsed in oversized_files.values() {
        assert!(audit_parsed_non_driver_impls(parsed).is_empty());
    }
    let oversized = aggregate_crate_cross_file_impls("crates/demo", &oversized_files);
    let foo_key = owner_key("crates/demo/src/foo.rs", "Foo");
    assert_eq!(oversized[&foo_key].files.len(), 2);
    assert!(oversized[&foo_key].lines > NON_DRIVER_IMPL_MAX_LINES);
    assert!(evaluate_cross_file_impl(&foo_key, &oversized[&foo_key], None).is_some());

    let small_files = parsed_crate_fixture(&[
        (
            "crates/demo/src/small.rs",
            &format!(
                "struct SmallSplit(usize);\nimpl SmallSplit {{\n{}}}\n",
                repeated_methods("a", 10)
            ),
        ),
        (
            "crates/demo/src/small/more.rs",
            &format!("impl SmallSplit {{\n{}}}\n", repeated_methods("b", 10)),
        ),
    ]);
    let small = aggregate_crate_cross_file_impls("crates/demo", &small_files);
    let small_key = owner_key("crates/demo/src/small.rs", "SmallSplit");
    assert_eq!(small[&small_key].files.len(), 2);
    assert!(small[&small_key].lines <= NON_DRIVER_IMPL_MAX_LINES);
    assert!(evaluate_cross_file_impl(&small_key, &small[&small_key], None).is_some());

    let distinct_files = parsed_crate_fixture(&[
        (
            "crates/demo/src/channel.rs",
            &format!("struct Declaration;\nimpl Declaration {{\n{part_a}}}\n"),
        ),
        (
            "crates/demo/src/plugin.rs",
            &format!("struct Declaration;\nimpl Declaration {{\n{part_b}}}\n"),
        ),
    ]);
    let distinct = aggregate_crate_cross_file_impls("crates/demo", &distinct_files);
    assert_eq!(distinct.len(), 2);
    for (key, stat) in &distinct {
        assert_eq!(stat.files.len(), 1);
        assert!(stat.lines <= NON_DRIVER_IMPL_MAX_LINES);
        assert!(evaluate_cross_file_impl(key, stat, None).is_none());
    }
}

#[test]
fn cross_file_aggregation_disambiguates_remote_impls_and_query_data_items() {
    let files = parsed_crate_fixture(&[
        (
            "crates/demo/src/conversation/transcript.rs",
            "struct Transcript; impl Transcript { fn a(&self) -> usize { 1 } }",
        ),
        (
            "crates/demo/src/ui/state/transcript.rs",
            "struct Transcript; impl Transcript { fn b(&self) -> usize { 2 } }",
        ),
        (
            "crates/demo/src/ui/state/scroll_state.rs",
            "impl Transcript { fn c(&self) -> usize { 3 } }",
        ),
    ]);
    let disambiguated = aggregate_crate_cross_file_impls("crates/demo", &files);
    let conv_key = owner_key("crates/demo/src/conversation/transcript.rs", "Transcript");
    let ui_key = owner_key("crates/demo/src/ui/state/transcript.rs", "Transcript");
    assert_eq!(disambiguated[&conv_key].files.len(), 1);
    assert_eq!(disambiguated[&ui_key].files.len(), 2);
    assert!(evaluate_cross_file_impl(&conv_key, &disambiguated[&conv_key], None).is_none());
    assert!(evaluate_cross_file_impl(&ui_key, &disambiguated[&ui_key], None).is_some());

    let qd_files = parsed_crate_fixture(&[
        (
            "crates/demo/src/core.rs",
            "#[derive(QueryData)] struct EditCore { a: usize }",
        ),
        (
            "crates/demo/src/core/motion.rs",
            "impl EditCoreItem<'_, '_> { fn a(&self) -> usize { 1 } }",
        ),
        (
            "crates/demo/src/core/lines.rs",
            "impl EditCoreItem<'_, '_> { fn b(&self) -> usize { 2 } }",
        ),
        (
            "crates/demo/src/core/test_only.rs",
            "impl EditCoreItem<'_, '_> { #[cfg(test)] fn h(&self) -> usize { 3 } }",
        ),
    ]);
    let qd = aggregate_crate_cross_file_impls("crates/demo", &qd_files);
    let qd_key = owner_key("crates/demo/src/core.rs", "EditCoreItem");
    assert_eq!(qd[&qd_key].files.len(), 2);
    assert!(
        !qd[&qd_key]
            .files
            .contains("crates/demo/src/core/test_only.rs")
    );
    assert!(evaluate_cross_file_impl(&qd_key, &qd[&qd_key], None).is_some());
}

#[test]
fn cross_file_ratchet_allows_unchanged_or_shrinking_legacy_and_rejects_growth() {
    let key = owner_key("crates/x/src/legacy.rs", "Legacy");
    let one = &["crates/x/src/legacy.rs"][..];
    let two = &["crates/x/src/legacy.rs", "crates/x/src/legacy/extra.rs"][..];
    let three = &[
        "crates/x/src/legacy.rs",
        "crates/x/src/legacy/extra.rs",
        "crates/x/src/legacy/more.rs",
    ][..];
    let current = cross_stat(two, 10, 140, "fp-current");
    let cases = [
        (&current, Some(current.clone()), false),
        (&current, Some(cross_stat(two, 11, 160, "fp-old")), false),
        (&current, Some(cross_stat(three, 10, 140, "fp-old")), false),
        (&current, Some(cross_stat(two, 9, 120, "fp-old")), true),
        (&current, Some(cross_stat(three, 9, 120, "fp-old")), true),
        (
            &current,
            Some(cross_stat(two, 10, 140, "fp-different")),
            true,
        ),
        (&current, Some(cross_stat(one, 10, 160, "fp-single")), true),
        (&current, None, true),
    ];
    for (cur, base, expect_error) in cases {
        assert_eq!(
            evaluate_cross_file_impl(&key, cur, base.as_ref()).is_some(),
            expect_error
        );
    }
    let added_file = cross_stat(three, 10, 120, "fp-new");
    assert!(evaluate_cross_file_impl(&key, &added_file, Some(&current)).is_some());
}

fn impl_stat(methods: usize, lines: usize, fingerprint: &str) -> InherentImplStats {
    InherentImplStats {
        methods,
        lines,
        fingerprint: fingerprint.into(),
    }
}

fn owner_key(owner: &str, type_name: &str) -> TypeOwnerKey {
    TypeOwnerKey {
        owner: owner.into(),
        type_name: type_name.into(),
    }
}

fn cross_stat(files: &[&str], methods: usize, lines: usize, fp: &str) -> CrossFileImplStats {
    CrossFileImplStats {
        methods,
        lines,
        files: files.iter().map(|path| (*path).to_string()).collect(),
        fingerprint: fp.into(),
    }
}

fn repeated_methods(prefix: &str, count: usize) -> String {
    let mut methods = String::new();
    for i in 0..count {
        methods.push_str(&format!(
            "fn {prefix}{i}(&self) -> usize {{\n    let a = {i};\n    a + 1\n}}\n"
        ));
    }
    methods
}

fn parsed_crate_fixture(sources: &[(&str, &str)]) -> BTreeMap<String, ParsedFileImpls> {
    let mut files = BTreeMap::new();
    for (rel, source) in sources {
        let parsed = syn::parse_file(source).unwrap();
        files.insert(
            (*rel).to_string(),
            parse_file_impls(&parsed, is_driver_source(Path::new(rel))),
        );
    }
    files
}

fn collect_per_file_violations(
    files: &BTreeMap<String, ParsedFileImpls>,
    base_files: Option<&BTreeMap<String, ParsedFileImpls>>,
    violations: &mut Vec<String>,
) {
    for (rel, parsed) in files {
        if parsed.is_driver {
            continue;
        }
        let audits = audit_parsed_non_driver_impls(parsed);
        if audits.is_empty() {
            continue;
        }
        let base = base_files.and_then(|map| map.get(rel));
        for audit in audits {
            let base_stat = base.and_then(|file| file.impls.get(&audit.type_name));
            if let Some(error) = evaluate_non_driver_impl(rel, &audit, base_stat) {
                violations.push(error);
            }
        }
    }
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if !path
                .file_name()
                .and_then(|v| v.to_str())
                .is_some_and(is_excluded_dir)
            {
                walk_production_sources(&path, root, visit_file);
            }
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if is_production_source_path(rel)
            && let Ok(source) = std::fs::read_to_string(&path)
        {
            visit_file(rel, &source);
        }
    }
}

fn is_excluded_dir(name: &str) -> bool {
    matches!(name, "target" | "tests" | "benches" | "examples" | "lints")
}

fn is_production_source_path(rel: &Path) -> bool {
    let Some(name) = rel.file_name().and_then(|value| value.to_str()) else {
        return false;
    };
    if rel.extension().and_then(|value| value.to_str()) != Some("rs")
        || name == "build.rs"
        || name == "tests.rs"
        || name.ends_with("_test.rs")
        || name.ends_with("_tests.rs")
    {
        return false;
    }
    !rel.components()
        .any(|component| component.as_os_str().to_str().is_some_and(is_excluded_dir))
}

fn is_driver_source(rel: &Path) -> bool {
    let stem = rel
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if stem == "driver" || matches!(stem, "macos" | "linux" | "windows" | "unix") {
        return true;
    }
    rel.parent().is_some_and(|parent| {
        parent.components().any(|component| {
            component
                .as_os_str()
                .to_str()
                .is_some_and(|name| matches!(name, "driver" | "storage"))
        })
    })
}

fn crate_dir_of(rel: &str) -> String {
    if let Some((prefix, _)) = rel.split_once("/src/") {
        return prefix.to_string();
    }
    Path::new(rel)
        .parent()
        .map(|parent| parent.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

fn module_path_of(rel: &str) -> Vec<&str> {
    let within_src = rel.split_once("/src/").map(|(_, rest)| rest).unwrap_or(rel);
    let trimmed = within_src.strip_suffix(".rs").unwrap_or(within_src);
    let mut parts: Vec<&str> = trimmed.split('/').filter(|part| !part.is_empty()).collect();
    if matches!(parts.last().copied(), Some("lib" | "main" | "mod")) {
        parts.pop();
    }
    parts
}

fn legacy_path_candidates(path: &str) -> Vec<String> {
    let mut candidates = vec![path.to_string()];
    for (prefix, replacement) in [
        ("crates/sdk/", "crates/util/"),
        ("crates/sdk/", "crates/feature/"),
        ("crates/product/app/", "crates/app/"),
        ("crates/product/feature/", "crates/feature/"),
        ("crates/product/", "crates/util/"),
    ] {
        if let Some(rest) = path.strip_prefix(prefix) {
            candidates.push(format!("{replacement}{rest}"));
        }
    }
    candidates
}

fn resolve_base_ref(root: &Path) -> String {
    if let Ok(output) = Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        && output.status.success()
        && let Ok(sha) = String::from_utf8(output.stdout)
    {
        let trimmed = sha.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::from("origin/main")
}

fn list_base_crate_paths(root: &Path, base_ref: &str, crate_dir: &str) -> Vec<(String, String)> {
    for candidate in legacy_path_candidates(crate_dir) {
        let args = [
            "-c",
            "core.quotepath=false",
            "ls-tree",
            "-r",
            "--name-only",
            base_ref,
            "--",
            &candidate,
        ];
        let Ok(out) = Command::new("git").args(args).current_dir(root).output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let Ok(listing) = String::from_utf8(out.stdout) else {
            continue;
        };
        let mut pairs = Vec::new();
        for git_path in listing.lines() {
            if is_production_source_path(Path::new(git_path)) {
                let mapped = git_path
                    .strip_prefix(&candidate)
                    .map_or_else(|| git_path.to_string(), |rest| format!("{crate_dir}{rest}"));
                pairs.push((git_path.to_string(), mapped));
            }
        }
        if !pairs.is_empty() {
            return pairs;
        }
    }
    Vec::new()
}

fn read_git_blobs(root: &Path, base_ref: &str, git_paths: &[String]) -> BTreeMap<String, String> {
    let mut blobs = BTreeMap::new();
    if git_paths.is_empty() {
        return blobs;
    }
    let Ok(mut child) = Command::new("git")
        .args(["cat-file", "--batch"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    else {
        return blobs;
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.wait();
        return blobs;
    };
    std::thread::scope(|scope| {
        scope.spawn(move || {
            for path in git_paths {
                if writeln!(stdin, "{base_ref}:{path}").is_err() {
                    break;
                }
            }
        });
        let mut reader = BufReader::new(stdout);
        let mut header = String::new();
        for path in git_paths {
            header.clear();
            if reader.read_line(&mut header).unwrap_or(0) == 0 {
                break;
            }
            let parts: Vec<&str> = header.split_whitespace().collect();
            if parts.len() < 3 || parts[1] != "blob" {
                continue;
            }
            let Ok(size) = parts[2].parse::<usize>() else {
                break;
            };
            let mut content = vec![0u8; size];
            let mut trailing = [0u8; 1];
            if reader.read_exact(&mut content).is_err() || reader.read_exact(&mut trailing).is_err()
            {
                break;
            }
            if let Ok(source) = String::from_utf8(content) {
                blobs.insert(path.clone(), source);
            }
        }
    });
    let _ = child.wait();
    blobs
}

fn load_base_crates_files(
    root: &Path,
    base_ref: &str,
    crate_dirs: &BTreeSet<String>,
) -> BTreeMap<String, BTreeMap<String, ParsedFileImpls>> {
    let mut requests = Vec::new();
    let mut unique_git_paths = BTreeSet::new();
    for crate_dir in crate_dirs {
        for (git_path, mapped_rel) in list_base_crate_paths(root, base_ref, crate_dir) {
            unique_git_paths.insert(git_path.clone());
            requests.push((crate_dir.clone(), git_path, mapped_rel));
        }
    }
    let ordered_paths: Vec<String> = unique_git_paths.into_iter().collect();
    let blobs = read_git_blobs(root, base_ref, &ordered_paths);
    let mut result: BTreeMap<String, BTreeMap<String, ParsedFileImpls>> = BTreeMap::new();
    for (crate_dir, git_path, mapped_rel) in requests {
        if let Some(source) = blobs.get(&git_path)
            && let Ok(file) = syn::parse_file(source)
        {
            let parsed = parse_file_impls(&file, is_driver_source(Path::new(&mapped_rel)));
            result
                .entry(crate_dir)
                .or_default()
                .insert(mapped_rel, parsed);
        }
    }
    result
}

fn resolve_owner_file(
    crate_dir: &str,
    impl_file: &str,
    type_name: &str,
    explicit_remote: bool,
    defs_by_type: &BTreeMap<String, BTreeSet<String>>,
) -> String {
    let Some(def_files) = defs_by_type.get(type_name) else {
        return crate_dir.to_string();
    };
    if !explicit_remote && def_files.contains(impl_file) {
        return impl_file.to_string();
    }
    let impl_mod = module_path_of(impl_file);
    let mut best: Option<((bool, usize, usize), &String)> = None;
    for candidate in def_files {
        if explicit_remote && candidate == impl_file {
            continue;
        }
        let cand_mod = module_path_of(candidate);
        let common = impl_mod
            .iter()
            .zip(cand_mod.iter())
            .take_while(|(left, right)| left == right)
            .count();
        let is_ancestor = cand_mod.len() < impl_mod.len() && common == cand_mod.len();
        let distance = (impl_mod.len() - common) + (cand_mod.len() - common);
        let score = (is_ancestor, common, usize::MAX - distance);
        if best.is_none_or(|(best_score, best_path)| {
            score > best_score || (score == best_score && candidate < best_path)
        }) {
            best = Some((score, candidate));
        }
    }
    best.map(|(_, path)| path.clone())
        .unwrap_or_else(|| crate_dir.to_string())
}

#[derive(Default)]
struct CrossFileAccumulator {
    methods: usize,
    lines: usize,
    file_fingerprints: BTreeMap<String, String>,
}

fn aggregate_crate_cross_file_impls(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedFileImpls>,
) -> BTreeMap<TypeOwnerKey, CrossFileImplStats> {
    let mut defs_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (rel, parsed) in files {
        for ty in &parsed.defined_types {
            defs_by_type
                .entry(ty.clone())
                .or_default()
                .insert(rel.clone());
        }
    }
    let mut grouped: BTreeMap<TypeOwnerKey, CrossFileAccumulator> = BTreeMap::new();
    for (rel, parsed) in files {
        if parsed.is_driver {
            continue;
        }
        for (type_name, stat) in &parsed.impls {
            if stat.methods == 0 {
                continue;
            }
            let remote = parsed.explicit_remote.contains(type_name);
            let owner = resolve_owner_file(crate_dir, rel, type_name, remote, &defs_by_type);
            let entry = grouped.entry(owner_key(&owner, type_name)).or_default();
            entry.methods += stat.methods;
            entry.lines += stat.lines;
            entry
                .file_fingerprints
                .insert(rel.clone(), stat.fingerprint.clone());
        }
    }
    let mut stats = BTreeMap::new();
    for (key, acc) in grouped {
        let mut hasher = Sha256::new();
        for (rel, fingerprint) in &acc.file_fingerprints {
            hasher.update(rel.as_bytes());
            hasher.update(b":");
            hasher.update(fingerprint.as_bytes());
            hasher.update(b"\n");
        }
        let fingerprint = format_digest_prefix(&hasher.finalize());
        let files = acc.file_fingerprints.into_keys().collect();
        stats.insert(
            key,
            CrossFileImplStats {
                methods: acc.methods,
                lines: acc.lines,
                files,
                fingerprint,
            },
        );
    }
    stats
}

fn evaluate_cross_file_impl(
    key: &TypeOwnerKey,
    current: &CrossFileImplStats,
    base: Option<&CrossFileImplStats>,
) -> Option<String> {
    if current.files.len() < 2 {
        return None;
    }
    if let Some(base) = base
        && base.files.len() >= 2
    {
        let unchanged = base.fingerprint == current.fingerprint;
        let shrank = (current.lines < base.lines && current.files.len() <= base.files.len())
            || (current.files.len() < base.files.len() && current.lines <= base.lines);
        if unchanged || shrank {
            return None;
        }
    }
    let files = current.files.iter().cloned().collect::<Vec<_>>().join(", ");
    let reason = if current.lines > NON_DRIVER_IMPL_MAX_LINES {
        format!(
            "max {NON_DRIVER_IMPL_MAX_LINES} lines in a single file outside src/driver.rs or src/driver/"
        )
    } else {
        String::from("do not split inherent impls across multiple non-driver files")
    };
    Some(format!(
        "{} (`{}`): cross-file split inherent impl has {} production token lines across {} methods in {} files [{files}] ({reason})",
        key.owner,
        key.type_name,
        current.lines,
        current.methods,
        current.files.len(),
    ))
}

fn evaluate_non_driver_impl(
    rel: &str,
    audit: &NonDriverImplAudit,
    base: Option<&InherentImplStats>,
) -> Option<String> {
    if let Some(base) = base {
        let base_exceeded = match audit.kind {
            NonDriverImplViolationKind::UnitStructBag => {
                base.lines > NON_DRIVER_UNIT_IMPL_MAX_LINES
                    || base.methods > NON_DRIVER_UNIT_IMPL_MAX_METHODS
            }
            NonDriverImplViolationKind::OversizedImpl => base.lines > NON_DRIVER_IMPL_MAX_LINES,
        };
        let unchanged = base.fingerprint == audit.fingerprint;
        let shrank = audit.lines < base.lines;
        if base_exceeded && (unchanged || shrank) {
            return None;
        }
    }
    let detail = match audit.kind {
        NonDriverImplViolationKind::UnitStructBag => format!(
            "{rel}: unit struct `{}` has an inherent impl with {} methods ({} production token lines; max {} method and {} lines outside src/driver.rs or src/driver/)",
            audit.type_name,
            audit.methods,
            audit.lines,
            NON_DRIVER_UNIT_IMPL_MAX_METHODS,
            NON_DRIVER_UNIT_IMPL_MAX_LINES,
        ),
        NonDriverImplViolationKind::OversizedImpl => format!(
            "{rel}: inherent impl on `{}` has {} production token lines across {} methods (max {} outside src/driver.rs or src/driver/)",
            audit.type_name, audit.lines, audit.methods, NON_DRIVER_IMPL_MAX_LINES,
        ),
    };
    Some(detail)
}

fn audit_non_driver_impls(file: &File) -> Vec<NonDriverImplAudit> {
    audit_parsed_non_driver_impls(&parse_file_impls(file, false))
}

fn audit_parsed_non_driver_impls(parsed: &ParsedFileImpls) -> Vec<NonDriverImplAudit> {
    let mut audits = Vec::new();
    for (type_name, stat) in &parsed.impls {
        let kind = if parsed.unit_structs.contains(type_name)
            && (stat.methods > NON_DRIVER_UNIT_IMPL_MAX_METHODS
                || stat.lines > NON_DRIVER_UNIT_IMPL_MAX_LINES)
        {
            Some(NonDriverImplViolationKind::UnitStructBag)
        } else if stat.lines > NON_DRIVER_IMPL_MAX_LINES {
            Some(NonDriverImplViolationKind::OversizedImpl)
        } else {
            None
        };
        if let Some(kind) = kind {
            audits.push(NonDriverImplAudit {
                type_name: type_name.clone(),
                kind,
                methods: stat.methods,
                lines: stat.lines,
                fingerprint: stat.fingerprint.clone(),
            });
        }
    }
    audits
}

fn format_digest_prefix(digest: &[u8]) -> String {
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parse_file_impls(file: &File, is_driver: bool) -> ParsedFileImpls {
    let mut collector = InherentImplCollector {
        collect_impls: !is_driver,
        ..Default::default()
    };
    collector.collect_items(&file.items);
    let impls = collector
        .impls
        .into_iter()
        .map(|(type_name, acc)| (type_name, acc.into_stats()))
        .collect();
    ParsedFileImpls {
        is_driver,
        defined_types: collector.defined_types,
        unit_structs: collector.unit_structs,
        explicit_remote: collector.explicit_remote,
        impls,
    }
}

#[derive(Default)]
struct ImplAccumulator {
    methods: usize,
    lines: BTreeSet<usize>,
    tokens: String,
}

impl ImplAccumulator {
    fn record_method(&mut self, method: &ImplItemFn) {
        self.methods += 1;
        let stream = method.to_token_stream();
        collect_token_lines(stream.clone(), &mut self.lines);
        self.tokens.push_str(&stream.to_string());
        self.tokens.push('\n');
    }

    fn into_stats(self) -> InherentImplStats {
        let mut hasher = Sha256::new();
        hasher.update(self.tokens.as_bytes());
        InherentImplStats {
            methods: self.methods,
            lines: self.lines.len(),
            fingerprint: format_digest_prefix(&hasher.finalize()),
        }
    }
}

#[derive(Default)]
struct InherentImplCollector {
    collect_impls: bool,
    defined_types: BTreeSet<String>,
    unit_structs: BTreeSet<String>,
    explicit_remote: BTreeSet<String>,
    impls: BTreeMap<String, ImplAccumulator>,
}

impl InherentImplCollector {
    fn collect_items(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Mod(module) if !is_test_cfg(&module.attrs) => {
                    if let Some((_, nested)) = &module.content {
                        self.collect_items(nested);
                    }
                }
                Item::Struct(item_struct) if !is_test_cfg(&item_struct.attrs) => {
                    let name = item_struct.ident.to_string();
                    if derives_query_data(&item_struct.attrs) {
                        self.defined_types.insert(format!("{name}Item"));
                        self.defined_types.insert(format!("{name}ReadOnlyItem"));
                    }
                    if matches!(item_struct.fields, Fields::Unit) {
                        self.unit_structs.insert(name.clone());
                    }
                    self.defined_types.insert(name);
                }
                Item::Enum(ItemEnum { attrs, ident, .. })
                | Item::Union(ItemUnion { attrs, ident, .. })
                | Item::Type(ItemType { attrs, ident, .. })
                    if !is_test_cfg(attrs) =>
                {
                    self.defined_types.insert(ident.to_string());
                }
                Item::Impl(item_impl)
                    if self.collect_impls
                        && !is_test_cfg(&item_impl.attrs)
                        && item_impl.trait_.is_none() =>
                {
                    let Some((type_name, remote)) = impl_type_target(&item_impl.self_ty) else {
                        continue;
                    };
                    if remote {
                        self.explicit_remote.insert(type_name.clone());
                    }
                    let entry = self.impls.entry(type_name).or_default();
                    for member in &item_impl.items {
                        if let ImplItem::Fn(method) = member
                            && !is_test_cfg(&method.attrs)
                        {
                            entry.record_method(method);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn impl_type_target(ty: &Type) -> Option<(String, bool)> {
    match ty {
        Type::Path(path) => {
            let type_name = path.path.segments.last()?.ident.to_string();
            let first = path.path.segments.first().map(|s| s.ident.to_string());
            let remote =
                path.path.segments.len() > 1 && matches!(first.as_deref(), Some("super" | "crate"));
            Some((type_name, remote))
        }
        Type::Group(group) => impl_type_target(&group.elem),
        Type::Paren(paren) => impl_type_target(&paren.elem),
        _ => None,
    }
}

fn derives_query_data(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("derive")
            && attr
                .meta
                .to_token_stream()
                .to_string()
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|ident| ident == "QueryData")
    })
}

fn is_test_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || (attr.path().is_ident("cfg")
                && attr.meta.to_token_stream().to_string().contains("test"))
    })
}
