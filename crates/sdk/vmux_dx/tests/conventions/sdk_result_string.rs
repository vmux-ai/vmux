use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, File, GenericArgument, ImplItem, Item, Meta, PathArguments, ReturnType, Token,
    TraitItem, Type, Visibility,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/sdk_result_string.baseline";

#[test]
fn sdk_public_functions_do_not_add_or_retain_stale_result_string_signatures() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid sdk_result_string.baseline");
    let current = collect_sdk_result_string_sites(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "public SDK functions/methods in crates/sdk/*/src/ must not add new `Result<_, String>` return types or retain stale entries in {BASELINE_REL_PATH} (VMX-1005); return a structured error enum instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_result_string_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid sdk_result_string.baseline");
    assert!(
        current.is_empty(),
        "{BASELINE_REL_PATH} is permanently locked at 0 entries (VMX-1005)"
    );

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base sdk_result_string.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn sdk_result_string_detects_public_signatures_and_ignores_private_tests_and_typed_errors() {
    let flagged_source = r#"
        pub fn bare_result() -> Result<(), String> {
            Ok(())
        }

        pub async fn qualified_std() -> std::result::Result<usize, std::string::String> {
            Ok(0)
        }

        pub fn qualified_core() -> core::result::Result<String, alloc::string::String> {
            Ok(String::new())
        }

        pub struct Service;

        impl Service {
            pub fn inherent_method(&self) -> Result<bool, String> {
                Ok(true)
            }

            pub(crate) fn crate_method(&self) -> Result<bool, String> {
                Ok(true)
            }

            pub(super) fn super_method(&self) -> Result<bool, String> {
                Ok(true)
            }

            fn private_method(&self) -> Result<bool, String> {
                Ok(true)
            }

            pub fn typed_error(&self) -> Result<bool, MyError> {
                Ok(true)
            }

            pub fn io_result(&self) -> std::io::Result<String> {
                Ok(String::new())
            }

            pub fn single_arg_result(&self) -> Result<String> {
                Ok(String::new())
            }
        }

        pub trait PublicCodec {
            fn decode(&self) -> Result<(), String>;
            fn encode(&self) -> std::result::Result<Vec<u8>, std::string::String>;
            fn typed(&self) -> Result<(), MyError>;
        }

        pub(crate) trait InternalCodec {
            fn decode(&self) -> Result<(), String>;
        }

        trait PrivateCodec {
            fn decode(&self) -> Result<(), String>;
        }

        impl PublicCodec for Service {
            fn decode(&self) -> Result<(), String> {
                Ok(())
            }

            fn encode(&self) -> std::result::Result<Vec<u8>, std::string::String> {
                Ok(Vec::new())
            }

            fn typed(&self) -> Result<(), MyError> {
                Ok(())
            }
        }

        pub(crate) fn crate_fn() -> Result<(), String> {
            Ok(())
        }

        pub(super) fn super_fn() -> Result<(), String> {
            Ok(())
        }

        fn private_fn() -> Result<(), String> {
            Ok(())
        }

        pub fn typed_free_fn() -> Result<String, MyError> {
            Ok(String::new())
        }

        #[cfg(test)]
        pub fn cfg_test_fn() -> Result<(), String> {
            Ok(())
        }

        #[test]
        pub fn test_attr_fn() -> Result<(), String> {
            Ok(())
        }

        #[cfg(test)]
        mod tests {
            pub fn in_test_mod() -> Result<(), String> {
                Ok(())
            }
        }
    "#;
    let flagged = syn::parse_file(flagged_source).expect("parse flagged fixture");
    assert_eq!(count_sdk_result_string_sites(&flagged), 6);

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        pub fn whole_file_test() -> Result<(), String> {
            Ok(())
        }
        "#,
    )
    .expect("parse test-only file");
    assert_eq!(count_sdk_result_string_sites(&test_only_file), 0);

    let clean_file = syn::parse_file(
        r#"
        pub enum MyError {
            Failed,
        }

        pub fn structured() -> Result<String, MyError> {
            Ok(String::new())
        }

        pub(crate) fn internal() -> Result<(), String> {
            Ok(())
        }
        "#,
    )
    .expect("parse clean file");
    assert_eq!(count_sdk_result_string_sites(&clean_file), 0);
}

