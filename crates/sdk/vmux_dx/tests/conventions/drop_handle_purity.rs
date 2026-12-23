use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, File, FnArg, GenericArgument, ImplItem, ImplItemFn, Item, Meta, PathArguments,
    ReturnType, Token, Type,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/drop_handle.baseline";

#[derive(Default)]
struct ParsedDropFile {
    structs: BTreeSet<String>,
    drop_types: BTreeSet<String>,
    behavior_methods: BTreeMap<String, usize>,
}

#[test]
fn drop_handles_do_not_add_inherent_behavior_methods() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid drop_handle.baseline");
    let current = collect_workspace_drop_handles(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "production structs with `impl Drop` must remain pure RAII handles (raw fields + `new` + `Drop` only; move behavior methods into private Bevy systems) (VMX-987):\n{}",
        violations.join("\n")
    );
}

#[test]
fn drop_handle_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid drop_handle.baseline");
    assert!(
        current.is_empty(),
        "{BASELINE_REL_PATH} is drained and locked at 0; do not re-add entries"
    );

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base drop_handle.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn drop_handle_audit_flags_behavior_methods_and_allows_pure_raii_guards() {
    let flagged = syn::parse_file(
        r#"
        struct OsHandle {
            fd: i32,
        }

        impl OsHandle {
            fn new(fd: i32) -> Self {
                Self { fd }
            }

            fn send(&mut self, data: &[u8]) -> usize {
                let _ = (self.fd, data);
                0
            }

            fn fd(&self) -> i32 {
                self.fd
            }
        }

        impl Drop for OsHandle {
            fn drop(&mut self) {}
        }
        "#,
    )
    .expect("parse flagged fixture");
    let flagged_counts = collect_crate_drop_handles(&[(
        "crates/demo/src/handle.rs".to_string(),
        parse_drop_file(&flagged),
    )]);
    assert_eq!(
        flagged_counts,
        BTreeMap::from([(
            (
                "crates/demo/src/handle.rs".to_string(),
                "OsHandle".to_string()
            ),
            2
        )])
    );

    let clean = syn::parse_file(
        r#"
        struct Guard {
            active: bool,
        }

        impl Guard {
            fn new() -> Self {
                Self { active: true }
            }
        }

        impl From<bool> for Guard {
            fn from(active: bool) -> Self {
                Self { active }
            }
        }

        impl Drop for Guard {
            fn drop(&mut self) {
                self.active = false;
            }
        }

        #[cfg(test)]
        mod tests {
            struct TestHandle;
            impl TestHandle {
                fn run(&self) {}
            }
            impl Drop for TestHandle {
                fn drop(&mut self) {}
            }
        }
        "#,
    )
    .expect("parse clean fixture");
    let clean_counts = collect_crate_drop_handles(&[(
        "crates/demo/src/guard.rs".to_string(),
        parse_drop_file(&clean),
    )]);
    assert!(clean_counts.is_empty());
}

