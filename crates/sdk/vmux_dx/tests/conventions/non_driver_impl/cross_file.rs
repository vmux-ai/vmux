use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use super::{
    NON_DRIVER_IMPL_MAX_LINES, ParsedFileImpls, audit_parsed_non_driver_impls,
    format_digest_prefix, module_path_of, parsed_crate_fixture, repeated_methods,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TypeOwnerKey {
    pub(super) owner: String,
    pub(super) type_name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CrossFileImplStats {
    pub(super) methods: usize,
    pub(super) lines: usize,
    pub(super) files: BTreeSet<String>,
    pub(super) fingerprint: String,
}

#[derive(Default)]
struct CrossFileAccumulator {
    methods: usize,
    lines: usize,
    file_fingerprints: BTreeMap<String, String>,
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

pub(super) fn owner_key(owner: &str, type_name: &str) -> TypeOwnerKey {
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

pub(super) fn resolve_owner_file(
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

pub(super) fn aggregate_crate_cross_file_impls(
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

pub(super) fn evaluate_cross_file_impl(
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
