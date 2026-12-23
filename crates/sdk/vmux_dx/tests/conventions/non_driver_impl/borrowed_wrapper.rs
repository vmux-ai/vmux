use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use super::cross_file::{TypeOwnerKey, owner_key, resolve_owner_file};
use super::{
    ParsedFileImpls, Workspace, crate_dir_of, format_digest_prefix, is_driver_source,
    load_base_crates_files, parse_file_impls, parsed_crate_fixture, read_git_blobs,
    resolve_base_ref, walk_production_sources,
};

const REF_WRAPPER_BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/lints/ref_wrapper.baseline";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BorrowedWrapperDef {
    pub(super) field_count: usize,
    pub(super) inner_types: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WrapperImplSummary {
    methods: usize,
    lines: usize,
    fingerprint: String,
    inner_types: Vec<String>,
    field_count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DuplicateGroupStats {
    wrappers: BTreeSet<TypeOwnerKey>,
    methods: usize,
    lines: usize,
    fingerprint: String,
}

#[derive(Default)]
struct WrapperAccumulator {
    methods: usize,
    lines: usize,
    file_fingerprints: BTreeMap<String, String>,
}

#[test]
fn borrowed_ref_wrappers_do_not_bypass_ecs_pure_data() {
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

    let mut current_ecs_by_crate = BTreeMap::new();
    let mut current_dup_by_crate = BTreeMap::new();
    let mut crates_needing_base = BTreeSet::new();
    for (crate_dir, files) in &crates {
        let ecs_wrappers = collect_crate_ecs_wrappers(crate_dir, files);
        let dup_groups = collect_crate_duplicate_wrapper_groups(crate_dir, files);
        if !ecs_wrappers.is_empty() || dup_groups.values().any(|group| group.wrappers.len() >= 2) {
            crates_needing_base.insert(crate_dir.clone());
        }
        current_ecs_by_crate.insert(crate_dir.clone(), ecs_wrappers);
        current_dup_by_crate.insert(crate_dir.clone(), dup_groups);
    }

    let base_crates = load_base_crates_files(&root, &base_ref, &crates_needing_base);
    let mut violations = Vec::new();
    for crate_dir in &crates_needing_base {
        let base_files = base_crates.get(crate_dir);
        let base_ecs = base_files
            .map(|files| collect_crate_ecs_wrappers(crate_dir, files))
            .unwrap_or_default();
        if let Some(current_ecs) = current_ecs_by_crate.get(crate_dir) {
            for (key, summary) in current_ecs {
                if let Some(error) = evaluate_ecs_wrapper(key, summary, base_ecs.get(key)) {
                    violations.push(error);
                }
            }
        }
        let base_dups = base_files
            .map(|files| collect_crate_duplicate_wrapper_groups(crate_dir, files))
            .unwrap_or_default();
        if let Some(current_dups) = current_dup_by_crate.get(crate_dir) {
            for (inner_type, group) in current_dups {
                if let Some(error) = evaluate_duplicate_wrapper_group(
                    crate_dir,
                    inner_type,
                    group,
                    base_dups.get(inner_type),
                ) {
                    violations.push(error);
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "borrowed-reference wrappers must not bypass VMUX_ECS_PURE_DATA or duplicate wrappers for the same inner type:\n{}",
        violations.join("\n")
    );
}

#[test]
fn ref_wrapper_baseline_is_sorted_valid_and_never_grows() {
    let root = Workspace::current().0;
    let baseline_path = root.join(REF_WRAPPER_BASELINE_REL_PATH);
    let current_text = std::fs::read_to_string(&baseline_path)
        .expect("crates/sdk/vmux_dx/lints/ref_wrapper.baseline must exist");
    let current = parse_baseline_entries(&current_text).expect("valid ref_wrapper.baseline");
    assert!(
        current.is_empty(),
        "{REF_WRAPPER_BASELINE_REL_PATH} is drained and locked at 0; do not re-add entries"
    );
    let base_ref = resolve_base_ref(&root);
    let blobs = read_git_blobs(
        &root,
        &base_ref,
        &[REF_WRAPPER_BASELINE_REL_PATH.to_string()],
    );
    if let Some(base_text) = blobs.get(REF_WRAPPER_BASELINE_REL_PATH) {
        let base = parse_baseline_entries(base_text).expect("valid base ref_wrapper.baseline");
        let added: Vec<_> = current.difference(&base).cloned().collect();
        assert!(
            added.is_empty(),
            "ref_wrapper.baseline is frozen and may only shrink; remove newly added entries:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn ecs_borrowed_wrapper_rejects_new_and_growing_wrappers_and_allows_traits_and_system_params() {
    let new_component_wrapper = parsed_crate_fixture(&[(
        "crates/demo/src/model.rs",
        r#"
        #[derive(Component)]
        struct Counter(u32);

        struct CounterOps<'a>(&'a Counter);

        impl CounterOps<'_> {
            fn is_zero(&self) -> bool {
                self.0.0 == 0
            }
        }
        "#,
    )]);
    let ecs = collect_crate_ecs_wrappers("crates/demo", &new_component_wrapper);
    let key = owner_key("crates/demo/src/model.rs", "CounterOps");
    assert!(ecs.contains_key(&key));
    assert!(evaluate_ecs_wrapper(&key, &ecs[&key], None).is_some());

    let multi_ref_wrapper = parsed_crate_fixture(&[(
        "crates/demo/src/model.rs",
        r#"
        #[derive(Resource)]
        struct Settings { limit: u32 }

        struct SettingsCheck<'a> {
            settings: &'a mut Settings,
            label: &'a str,
        }

        impl SettingsCheck<'_> {
            fn bump(&mut self) {
                self.settings.limit += self.label.len() as u32;
            }
        }
        "#,
    )]);
    let multi_ecs = collect_crate_ecs_wrappers("crates/demo", &multi_ref_wrapper);
    let multi_key = owner_key("crates/demo/src/model.rs", "SettingsCheck");
    assert!(multi_ecs.contains_key(&multi_key));
    assert!(evaluate_ecs_wrapper(&multi_key, &multi_ecs[&multi_key], None).is_some());

    let allowed = parsed_crate_fixture(&[
        (
            "crates/demo/src/model.rs",
            r#"
            #[derive(Component)]
            struct Counter(u32);

            struct CounterFrom<'a>(&'a Counter);
            impl From<CounterFrom<'_>> for u32 {
                fn from(v: CounterFrom<'_>) -> Self { v.0.0 }
            }

            struct CounterCtor<'a>(&'a Counter);
            impl<'a> CounterCtor<'a> {
                fn new(c: &'a Counter) -> Self { Self(c) }
            }

            #[derive(SystemParam)]
            struct CounterAccess<'a> {
                counter: &'a Counter,
            }
            impl CounterAccess<'_> {
                fn value(&self) -> u32 { self.counter.0 }
            }

            struct CounterCursor<'a> {
                counter: &'a Counter,
                offset: usize,
            }
            impl CounterCursor<'_> {
                fn next(&self) -> usize { self.counter.0 as usize + self.offset }
            }

            #[cfg(test)]
            mod tests {
                use super::Counter;
                struct TestWrapper<'a>(&'a Counter);
                impl TestWrapper<'_> {
                    fn value(&self) -> u32 { self.0.0 }
                }
            }
            "#,
        ),
        (
            "crates/demo/src/driver/io.rs",
            r#"
            struct DriverWrapper<'a>(&'a Counter);
            impl DriverWrapper<'_> {
                fn dump(&self) -> u32 { self.0.0 }
            }
            "#,
        ),
    ]);
    assert!(collect_crate_ecs_wrappers("crates/demo", &allowed).is_empty());
}

