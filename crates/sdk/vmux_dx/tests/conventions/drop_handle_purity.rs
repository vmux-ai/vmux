use std::collections::{BTreeMap, BTreeSet};

use syn::{
    File, FnArg, GenericArgument, ImplItem, ImplItemFn, Item, PathArguments, ReturnType, Type,
};

use super::support::ast::{has_test_attr, is_test_only_cfg};
use super::support::workspace_index;

#[derive(Default)]
struct ParsedDropFile {
    structs: BTreeSet<String>,
    drop_types: BTreeSet<String>,
    behavior_methods: BTreeMap<String, usize>,
}

#[test]
fn drop_handles_do_not_add_inherent_behavior_methods() {
    let violations: Vec<String> = collect_workspace_drop_handles()
        .into_iter()
        .map(|((rel, type_name), count)| {
            format!(
                "{rel} (`{type_name}`): `impl Drop` struct has {count} inherent behavior method(s)"
            )
        })
        .collect();

    assert!(
        violations.is_empty(),
        "production structs with `impl Drop` must remain pure RAII handles (raw fields + `new` + `Drop` only; move behavior methods into private Bevy systems) (VMX-987):\n{}",
        violations.join("\n")
    );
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

fn collect_workspace_drop_handles() -> BTreeMap<(String, String), usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut by_crate: BTreeMap<String, Vec<(String, ParsedDropFile)>> = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            by_crate
                .entry(meta.crate_root.clone())
                .or_default()
                .push((meta.rel_path.clone(), parse_drop_file(file)));
        }
        let mut counts = BTreeMap::new();
        for files in by_crate.values() {
            counts.extend(collect_crate_drop_handles(files));
        }
        counts
    })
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