#[test]
fn sdk_result_string_ratchet_rejects_new_stale_and_baseline_growth_and_allows_shrink() {
    let baseline = parse_baseline(
        "crates/sdk/vmux_a/src/f.rs|2\n\
         crates/sdk/vmux_b/src/g.rs|1\n",
    )
    .expect("valid baseline");

    assert!(evaluate_source_ratchet(&baseline, &baseline).is_empty());

    let grown = BTreeMap::from([
        ("crates/sdk/vmux_a/src/f.rs".to_string(), 3),
        ("crates/sdk/vmux_b/src/g.rs".to_string(), 1),
        ("crates/sdk/vmux_c/src/h.rs".to_string(), 1),
    ]);
    let grown_violations = evaluate_source_ratchet(&grown, &baseline);
    assert_eq!(grown_violations.len(), 2);
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_a/src/f.rs") && v.contains("3"))
    );
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_c/src/h.rs") && v.contains("baseline allows 0"))
    );

    let shrunk_source = BTreeMap::from([("crates/sdk/vmux_a/src/f.rs".to_string(), 1)]);
    let stale_violations = evaluate_source_ratchet(&shrunk_source, &baseline);
    assert_eq!(stale_violations.len(), 2);
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_a/src/f.rs") && v.contains("stale"))
    );
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_b/src/g.rs") && v.contains("stale"))
    );

    let shrunk_baseline =
        parse_baseline("crates/sdk/vmux_a/src/f.rs|1\n").expect("valid shrunk baseline");
    assert!(evaluate_source_ratchet(&shrunk_source, &shrunk_baseline).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/sdk/vmux_a/src/f.rs|3\n\
         crates/sdk/vmux_b/src/g.rs|1\n\
         crates/sdk/vmux_c/src/h.rs|1\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        2
    );

    assert!(
        parse_baseline("crates/sdk/vmux_b/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(
        parse_baseline("crates/sdk/vmux_a/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs|0\n").is_err());
    assert!(parse_baseline("crates/product/vmux_a/src/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs\n").is_err());
}

fn collect_sdk_result_string_sites(root: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    walk_sdk_production_sources(root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let count = count_sdk_result_string_sites(&file);
        if count > 0 {
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            counts.insert(rel, count);
        }
    });
    counts
}

fn count_sdk_result_string_sites(file: &File) -> usize {
    if is_test_only_cfg(&file.attrs) {
        return 0;
    }
    count_items(&file.items)
}

fn count_items(items: &[Item]) -> usize {
    let mut total = 0;
    for item in items {
        match item {
            Item::Mod(module) if !is_test_only_cfg(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    total += count_items(nested);
                }
            }
            Item::Fn(item_fn)
                if !is_test_only_cfg(&item_fn.attrs)
                    && !has_test_attr(&item_fn.attrs)
                    && matches!(item_fn.vis, Visibility::Public(_))
                    && returns_result_string(&item_fn.sig.output) =>
            {
                total += 1;
            }
            Item::Impl(item_impl)
                if item_impl.trait_.is_none() && !is_test_only_cfg(&item_impl.attrs) =>
            {
                for member in &item_impl.items {
                    if let ImplItem::Fn(method) = member
                        && !is_test_only_cfg(&method.attrs)
                        && !has_test_attr(&method.attrs)
                        && matches!(method.vis, Visibility::Public(_))
                        && returns_result_string(&method.sig.output)
                    {
                        total += 1;
                    }
                }
            }
            Item::Trait(item_trait)
                if !is_test_only_cfg(&item_trait.attrs)
                    && matches!(item_trait.vis, Visibility::Public(_)) =>
            {
                for member in &item_trait.items {
                    if let TraitItem::Fn(method) = member
                        && !is_test_only_cfg(&method.attrs)
                        && !has_test_attr(&method.attrs)
                        && returns_result_string(&method.sig.output)
                    {
                        total += 1;
                    }
                }
            }
            _ => {}
        }
    }
    total
}