#[test]
fn ecs_borrowed_wrapper_ratchet_allows_unchanged_or_shrinking_legacy_and_rejects_growth() {
    let base_files = parsed_crate_fixture(&[(
        "crates/demo/src/model.rs",
        r#"
        #[derive(Component)]
        struct Counter(u32);

        struct LegacyOps<'a>(&'a Counter);

        impl LegacyOps<'_> {
            fn a(&self) -> u32 {
                let x = self.0.0;
                x + 1
            }

            fn b(&self) -> u32 {
                self.0.0 + 2
            }
        }
        "#,
    )]);
    let shrunk_files = parsed_crate_fixture(&[(
        "crates/demo/src/model.rs",
        r#"
        #[derive(Component)]
        struct Counter(u32);

        struct LegacyOps<'a>(&'a Counter);

        impl LegacyOps<'_> {
            fn a(&self) -> u32 {
                self.0.0 + 1
            }
        }
        "#,
    )]);
    let grown_files = parsed_crate_fixture(&[(
        "crates/demo/src/model.rs",
        r#"
        #[derive(Component)]
        struct Counter(u32);

        struct LegacyOps<'a>(&'a Counter);

        impl LegacyOps<'_> {
            fn a(&self) -> u32 {
                let x = self.0.0;
                x + 1
            }

            fn b(&self) -> u32 {
                self.0.0 + 2
            }

            fn c(&self) -> u32 {
                self.0.0 + 3
            }
        }
        "#,
    )]);
    let key = owner_key("crates/demo/src/model.rs", "LegacyOps");
    let base = collect_crate_ecs_wrappers("crates/demo", &base_files);
    let shrunk = collect_crate_ecs_wrappers("crates/demo", &shrunk_files);
    let grown = collect_crate_ecs_wrappers("crates/demo", &grown_files);
    assert!(evaluate_ecs_wrapper(&key, &base[&key], base.get(&key)).is_none());
    assert!(evaluate_ecs_wrapper(&key, &shrunk[&key], base.get(&key)).is_none());
    assert!(evaluate_ecs_wrapper(&key, &grown[&key], base.get(&key)).is_some());
}

