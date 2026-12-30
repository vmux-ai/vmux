use borrowed_wrapper::BorrowedWrapperDef;
use cross_file::{aggregate_crate_cross_file_impls, evaluate_cross_file_impl};
use quote::ToTokens;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use syn::Path as SynPath;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, Fields, File, FnArg, GenericArgument, ImplItem, ImplItemFn, Item, ItemEnum,
    ItemStruct, ItemType, ItemUnion, Meta, PathArguments, ReturnType, Token, Type,
};

use super::file_size::collect_token_lines;
use super::support::ratchet::restored_sdk_domain_prefix_key;
use super::support::workspace_index;

static WORKSPACE_PARSED_IMPLS: OnceLock<BTreeMap<String, BTreeMap<String, ParsedFileImpls>>> =
    OnceLock::new();
static BASE_CRATE_IMPLS_CACHE: OnceLock<
    Mutex<BTreeMap<String, BTreeMap<String, ParsedFileImpls>>>,
> = OnceLock::new();

fn workspace_parsed_impls() -> &'static BTreeMap<String, BTreeMap<String, ParsedFileImpls>> {
    WORKSPACE_PARSED_IMPLS.get_or_init(|| {
        workspace_index().with_parsed_files(|workspace| {
            let mut crates: BTreeMap<String, BTreeMap<String, ParsedFileImpls>> = BTreeMap::new();
            for (meta, file) in workspace.production_files() {
                let parsed = parse_file_impls(file, is_driver_source(Path::new(&meta.rel_path)));
                crates
                    .entry(meta.crate_root.clone())
                    .or_default()
                    .insert(meta.rel_path.clone(), parsed);
            }
            crates
        })
    })
}

#[path = "non_driver_impl/borrowed_wrapper.rs"]
mod borrowed_wrapper;
#[path = "non_driver_impl/conversion.rs"]
mod conversion;
#[path = "non_driver_impl/cross_file.rs"]
mod cross_file;
#[path = "non_driver_impl/inherent_impl.rs"]
mod inherent_impl;
#[path = "non_driver_impl/trait_policy.rs"]
mod trait_policy;
#[path = "non_driver_impl/trait_unit_bag.rs"]
mod trait_unit_bag;
#[path = "non_driver_impl/unit_struct_bag.rs"]
mod unit_struct_bag;

const NON_DRIVER_IMPL_MAX_LINES: usize = 100;
const NON_DRIVER_UNIT_IMPL_MAX_LINES: usize = 0;
const NON_DRIVER_UNIT_IMPL_MAX_METHODS: usize = 0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InherentImplStats {
    methods: usize,
    lines: usize,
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
    ecs_data_types: BTreeSet<String>,
    exempt_conversion_types: BTreeSet<String>,
    borrowed_wrappers: BTreeMap<String, BorrowedWrapperDef>,
    explicit_remote: BTreeSet<String>,
    impls: BTreeMap<String, InherentImplStats>,
    behavior_impls: BTreeMap<String, InherentImplStats>,
    conversion_methods: BTreeMap<String, BTreeMap<String, InherentImplStats>>,
}

