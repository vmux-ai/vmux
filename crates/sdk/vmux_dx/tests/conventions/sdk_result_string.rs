use std::collections::BTreeMap;

use syn::{
    File, GenericArgument, ImplItem, Item, Path as SynPath, PathArguments, ReturnType, TraitItem,
    Type, Visibility,
};

use super::support::ast::{has_test_attr, is_test_only_cfg};
use super::support::workspace_index;

#[test]
fn sdk_public_functions_do_not_add_or_retain_stale_result_string_signatures() {
    let violations: Vec<String> = collect_sdk_result_string_sites()
        .into_iter()
        .map(|(rel, count)| format!("{rel}: found {count} public `Result<_, String>` signature(s)"))
        .collect();

    assert!(
        violations.is_empty(),
        "public SDK functions/methods in crates/sdk/*/src/ must not return `Result<_, String>` (VMX-1005); return a structured error enum instead:\n{}",
        violations.join("\n")
    );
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

fn collect_sdk_result_string_sites() -> BTreeMap<String, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.sdk_production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            let count = count_sdk_result_string_sites(file);
            if count > 0 {
                counts.insert(meta.rel_path.clone(), count);
            }
        }
        counts
    })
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

fn is_result_path(path: &SynPath) -> bool {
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