#[test]
fn duplicate_borrowed_wrapper_ratchet_rejects_new_duplicates_and_allows_primitives_and_shrink() {
    let single = parsed_crate_fixture(&[(
        "crates/demo/src/repo.rs",
        r#"
        struct GitRepository;
        struct RepoOps<'a>(&'a GitRepository);
        impl RepoOps<'_> {
            fn head(&self) -> usize { 1 }
        }
        "#,
    )]);
    let duplicate = parsed_crate_fixture(&[
        (
            "crates/demo/src/repo.rs",
            r#"
            struct GitRepository;
            struct RepoOps<'a>(&'a GitRepository);
            impl RepoOps<'_> {
                fn head(&self) -> usize {
                    let v = 1;
                    v + 1
                }
            }
            "#,
        ),
        (
            "crates/demo/src/status.rs",
            r#"
            struct RepoStatus<'a>(&'a GitRepository);
            impl RepoStatus<'_> {
                fn clean(&self) -> bool {
                    true
                }
            }
            "#,
        ),
    ]);
    let shrunk_duplicate = parsed_crate_fixture(&[
        (
            "crates/demo/src/repo.rs",
            r#"
            struct GitRepository;
            struct RepoOps<'a>(&'a GitRepository);
            impl RepoOps<'_> {
                fn head(&self) -> usize { 1 }
            }
            "#,
        ),
        (
            "crates/demo/src/status.rs",
            r#"
            struct RepoStatus<'a>(&'a GitRepository);
            impl RepoStatus<'_> {
                fn clean(&self) -> bool { true }
            }
            "#,
        ),
    ]);
    let primitives = parsed_crate_fixture(&[(
        "crates/demo/src/parse.rs",
        r#"
        struct Alpha<'a>(&'a str);
        impl Alpha<'_> { fn len(&self) -> usize { self.0.len() } }

        struct Beta<'a>(&'a str);
        impl Beta<'_> { fn empty(&self) -> bool { self.0.is_empty() } }

        struct PathA<'a>(&'a Path);
        impl PathA<'_> { fn ok(&self) -> bool { true } }

        struct PathB<'a>(&'a Path);
        impl PathB<'_> { fn ok(&self) -> bool { false } }
        "#,
    )]);

    let single_groups = collect_crate_duplicate_wrapper_groups("crates/demo", &single);
    let dup_groups = collect_crate_duplicate_wrapper_groups("crates/demo", &duplicate);
    let shrunk_groups = collect_crate_duplicate_wrapper_groups("crates/demo", &shrunk_duplicate);
    let prim_groups = collect_crate_duplicate_wrapper_groups("crates/demo", &primitives);

    assert!(prim_groups.is_empty());
    assert!(
        evaluate_duplicate_wrapper_group(
            "crates/demo",
            "GitRepository",
            &dup_groups["GitRepository"],
            single_groups.get("GitRepository"),
        )
        .is_some()
    );
    assert!(
        evaluate_duplicate_wrapper_group(
            "crates/demo",
            "GitRepository",
            &dup_groups["GitRepository"],
            dup_groups.get("GitRepository"),
        )
        .is_none()
    );
    assert!(
        evaluate_duplicate_wrapper_group(
            "crates/demo",
            "GitRepository",
            &shrunk_groups["GitRepository"],
            dup_groups.get("GitRepository"),
        )
        .is_none()
    );
    assert!(
        evaluate_duplicate_wrapper_group(
            "crates/demo",
            "GitRepository",
            &dup_groups["GitRepository"],
            shrunk_groups.get("GitRepository"),
        )
        .is_some()
    );
}