#[test]
fn drop_handle_ratchet_allows_shrinking_and_rejects_growth() {
    let baseline = parse_baseline("crates/a/src/h.rs|Alpha|3\ncrates/b/src/h.rs|Beta|1\n")
        .expect("valid baseline");

    let shrunk = BTreeMap::from([(("crates/a/src/h.rs".to_string(), "Alpha".to_string()), 2)]);
    assert!(evaluate_source_ratchet(&shrunk, &baseline).is_empty());

    let grown = BTreeMap::from([
        (("crates/a/src/h.rs".to_string(), "Alpha".to_string()), 4),
        (("crates/c/src/h.rs".to_string(), "Gamma".to_string()), 1),
    ]);
    assert_eq!(evaluate_source_ratchet(&grown, &baseline).len(), 2);

    let shrunk_base = parse_baseline("crates/a/src/h.rs|Alpha|2\n").expect("valid shrunk");
    assert!(evaluate_baseline_growth(&shrunk_base, &baseline).is_empty());

    let grown_base = parse_baseline(
        "crates/a/src/h.rs|Alpha|4\ncrates/b/src/h.rs|Beta|1\ncrates/c/src/h.rs|Gamma|1\n",
    )
    .expect("valid grown");
    assert_eq!(evaluate_baseline_growth(&grown_base, &baseline).len(), 2);

    let promoted_base =
        parse_baseline("crates/b/src/h.rs|Beta|1\ncrates/product/vmux_demo/src/h.rs|Alpha|3\n")
            .expect("valid promoted base");
    let promoted =
        parse_baseline("crates/b/src/h.rs|Beta|1\ncrates/sdk/vmux_demo/src/h.rs|Alpha|3\n")
            .expect("valid promoted");
    assert!(evaluate_baseline_growth(&promoted, &promoted_base).is_empty());

    let promoted_grown =
        parse_baseline("crates/b/src/h.rs|Beta|1\ncrates/sdk/vmux_demo/src/h.rs|Alpha|4\n")
            .expect("valid promoted grown");
    assert_eq!(
        evaluate_baseline_growth(&promoted_grown, &promoted_base).len(),
        1
    );

    let promoted_duplicated = parse_baseline(
        "crates/b/src/h.rs|Beta|1\ncrates/product/vmux_demo/src/h.rs|Alpha|3\ncrates/sdk/vmux_demo/src/h.rs|Alpha|3\n",
    )
    .expect("valid promoted duplicated");
    assert_eq!(
        evaluate_baseline_growth(&promoted_duplicated, &promoted_base).len(),
        1
    );

    assert!(parse_baseline("crates/b/src/h.rs|B|1\ncrates/a/src/h.rs|A|1\n").is_err());
    assert!(parse_baseline("crates/a/src/h.rs|A|0\n").is_err());
    assert!(parse_baseline("crates/a/src/h.rs|A\n").is_err());
}

fn collect_workspace_drop_handles(root: &Path) -> BTreeMap<(String, String), usize> {
    let mut by_crate: BTreeMap<String, Vec<(String, ParsedDropFile)>> = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let crate_dir = crate_dir_of(&rel);
        by_crate
            .entry(crate_dir)
            .or_default()
            .push((rel, parse_drop_file(&file)));
    });

    let mut counts = BTreeMap::new();
    for files in by_crate.values() {
        counts.extend(collect_crate_drop_handles(files));
    }
    counts
}

fn collect_crate_drop_handles(
    files: &[(String, ParsedDropFile)],
) -> BTreeMap<(String, String), usize> {
    let mut struct_defs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut drop_types_by_crate = BTreeSet::new();
    for (rel, parsed) in files {
        for name in &parsed.structs {
            struct_defs
                .entry(name.clone())
                .or_default()
                .insert(rel.clone());
        }
        drop_types_by_crate.extend(parsed.drop_types.iter().cloned());
    }

    let mut counts = BTreeMap::new();
    for (rel, parsed) in files {
        for (type_name, &methods) in &parsed.behavior_methods {
            if methods == 0 {
                continue;
            }
            let has_drop = parsed.drop_types.contains(type_name)
                || (drop_types_by_crate.contains(type_name)
                    && struct_defs
                        .get(type_name)
                        .is_some_and(|defs| defs.len() == 1));
            if !has_drop {
                continue;
            }
            let owner = if parsed.structs.contains(type_name) {
                rel.clone()
            } else if let Some(defs) = struct_defs.get(type_name)
                && defs.len() == 1
            {
                defs.iter().next().cloned().unwrap_or_else(|| rel.clone())
            } else {
                rel.clone()
            };
            *counts.entry((owner, type_name.clone())).or_insert(0) += methods;
        }
    }
    counts
}

fn parse_drop_file(file: &File) -> ParsedDropFile {
    let mut parsed = ParsedDropFile::default();
    if is_test_only_cfg(&file.attrs) {
        return parsed;
    }
    collect_items(&file.items, &mut parsed);
    parsed
}

