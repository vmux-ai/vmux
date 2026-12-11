use quote::ToTokens;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use syn::{Attribute, ImplItem, Item, Type};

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

#[test]
fn non_driver_inherent_impls_stay_minimal_and_avoid_unit_struct_bags() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    let mut base_cache: BTreeMap<String, BTreeMap<String, InherentImplStats>> = BTreeMap::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        if is_driver_source(rel_path) {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let audits = audit_non_driver_impls(&file);
        if audits.is_empty() {
            return;
        }
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let base = base_cache
            .entry(rel.clone())
            .or_insert_with(|| load_base_inherent_impls(&root, &rel));
        for audit in audits {
            if let Some(error) = evaluate_non_driver_impl(&rel, &audit, base.get(&audit.type_name))
            {
                violations.push(error);
            }
        }
    });

    assert!(
        violations.is_empty(),
        "big inherent impls and unit-struct method bags are only allowed under src/driver.rs or src/driver/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn non_driver_impl_audit_rejects_unit_struct_bags_and_oversized_impls() {
    let unit_bag = syn::parse_file(
        r#"
        struct CliFormatter;
        impl CliFormatter {
            fn render(text: &str) -> String { text.to_string() }
            fn error(text: &str) -> String { text.to_string() }
        }
        "#,
    )
    .unwrap();
    let unit_audits = audit_non_driver_impls(&unit_bag);
    assert_eq!(unit_audits.len(), 1);
    assert_eq!(unit_audits[0].type_name, "CliFormatter");
    assert_eq!(
        unit_audits[0].kind,
        NonDriverImplViolationKind::UnitStructBag
    );

    let mut big_methods = String::new();
    for i in 0..40 {
        big_methods.push_str(&format!(
            "fn m{i}(&self) -> usize {{\n    let a = {i};\n    a + 1\n}}\n"
        ));
    }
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
        r#"
        struct Title(String);
        impl Title {
            fn from_prompt(text: &str) -> Option<Self> {
                (!text.is_empty()).then(|| Self(text.to_string()))
            }
        }
        #[cfg(test)]
        mod tests {
            struct TestBag;
            impl TestBag {
                fn a() {}
                fn b() {}
            }
        }
        "#,
    )
    .unwrap();
    assert!(audit_non_driver_impls(&small_component).is_empty());

    assert!(is_driver_source(Path::new(
        "crates/app/vmux_cli/src/driver.rs"
    )));
    assert!(is_driver_source(Path::new(
        "crates/feature/vmux_acp/src/driver/acp.rs"
    )));
    assert!(!is_driver_source(Path::new(
        "crates/app/vmux_cli/src/agent/format.rs"
    )));
    assert!(!is_driver_source(Path::new(
        "crates/feature/vmux_session/src/session.rs"
    )));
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
    let same = InherentImplStats {
        methods: 6,
        lines: 140,
        fingerprint: "fp-current".into(),
    };
    assert!(evaluate_non_driver_impl("crates/x/src/a.rs", &audit, Some(&same)).is_none());

    let larger_base = InherentImplStats {
        methods: 7,
        lines: 160,
        fingerprint: "fp-old".into(),
    };
    assert!(evaluate_non_driver_impl("crates/x/src/a.rs", &audit, Some(&larger_base)).is_none());

    let smaller_base = InherentImplStats {
        methods: 5,
        lines: 120,
        fingerprint: "fp-old".into(),
    };
    assert!(evaluate_non_driver_impl("crates/x/src/a.rs", &audit, Some(&smaller_base)).is_some());

    let modified_same_size = InherentImplStats {
        methods: 6,
        lines: 140,
        fingerprint: "fp-different".into(),
    };
    assert!(
        evaluate_non_driver_impl("crates/x/src/a.rs", &audit, Some(&modified_same_size)).is_some()
    );
    assert!(evaluate_non_driver_impl("crates/x/src/a.rs", &audit, None).is_some());
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths = entries
        .flatten()
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "tests" | "benches" | "examples" | "lints") {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs")
            || name == "build.rs"
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = std::fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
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

fn load_base_source(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let mut candidates = vec![rel.to_string()];
    if let Some(rest) = rel.strip_prefix("crates/sdk/") {
        candidates.push(format!("crates/util/{rest}"));
        candidates.push(format!("crates/feature/{rest}"));
    } else if let Some(rest) = rel.strip_prefix("crates/product/app/") {
        candidates.push(format!("crates/app/{rest}"));
    } else if let Some(rest) = rel.strip_prefix("crates/product/feature/") {
        candidates.push(format!("crates/feature/{rest}"));
    } else if let Some(rest) = rel.strip_prefix("crates/product/") {
        candidates.push(format!("crates/util/{rest}"));
    }
    for candidate in candidates {
        let output = Command::new("git")
            .args(["show", &format!("{base_ref}:{candidate}")])
            .current_dir(root)
            .output()
            .ok()?;
        if output.status.success() {
            return String::from_utf8(output.stdout).ok();
        }
    }
    None
}

fn load_base_inherent_impls(root: &Path, rel: &str) -> BTreeMap<String, InherentImplStats> {
    let Some(source) = load_base_source(root, rel) else {
        return BTreeMap::new();
    };
    let Ok(file) = syn::parse_file(&source) else {
        return BTreeMap::new();
    };
    collect_inherent_impls(&file).0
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

fn audit_non_driver_impls(file: &syn::File) -> Vec<NonDriverImplAudit> {
    let (stats, unit_structs) = collect_inherent_impls(file);
    let mut audits = Vec::new();
    for (type_name, stat) in stats {
        if unit_structs.contains(&type_name)
            && (stat.methods > NON_DRIVER_UNIT_IMPL_MAX_METHODS
                || stat.lines > NON_DRIVER_UNIT_IMPL_MAX_LINES)
        {
            audits.push(NonDriverImplAudit {
                type_name,
                kind: NonDriverImplViolationKind::UnitStructBag,
                methods: stat.methods,
                lines: stat.lines,
                fingerprint: stat.fingerprint,
            });
            continue;
        }
        if stat.lines > NON_DRIVER_IMPL_MAX_LINES {
            audits.push(NonDriverImplAudit {
                type_name,
                kind: NonDriverImplViolationKind::OversizedImpl,
                methods: stat.methods,
                lines: stat.lines,
                fingerprint: stat.fingerprint,
            });
        }
    }
    audits
}

fn collect_inherent_impls(
    file: &syn::File,
) -> (BTreeMap<String, InherentImplStats>, BTreeSet<String>) {
    let mut collector = InherentImplCollector::default();
    collector.collect_items(&file.items);
    let mut stats = BTreeMap::new();
    for (type_name, acc) in collector.impls {
        let mut hasher = Sha256::new();
        hasher.update(acc.tokens.as_bytes());
        let digest = hasher.finalize();
        let mut fingerprint = String::with_capacity(16);
        for byte in &digest[..8] {
            fingerprint.push_str(&format!("{byte:02x}"));
        }
        stats.insert(
            type_name,
            InherentImplStats {
                methods: acc.methods,
                lines: acc.lines.len(),
                fingerprint,
            },
        );
    }
    (stats, collector.unit_structs)
}

#[derive(Default)]
struct ImplAccumulator {
    methods: usize,
    lines: BTreeSet<usize>,
    tokens: String,
}

#[derive(Default)]
struct InherentImplCollector {
    unit_structs: BTreeSet<String>,
    impls: BTreeMap<String, ImplAccumulator>,
}

impl InherentImplCollector {
    fn collect_items(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Mod(module) => {
                    if is_test_cfg(&module.attrs) {
                        continue;
                    }
                    if let Some((_, nested)) = &module.content {
                        self.collect_items(nested);
                    }
                }
                Item::Struct(item_struct) => {
                    if is_test_cfg(&item_struct.attrs) {
                        continue;
                    }
                    if matches!(item_struct.fields, syn::Fields::Unit) {
                        self.unit_structs.insert(item_struct.ident.to_string());
                    }
                }
                Item::Impl(item_impl) => {
                    if is_test_cfg(&item_impl.attrs) || item_impl.trait_.is_some() {
                        continue;
                    }
                    let Some(type_name) = impl_type_name(&item_impl.self_ty) else {
                        continue;
                    };
                    let entry = self.impls.entry(type_name).or_default();
                    for member in &item_impl.items {
                        let ImplItem::Fn(method) = member else {
                            continue;
                        };
                        if is_test_cfg(&method.attrs) {
                            continue;
                        }
                        entry.methods += 1;
                        let stream = method.to_token_stream();
                        collect_token_lines(stream.clone(), &mut entry.lines);
                        entry.tokens.push_str(&stream.to_string());
                        entry.tokens.push('\n');
                    }
                }
                _ => {}
            }
        }
    }
}

fn impl_type_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        Type::Group(group) => impl_type_name(&group.elem),
        Type::Paren(paren) => impl_type_name(&paren.elem),
        _ => None,
    }
}

fn is_test_cfg(attrs: &[Attribute]) -> bool {
    for attr in attrs {
        if attr.path().is_ident("test") {
            return true;
        }
        if attr.path().is_ident("cfg") {
            let tokens = attr.meta.to_token_stream().to_string();
            if tokens.contains("test") {
                return true;
            }
        }
    }
    false
}