#[test]
fn baseline_parser_validates_ordering_and_prefix() {
    assert!(parse_baseline_entries("ref_wrapper|a::B\nref_wrapper|b::C\n").is_ok());
    assert!(parse_baseline_entries("ref_wrapper|b::C\nref_wrapper|a::B\n").is_err());
    assert!(parse_baseline_entries("ref_wrapper|a::B\nref_wrapper|a::B\n").is_err());
    assert!(parse_baseline_entries("impl|a::B\n").is_err());
}

fn collect_crate_wrapper_summaries(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedFileImpls>,
) -> BTreeMap<TypeOwnerKey, WrapperImplSummary> {
    let mut defs_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut wrappers_by_key: BTreeMap<TypeOwnerKey, &BorrowedWrapperDef> = BTreeMap::new();
    for (rel, parsed) in files {
        for ty in &parsed.defined_types {
            defs_by_type
                .entry(ty.clone())
                .or_default()
                .insert(rel.clone());
        }
        if !parsed.is_driver {
            for (name, def) in &parsed.borrowed_wrappers {
                wrappers_by_key.insert(owner_key(rel, name), def);
            }
        }
    }
    let mut grouped: BTreeMap<TypeOwnerKey, WrapperAccumulator> = BTreeMap::new();
    for (rel, parsed) in files {
        if parsed.is_driver {
            continue;
        }
        for (type_name, stat) in &parsed.behavior_impls {
            if stat.methods == 0 {
                continue;
            }
            let remote = parsed.explicit_remote.contains(type_name);
            let owner = resolve_owner_file(crate_dir, rel, type_name, remote, &defs_by_type);
            let key = owner_key(&owner, type_name);
            if !wrappers_by_key.contains_key(&key) {
                continue;
            }
            let entry = grouped.entry(key).or_default();
            entry.methods += stat.methods;
            entry.lines += stat.lines;
            entry
                .file_fingerprints
                .insert(rel.clone(), stat.fingerprint.clone());
        }
    }
    let mut summaries = BTreeMap::new();
    for (key, acc) in grouped {
        let Some(def) = wrappers_by_key.get(&key) else {
            continue;
        };
        let mut hasher = Sha256::new();
        for (rel, fingerprint) in &acc.file_fingerprints {
            hasher.update(rel.as_bytes());
            hasher.update(b":");
            hasher.update(fingerprint.as_bytes());
            hasher.update(b"\n");
        }
        summaries.insert(
            key,
            WrapperImplSummary {
                methods: acc.methods,
                lines: acc.lines,
                fingerprint: format_digest_prefix(&hasher.finalize()),
                inner_types: def.inner_types.clone(),
                field_count: def.field_count,
            },
        );
    }
    summaries
}

fn collect_crate_ecs_wrappers(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedFileImpls>,
) -> BTreeMap<TypeOwnerKey, WrapperImplSummary> {
    let mut ecs_types = BTreeSet::new();
    for parsed in files.values() {
        ecs_types.extend(parsed.ecs_data_types.iter().cloned());
    }
    if ecs_types.is_empty() {
        return BTreeMap::new();
    }
    collect_crate_wrapper_summaries(crate_dir, files)
        .into_iter()
        .filter(|(_, summary)| summary.inner_types.iter().any(|ty| ecs_types.contains(ty)))
        .collect()
}