#[test]
fn non_driver_inherent_impls_stay_minimal_and_avoid_unit_struct_bags() {
    let index = workspace_index();
    let root = index.root();
    let base_ref = index.merge_base();
    let crates = workspace_parsed_impls();

    let mut current_cross_by_crate = BTreeMap::new();
    let mut crates_needing_base = BTreeSet::new();
    for (crate_dir, files) in crates {
        let has_per_file = files
            .values()
            .any(|parsed| !parsed.is_driver && !audit_parsed_non_driver_impls(parsed).is_empty());
        let aggregated = aggregate_crate_cross_file_impls(crate_dir, files);
        if has_per_file || aggregated.values().any(|stat| stat.files.len() >= 2) {
            crates_needing_base.insert(crate_dir.clone());
        }
        current_cross_by_crate.insert(crate_dir.clone(), aggregated);
    }

    let base_crates = load_base_crates_files(root, base_ref, &crates_needing_base);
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
                let base_stat = base_cross.get(key).or_else(|| {
                    let old_key = restored_sdk_domain_prefix_key(&format!(
                        "{}|{}",
                        key.owner, key.type_name
                    ))?;
                    let (owner, type_name) = old_key.split_once('|')?;
                    let old = cross_file::owner_key(owner, type_name);
                    (!current_cross.contains_key(&old))
                        .then(|| base_cross.get(&old))
                        .flatten()
                });
                if let Some(error) = evaluate_cross_file_impl(key, stat, base_stat) {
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

    let single_method_unit = syn::parse_file(
        "struct FolderDialog;\nimpl FolderDialog { fn pick() -> Option<String> { None } }",
    )
    .unwrap();
    let single_audits = audit_non_driver_impls(&single_method_unit);
    assert_eq!(single_audits.len(), 1);
    assert_eq!(single_audits[0].type_name, "FolderDialog");
    assert_eq!(
        single_audits[0].kind,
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
        (
            "crates/product/app/vmux_desktop/src/platform/macos.rs",
            false,
        ),
        ("crates/sdk/vmux_window/src/platform/linux.rs", false),
        ("crates/sdk/vmux_window/src/platform/windows.rs", false),
        ("crates/sdk/vmux_path/src/platform/unix.rs", false),
        ("crates/product/vmux_vault/src/storage/store.rs", false),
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

fn impl_stat(methods: usize, lines: usize, fingerprint: &str) -> InherentImplStats {
    InherentImplStats {
        methods,
        lines,
        fingerprint: fingerprint.into(),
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
            let base_stat = base.and_then(|file| {
                file.impls.get(&audit.type_name).or_else(|| {
                    let old_key =
                        restored_sdk_domain_prefix_key(&format!("{rel}|{}", audit.type_name))?;
                    let (_, old_name) = old_key.split_once('|')?;
                    (!parsed.impls.contains_key(old_name))
                        .then(|| file.impls.get(old_name))
                        .flatten()
                })
            });
            if let Some(error) = evaluate_non_driver_impl(rel, &audit, base_stat) {
                violations.push(error);
            }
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
    if stem == "driver" {
        return true;
    }
    rel.parent().is_some_and(|parent| {
        parent
            .components()
            .any(|component| component.as_os_str().to_str() == Some("driver"))
    })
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
        (
            "crates/sdk/vmux_job/src/worker.rs",
            "crates/sdk/vmux_job/src/blocking.rs",
        ),
        ("crates/sdk/vmux_manifest/", "crates/sdk/vmux_feature/"),
        ("crates/product/vmux_board/", "crates/product/vmux_tasks/"),
        ("crates/product/vmux_agent/", "crates/product/vmux_acp/"),
        ("crates/sdk/", "crates/product/"),
        ("crates/sdk/", "crates/product/feature/"),
        ("crates/sdk/", "crates/util/"),
        ("crates/sdk/", "crates/feature/"),
        ("crates/product/app/", "crates/product/"),
        ("crates/product/app/", "crates/app/"),
        ("crates/product/", "crates/product/feature/"),
        ("crates/product/feature/", "crates/feature/"),
        ("crates/product/", "crates/util/"),
    ] {
        if let Some(rest) = path.strip_prefix(prefix) {
            candidates.push(format!("{replacement}{rest}"));
        }
    }
    candidates
}

fn list_base_crate_paths(crate_dir: &str) -> Vec<(String, String)> {
    resolve_base_crate_paths(
        crate_dir,
        workspace_index().base_crate_tree(),
        workspace_index().git_renames(),
    )
}

fn resolve_base_crate_paths(
    crate_dir: &str,
    tree: &[String],
    renames: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut seen_git_paths = BTreeSet::new();
    for candidate in legacy_path_candidates(crate_dir) {
        let prefix = format!("{candidate}/");
        for git_path in tree {
            if let Some(rest) = git_path.strip_prefix(&prefix)
                && is_production_source_path(Path::new(git_path))
                && seen_git_paths.insert(git_path.clone())
            {
                pairs.push((git_path.clone(), format!("{crate_dir}/{rest}")));
            }
        }
        if !pairs.is_empty() {
            break;
        }
    }
    let crate_prefix = format!("{crate_dir}/");
    for (new_rel, old_rel) in renames {
        if new_rel.starts_with(&crate_prefix)
            && is_production_source_path(Path::new(old_rel))
            && seen_git_paths.insert(old_rel.clone())
        {
            pairs.push((old_rel.clone(), new_rel.clone()));
        }
    }
    pairs
}

fn load_base_crates_files(
    _root: &Path,
    _base_ref: &str,
    crate_dirs: &BTreeSet<String>,
) -> BTreeMap<String, BTreeMap<String, ParsedFileImpls>> {
    let cache = BASE_CRATE_IMPLS_CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut result: BTreeMap<String, BTreeMap<String, ParsedFileImpls>> = BTreeMap::new();
    let mut missing_crates = Vec::new();
    {
        let guard = cache.lock().expect("base crate impls cache lock");
        for crate_dir in crate_dirs {
            if let Some(cached) = guard.get(crate_dir) {
                result.insert(crate_dir.clone(), cached.clone());
            } else {
                missing_crates.push(crate_dir.clone());
            }
        }
    }
    if missing_crates.is_empty() {
        return result;
    }

    let current_crates = workspace_parsed_impls();
    let mut requests = Vec::new();
    let mut unique_git_paths = BTreeSet::new();
    for crate_dir in &missing_crates {
        for (git_path, mapped_rel) in list_base_crate_paths(crate_dir) {
            unique_git_paths.insert(git_path.clone());
            requests.push((crate_dir.clone(), git_path, mapped_rel));
        }
    }
    let ordered_paths: Vec<String> = unique_git_paths.into_iter().collect();
    let blobs = workspace_index().load_base_files_batch(&ordered_paths);
    let mut newly_parsed: BTreeMap<String, BTreeMap<String, ParsedFileImpls>> = missing_crates
        .iter()
        .map(|dir| (dir.clone(), BTreeMap::new()))
        .collect();
    for (crate_dir, git_path, mapped_rel) in requests {
        let Some(source) = blobs.get(&git_path) else {
            continue;
        };
        if workspace_index().rust_source_by_rel(&mapped_rel) == Some(source.as_str())
            && let Some(existing) = current_crates
                .get(&crate_dir)
                .and_then(|files| files.get(&mapped_rel))
        {
            newly_parsed
                .entry(crate_dir)
                .or_default()
                .insert(mapped_rel, existing.clone());
            continue;
        }
        if let Ok(file) = syn::parse_file(source) {
            let parsed = parse_file_impls(&file, is_driver_source(Path::new(&mapped_rel)));
            newly_parsed
                .entry(crate_dir)
                .or_default()
                .insert(mapped_rel, parsed);
        }
    }
    {
        let mut guard = cache.lock().expect("base crate impls cache lock");
        for (crate_dir, files) in &newly_parsed {
            guard.insert(crate_dir.clone(), files.clone());
        }
    }
    result.extend(newly_parsed);
    result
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
    let behavior_impls = collector
        .behavior_impls
        .into_iter()
        .map(|(type_name, acc)| (type_name, acc.into_stats()))
        .collect();
    let conversion_methods = collector
        .conversion_methods
        .into_iter()
        .map(|(type_name, methods)| {
            let stats = methods
                .into_iter()
                .map(|(method_name, acc)| (method_name, acc.into_stats()))
                .collect();
            (type_name, stats)
        })
        .collect();
    ParsedFileImpls {
        is_driver,
        defined_types: collector.defined_types,
        unit_structs: collector.unit_structs,
        ecs_data_types: collector.ecs_data_types,
        exempt_conversion_types: collector.exempt_conversion_types,
        borrowed_wrappers: collector.borrowed_wrappers,
        explicit_remote: collector.explicit_remote,
        impls,
        behavior_impls,
        conversion_methods,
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
    ecs_data_types: BTreeSet<String>,
    exempt_conversion_types: BTreeSet<String>,
    borrowed_wrappers: BTreeMap<String, BorrowedWrapperDef>,
    explicit_remote: BTreeSet<String>,
    impls: BTreeMap<String, ImplAccumulator>,
    behavior_impls: BTreeMap<String, ImplAccumulator>,
    conversion_methods: BTreeMap<String, BTreeMap<String, ImplAccumulator>>,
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
                    self.collect_struct(item_struct);
                }
                Item::Enum(ItemEnum { attrs, ident, .. }) if !is_test_cfg(attrs) => {
                    let name = ident.to_string();
                    if is_ecs_data_derives(attrs) {
                        self.ecs_data_types.insert(name.clone());
                    }
                    if is_exempt_conversion_derives(attrs) {
                        self.exempt_conversion_types.insert(name.clone());
                    }
                    self.defined_types.insert(name);
                }
                Item::Union(ItemUnion { attrs, ident, .. })
                | Item::Type(ItemType { attrs, ident, .. })
                    if !is_test_cfg(attrs) =>
                {
                    self.defined_types.insert(ident.to_string());
                }
                Item::Impl(item_impl)
                    if !is_test_cfg(&item_impl.attrs) && item_impl.trait_.is_some() =>
                {
                    if let Some((_, trait_path, _)) = &item_impl.trait_
                        && is_exempt_conversion_trait(trait_path)
                        && let Some((type_name, _)) = impl_type_target(&item_impl.self_ty)
                    {
                        self.exempt_conversion_types.insert(type_name);
                    }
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
                    let all_entry = self.impls.entry(type_name.clone()).or_default();
                    let behavior_entry = self.behavior_impls.entry(type_name.clone()).or_default();
                    for member in &item_impl.items {
                        if let ImplItem::Fn(method) = member
                            && !is_test_cfg(&method.attrs)
                        {
                            all_entry.record_method(method);
                            if !is_pure_constructor(method, &type_name) {
                                behavior_entry.record_method(method);
                            }
                            let method_name = method.sig.ident.to_string();
                            if is_conversion_or_codec_name(&method_name) {
                                self.conversion_methods
                                    .entry(type_name.clone())
                                    .or_default()
                                    .entry(method_name)
                                    .or_default()
                                    .record_method(method);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn collect_struct(&mut self, item_struct: &ItemStruct) {
        let name = item_struct.ident.to_string();
        if derives_any(&item_struct.attrs, &["QueryData"]) {
            self.defined_types.insert(format!("{name}Item"));
            self.defined_types.insert(format!("{name}ReadOnlyItem"));
            self.exempt_conversion_types.insert(format!("{name}Item"));
            self.exempt_conversion_types
                .insert(format!("{name}ReadOnlyItem"));
        }
        if is_ecs_data_derives(&item_struct.attrs) {
            self.ecs_data_types.insert(name.clone());
        }
        if is_exempt_conversion_derives(&item_struct.attrs) {
            self.exempt_conversion_types.insert(name.clone());
        }
        if matches!(item_struct.fields, Fields::Unit) {
            self.unit_structs.insert(name.clone());
        } else if let Some(wrapper) = parse_borrowed_wrapper_def(item_struct) {
            self.borrowed_wrappers.insert(name.clone(), wrapper);
        }
        self.defined_types.insert(name);
    }
}

fn parse_borrowed_wrapper_def(item_struct: &ItemStruct) -> Option<BorrowedWrapperDef> {
    if derives_any(
        &item_struct.attrs,
        &[
            "SystemParam",
            "QueryData",
            "Bundle",
            "Component",
            "Resource",
            "Message",
            "Event",
            "EntityEvent",
            "Plugin",
            "PluginGroup",
        ],
    ) {
        return None;
    }
    let fields: Vec<_> = item_struct.fields.iter().collect();
    if fields.is_empty() {
        return None;
    }
    let mut inner_types = Vec::new();
    for field in &fields {
        let target = borrowed_field_target(&field.ty)?;
        if let Some(name) = target {
            inner_types.push(name);
        }
    }
    Some(BorrowedWrapperDef {
        field_count: fields.len(),
        inner_types,
    })
}

fn borrowed_field_target(ty: &Type) -> Option<Option<String>> {
    match ty {
        Type::Group(group) => borrowed_field_target(&group.elem),
        Type::Paren(paren) => borrowed_field_target(&paren.elem),
        Type::Reference(reference) => Some(named_type_ident(&reference.elem)),
        _ => None,
    }
}

fn named_type_ident(ty: &Type) -> Option<String> {
    match ty {
        Type::Group(group) => named_type_ident(&group.elem),
        Type::Paren(paren) => named_type_ident(&paren.elem),
        Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        _ => None,
    }
}

fn is_pure_constructor(method: &ImplItemFn, owner_name: &str) -> bool {
    if method
        .sig
        .inputs
        .iter()
        .any(|arg| matches!(arg, FnArg::Receiver(_)))
    {
        return false;
    }
    let ReturnType::Type(_, return_ty) = &method.sig.output else {
        return false;
    };
    returns_self_type(return_ty, owner_name)
}

fn returns_self_type(ty: &Type, owner_name: &str) -> bool {
    match ty {
        Type::Group(group) => returns_self_type(&group.elem, owner_name),
        Type::Paren(paren) => returns_self_type(&paren.elem, owner_name),
        Type::Path(path) => {
            let Some(last) = path.path.segments.last() else {
                return false;
            };
            let ident = last.ident.to_string();
            if ident == "Self" || ident == owner_name {
                return true;
            }
            if matches!(ident.as_str(), "Option" | "Result")
                && let PathArguments::AngleBracketed(args) = &last.arguments
                && let Some(GenericArgument::Type(inner)) = args
                    .args
                    .iter()
                    .find(|arg| matches!(arg, GenericArgument::Type(_)))
            {
                return returns_self_type(inner, owner_name);
            }
            false
        }
        _ => false,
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

fn is_conversion_or_codec_name(name: &str) -> bool {
    name == "encode"
        || name.starts_with("encode_")
        || name == "decode"
        || name.starts_with("decode_")
        || name.starts_with("into_")
        || name.starts_with("to_")
}

fn is_exempt_conversion_derives(attrs: &[Attribute]) -> bool {
    derives_any(
        attrs,
        &[
            "SystemParam",
            "QueryData",
            "Plugin",
            "PluginGroup",
            "Error",
            "Parser",
        ],
    )
}

fn is_exempt_conversion_trait(path: &SynPath) -> bool {
    path.segments.last().is_some_and(|segment| {
        matches!(
            segment.ident.to_string().as_str(),
            "SystemParam"
                | "QueryData"
                | "Plugin"
                | "PluginGroup"
                | "Job"
                | "Command"
                | "Error"
                | "Parser"
        )
    })
}

fn is_ecs_data_derives(attrs: &[Attribute]) -> bool {
    derives_any(
        attrs,
        &["Component", "Resource", "Message", "Event", "EntityEvent"],
    ) && !derives_any(
        attrs,
        &["SystemParam", "QueryData", "Plugin", "PluginGroup"],
    )
}

fn derives_any(attrs: &[Attribute], targets: &[&str]) -> bool {
    let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("derive") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        let Ok(paths) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        paths.iter().any(|path| {
            path.segments
                .last()
                .is_some_and(|segment| targets.iter().any(|target| segment.ident == target))
        })
    })
}

fn is_test_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || (attr.path().is_ident("cfg")
                && attr.meta.to_token_stream().to_string().contains("test"))
    })
}

#[test]
fn resolve_base_crate_paths_maps_dynamic_renames_into_target_crate() {
    let tree = vec![
        "crates/sdk/vmux_target/src/lib.rs".to_string(),
        "crates/sdk/vmux_absorbed/src/lib.rs".to_string(),
        "crates/sdk/vmux_absorbed/tests/integration.rs".to_string(),
    ];
    let renames = BTreeMap::from([
        (
            "crates/sdk/vmux_target/src/sub.rs".to_string(),
            "crates/sdk/vmux_absorbed/src/lib.rs".to_string(),
        ),
        (
            "crates/sdk/vmux_target/tests/sub.rs".to_string(),
            "crates/sdk/vmux_absorbed/tests/integration.rs".to_string(),
        ),
    ]);
    let pairs = resolve_base_crate_paths("crates/sdk/vmux_target", &tree, &renames);
    assert_eq!(
        pairs,
        vec![
            (
                "crates/sdk/vmux_target/src/lib.rs".to_string(),
                "crates/sdk/vmux_target/src/lib.rs".to_string(),
            ),
            (
                "crates/sdk/vmux_absorbed/src/lib.rs".to_string(),
                "crates/sdk/vmux_target/src/sub.rs".to_string(),
            ),
        ]
    );
}