fn returns_result_string(output: &ReturnType) -> bool {
    let ReturnType::Type(_, ty) = output else {
        return false;
    };
    is_result_string_type(ty)
}

fn is_result_string_type(ty: &Type) -> bool {
    match ty {
        Type::Group(group) => is_result_string_type(&group.elem),
        Type::Paren(paren) => is_result_string_type(&paren.elem),
        Type::Path(type_path) if type_path.qself.is_none() => {
            if !is_result_path(&type_path.path) {
                return false;
            }
            let Some(last) = type_path.path.segments.last() else {
                return false;
            };
            let PathArguments::AngleBracketed(args) = &last.arguments else {
                return false;
            };
            let mut type_args = args.args.iter().filter_map(|arg| match arg {
                GenericArgument::Type(inner) => Some(inner),
                _ => None,
            });
            let Some(_ok_ty) = type_args.next() else {
                return false;
            };
            let Some(err_ty) = type_args.next() else {
                return false;
            };
            if type_args.next().is_some() {
                return false;
            }
            is_string_type(err_ty)
        }
        _ => false,
    }
}

fn is_result_path(path: &syn::Path) -> bool {
    let segments: Vec<String> = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    match segments.as_slice() {
        [single] => single == "Result",
        [root, module, name] => {
            (root == "std" || root == "core") && module == "result" && name == "Result"
        }
        _ => false,
    }
}

fn is_string_type(ty: &Type) -> bool {
    match ty {
        Type::Group(group) => is_string_type(&group.elem),
        Type::Paren(paren) => is_string_type(&paren.elem),
        Type::Path(type_path) if type_path.qself.is_none() => {
            let Some(last) = type_path.path.segments.last() else {
                return false;
            };
            if !matches!(last.arguments, PathArguments::None) {
                return false;
            }
            let segments: Vec<String> = type_path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            match segments.as_slice() {
                [single] => single == "String",
                [root, module, name] => {
                    (root == "std" || root == "alloc") && module == "string" && name == "String"
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn evaluate_source_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        let allowed = baseline.get(rel).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{rel}: found {count} public `Result<_, String>` signature(s), baseline allows {allowed}"
            ));
        }
    }
    for (rel, &allowed) in baseline {
        let actual = current.get(rel).copied().unwrap_or(0);
        if actual < allowed {
            if actual == 0 {
                violations.push(format!(
                    "{rel}: stale baseline entry (baseline allows {allowed}, source has 0); remove from {BASELINE_REL_PATH}"
                ));
            } else {
                violations.push(format!(
                    "{rel}: stale baseline count (baseline allows {allowed}, source has {actual}); ratchet down to {actual} in {BASELINE_REL_PATH}"
                ));
            }
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        match base.get(rel).copied() {
            None => violations.push(format!("{rel}: new baseline entry (count {count})")),
            Some(base_count) if count > base_count => violations.push(format!(
                "{rel}: baseline count increased from {base_count} to {count}"
            )),
            Some(_) => {}
        }
    }
    violations
}

fn parse_baseline(content: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((path, count_str)) = line.split_once('|') else {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<count>`)",
                index + 1
            ));
        };
        if path.is_empty()
            || !path.starts_with("crates/sdk/")
            || !path.ends_with(".rs")
            || count_str.contains('|')
        {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<crates/sdk/.../*.rs>|<count>`)",
                index + 1
            ));
        }
        let count: usize = count_str.parse().map_err(|_| {
            format!(
                "line {}: invalid count `{count_str}` in `{line}`",
                index + 1
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{path}`",
                index + 1
            ));
        }
        if let Some(prev) = previous
            && path <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{path}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(path);
        entries.insert(path.to_string(), count);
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

fn walk_sdk_production_sources(root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let sdk_dir = root.join("crates/sdk");
    let Ok(entries) = fs::read_dir(&sdk_dir) else {
        return;
    };
    let mut crate_dirs: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    crate_dirs.sort();
    for crate_dir in crate_dirs {
        let src_dir = crate_dir.join("src");
        if src_dir.is_dir() {
            walk_production_sources(&src_dir, root, visit_file);
        }
    }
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