fn collect_crate_duplicate_wrapper_groups(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedFileImpls>,
) -> BTreeMap<String, DuplicateGroupStats> {
    let summaries = collect_crate_wrapper_summaries(crate_dir, files);
    let mut by_inner: BTreeMap<String, BTreeMap<TypeOwnerKey, WrapperImplSummary>> =
        BTreeMap::new();
    for (key, summary) in summaries {
        if summary.field_count != 1 || summary.inner_types.len() != 1 {
            continue;
        }
        let inner = &summary.inner_types[0];
        if is_ignored_inner_type(inner) {
            continue;
        }
        by_inner
            .entry(inner.clone())
            .or_default()
            .insert(key, summary);
    }
    let mut groups = BTreeMap::new();
    for (inner, members) in by_inner {
        let mut hasher = Sha256::new();
        let mut methods = 0;
        let mut lines = 0;
        let mut wrappers = BTreeSet::new();
        for (key, summary) in members {
            methods += summary.methods;
            lines += summary.lines;
            hasher.update(key.owner.as_bytes());
            hasher.update(b"::");
            hasher.update(key.type_name.as_bytes());
            hasher.update(b"=");
            hasher.update(summary.fingerprint.as_bytes());
            hasher.update(b"\n");
            wrappers.insert(key);
        }
        groups.insert(
            inner,
            DuplicateGroupStats {
                wrappers,
                methods,
                lines,
                fingerprint: format_digest_prefix(&hasher.finalize()),
            },
        );
    }
    groups
}

fn evaluate_ecs_wrapper(
    key: &TypeOwnerKey,
    current: &WrapperImplSummary,
    base: Option<&WrapperImplSummary>,
) -> Option<String> {
    if let Some(base) = base {
        let unchanged = base.fingerprint == current.fingerprint;
        let shrank = (current.lines < base.lines && current.methods <= base.methods)
            || (current.methods < base.methods && current.lines <= base.lines);
        if unchanged || shrank {
            return None;
        }
    }
    let wrapped = current.inner_types.join(", ");
    Some(format!(
        "{} (`{}`): borrowed-reference wrapper around ECS data type [{wrapped}] has {} production token lines across {} behavior methods (move behavior into private Bevy systems, SystemParam methods, or From/TryFrom converters)",
        key.owner, key.type_name, current.lines, current.methods,
    ))
}

fn evaluate_duplicate_wrapper_group(
    crate_dir: &str,
    inner_type: &str,
    current: &DuplicateGroupStats,
    base: Option<&DuplicateGroupStats>,
) -> Option<String> {
    if current.wrappers.len() < 2 {
        return None;
    }
    if let Some(base) = base
        && base.wrappers.len() >= 2
    {
        let unchanged = base.fingerprint == current.fingerprint;
        let shrank = (current.lines < base.lines && current.wrappers.len() <= base.wrappers.len())
            || (current.wrappers.len() < base.wrappers.len() && current.lines <= base.lines);
        if unchanged || shrank {
            return None;
        }
    }
    let names = current
        .wrappers
        .iter()
        .map(|key| format!("{} (`{}`)", key.owner, key.type_name))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "{crate_dir} (`&{inner_type}`): {} borrowed-reference wrappers share {} production token lines across {} behavior methods [{names}] (do not add duplicate borrowed-reference wrappers for the same type)",
        current.wrappers.len(),
        current.lines,
        current.methods,
    ))
}

fn is_ignored_inner_type(name: &str) -> bool {
    matches!(
        name,
        "str"
            | "Path"
            | "PathBuf"
            | "OsStr"
            | "OsString"
            | "CStr"
            | "CString"
            | "Value"
            | "Yaml"
            | "bool"
            | "char"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
            | "String"
            | "Vec"
            | "HashMap"
            | "HashSet"
            | "BTreeMap"
            | "BTreeSet"
            | "Option"
            | "Result"
    )
}

fn parse_baseline_entries(content: &str) -> Result<BTreeSet<String>, String> {
    let mut entries = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for (index, raw) in content.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with("ref_wrapper|") {
            return Err(format!(
                "line {}: invalid ref_wrapper.baseline entry `{line}`",
                index + 1
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: ref_wrapper.baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        entries.insert(line.to_string());
    }
    Ok(entries)
}