fn collect_items(items: &[Item], parsed: &mut ParsedDropFile) {
    for item in items {
        match item {
            Item::Mod(module) if !is_test_only_cfg(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_items(nested, parsed);
                }
            }
            Item::Struct(item_struct) if !is_test_only_cfg(&item_struct.attrs) => {
                parsed.structs.insert(item_struct.ident.to_string());
            }
            Item::Impl(item_impl) if !is_test_only_cfg(&item_impl.attrs) => {
                let Some(type_name) = impl_type_name(&item_impl.self_ty) else {
                    continue;
                };
                if let Some((_, trait_path, _)) = &item_impl.trait_ {
                    if trait_path
                        .segments
                        .last()
                        .is_some_and(|seg| seg.ident == "Drop")
                    {
                        parsed.drop_types.insert(type_name);
                    }
                    continue;
                }
                let mut count = 0;
                for member in &item_impl.items {
                    if let ImplItem::Fn(method) = member
                        && !is_test_only_cfg(&method.attrs)
                        && !has_test_attr(&method.attrs)
                        && !is_allowed_drop_ctor(method, &type_name)
                    {
                        count += 1;
                    }
                }
                if count > 0 {
                    *parsed.behavior_methods.entry(type_name).or_insert(0) += count;
                }
            }
            _ => {}
        }
    }
}

fn is_allowed_drop_ctor(method: &ImplItemFn, owner_name: &str) -> bool {
    if !matches!(method.sig.ident.to_string().as_str(), "new" | "default") {
        return false;
    }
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

fn crate_dir_of(rel: &str) -> String {
    if let Some((prefix, _)) = rel.split_once("/src/") {
        return prefix.to_string();
    }
    Path::new(rel)
        .parent()
        .map(|parent| parent.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

fn evaluate_source_ratchet(
    current: &BTreeMap<(String, String), usize>,
    baseline: &BTreeMap<(String, String), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        let allowed = baseline.get(key).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{} (`{}`): `impl Drop` struct has {count} inherent behavior method(s), baseline allows {allowed}",
                key.0, key.1
            ));
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<(String, String), usize>,
    base: &BTreeMap<(String, String), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        match lookup_base_entry(key, current, base) {
            None => violations.push(format!(
                "{} (`{}`): new baseline entry (count {count})",
                key.0, key.1
            )),
            Some(base_count) if count > base_count => violations.push(format!(
                "{} (`{}`): baseline count increased from {base_count} to {count}",
                key.0, key.1
            )),
            Some(_) => {}
        }
    }
    violations
}

fn lookup_base_entry(
    key: &(String, String),
    current: &BTreeMap<(String, String), usize>,
    base: &BTreeMap<(String, String), usize>,
) -> Option<usize> {
    if let Some(&count) = base.get(key) {
        return Some(count);
    }
    let rest = key.0.strip_prefix("crates/sdk/")?;
    for old_prefix in ["crates/product/", "crates/product/feature/"] {
        let old_key = (format!("{old_prefix}{rest}"), key.1.clone());
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    None
}

fn parse_baseline(content: &str) -> Result<BTreeMap<(String, String), usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts[0].is_empty() || parts[1].is_empty() {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<type_name>|<count>`)",
                index + 1
            ));
        }
        let count: usize = parts[2].parse().map_err(|_| {
            format!(
                "line {}: invalid count `{}` in `{line}`",
                index + 1,
                parts[2]
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{}|{}`",
                index + 1,
                parts[0],
                parts[1]
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        let key = (parts[0].to_string(), parts[1].to_string());
        if entries.insert(key, count).is_some() {
            return Err(format!(
                "line {}: duplicate baseline key `{}|{}`",
                index + 1,
                parts[0],
                parts[1]
            ));
        }
    }
    Ok(entries)
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if output.status.success() {
        return String::from_utf8(output.stdout).ok();
    }
    None
}

fn resolve_base_ref(root: &Path) -> String {
    Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"))
}

fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "test")
    })
}

fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        items.len() == 1 && cfg_requires_test(&items[0])
    })
}

fn cfg_requires_test(meta: &Meta) -> bool {
    if meta.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if list.path.is_ident("not") {
        return false;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("all") {
        return items.iter().any(cfg_requires_test);
    }
    if list.path.is_ident("any") {
        return !items.is_empty() && items.iter().all(cfg_requires_test);
    }
    false
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches" | "lints"
            ) {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if !name.ends_with(".rs")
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
        if let Ok(source) = fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}
