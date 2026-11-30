use std::collections::BTreeSet;
use std::collections::btree_map::Entry;
use std::path::{Path, PathBuf};

use quote::ToTokens;
use syn::{Expr, Item, Pat, Stmt, Type, UseTree};

use super::CompilerInputs;

pub(super) fn interfaces(inputs: &mut CompilerInputs, file: &syn::File) -> Result<(), String> {
    for item in &file.items {
        if let Item::Use(item) = item {
            if glob_import(&item.tree) {
                return Err("Compiler harness has unresolved glob imports".into());
            }
            imports(inputs, &item.tree, "");
        }
        if let Item::Mod(item) = item
            && item
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("macro_use"))
        {
            return Err("Compiler harness has unresolved textual macro imports".into());
        }
        if let Item::ExternCrate(item) = item
            && (item
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("macro_use"))
                || item.rename.as_ref().is_some_and(|(_, name)| {
                    matches!(name.to_string().as_str(), "std" | "tempfile")
                }))
        {
            return Err("Compiler harness shadows an external macro or crate interface".into());
        }
        if let Item::Mod(item) = item
            && matches!(item.ident.to_string().as_str(), "std" | "tempfile")
        {
            return Err("Compiler harness shadows an external interface".into());
        }
        if let Item::Macro(item) = item
            && item.ident.as_ref().is_some_and(|name| {
                matches!(name.to_string().as_str(), "include_str" | "format" | "env")
            })
        {
            return Err("Compiler harness shadows source inclusion".into());
        }
    }
    for name in ["include_str", "format", "env"] {
        if let Some(path) = inputs.aliases.get(name)
            && path != &format!("std::{name}")
        {
            return Err("Compiler harness shadows a builtin macro".into());
        }
    }
    if inputs.aliases.get("std").is_some_and(|path| path != "std") {
        return Err("Compiler harness shadows the standard crate".into());
    }
    for item in &file.items {
        let name = match item {
            Item::Struct(value) => &value.ident,
            Item::Enum(value) => &value.ident,
            Item::Union(value) => &value.ident,
            Item::Type(value) => &value.ident,
            Item::Trait(value) => &value.ident,
            _ => continue,
        };
        if inputs.aliases.contains_key(&name.to_string()) {
            return Err("Compiler harness shadows an imported interface".into());
        }
    }
    for item in &file.items {
        if let Item::Static(item) = item
            && testing(&item.attrs)
            && super::analysis::enabled(&item.attrs, false, Some(true))
            && unit_mutex(inputs, item)
        {
            inputs.mutexes.insert(item.ident.to_string());
        }
    }
    Ok(())
}

pub(super) fn unit_mutex(inputs: &CompilerInputs, item: &syn::ItemStatic) -> bool {
    let Type::Path(value) = item.ty.as_ref() else {
        return false;
    };
    let mut path = value.path.clone();
    let Some(last) = path.segments.last_mut() else {
        return false;
    };
    let syn::PathArguments::AngleBracketed(arguments) = &last.arguments else {
        return false;
    };
    if arguments.args.len() != 1
        || !matches!(arguments.args.first(), Some(syn::GenericArgument::Type(Type::Tuple(value))) if value.elems.is_empty())
    {
        return false;
    }
    last.arguments = syn::PathArguments::None;
    if external(inputs, &path) != "std::sync::Mutex" {
        return false;
    }
    let Expr::Call(value) = item.expr.as_ref() else {
        return false;
    };
    let Expr::Path(function) = value.func.as_ref() else {
        return false;
    };
    external(inputs, &function.path) == "std::sync::Mutex::new"
        && value.args.len() == 1
        && matches!(value.args.first(), Some(Expr::Tuple(value)) if value.elems.is_empty())
}

pub(super) fn synchronized(inputs: &CompilerInputs, expression: &Expr) -> bool {
    let Expr::Match(value) = expression else {
        return false;
    };
    let Expr::MethodCall(lock) = value.expr.as_ref() else {
        return false;
    };
    let Expr::Path(receiver) = lock.receiver.as_ref() else {
        return false;
    };
    let Some(name) = receiver.path.get_ident() else {
        return false;
    };
    if lock.method != "lock"
        || !lock.args.is_empty()
        || !inputs.mutexes.contains(&name.to_string())
        || value.arms.len() != 2
    {
        return false;
    }
    let mut seen = BTreeSet::new();
    for arm in &value.arms {
        if arm.guard.is_some() {
            return false;
        }
        let Pat::TupleStruct(pattern) = &arm.pat else {
            return false;
        };
        let Some(variant) = pattern.path.get_ident() else {
            return false;
        };
        if pattern.elems.len() != 1 || inputs.aliases.contains_key(&variant.to_string()) {
            return false;
        }
        let Some(Pat::Ident(binding)) = pattern.elems.first() else {
            return false;
        };
        if binding.by_ref.is_some() || binding.mutability.is_some() || binding.subpat.is_some() {
            return false;
        }
        match variant.to_string().as_str() {
            "Ok" if matches!(arm.body.as_ref(), Expr::Path(value) if value.path.is_ident(&binding.ident)) =>
                {}
            "Err" if matches!(arm.body.as_ref(), Expr::MethodCall(value) if value.method == "into_inner" && value.args.is_empty() && matches!(value.receiver.as_ref(), Expr::Path(value) if value.path.is_ident(&binding.ident))) =>
                {}
            _ => return false,
        }
        if !seen.insert(variant.to_string()) {
            return false;
        }
    }
    true
}

pub(super) fn glob_import(tree: &UseTree) -> bool {
    match tree {
        UseTree::Path(value) => glob_import(&value.tree),
        UseTree::Group(value) => {
            for item in &value.items {
                if glob_import(item) {
                    return true;
                }
            }
            false
        }
        UseTree::Glob(_) => true,
        _ => false,
    }
}

pub(super) fn cargo_directory(source: &Path) -> Result<PathBuf, String> {
    let directory = source
        .ancestors()
        .skip(1)
        .find(|path| path.join("Cargo.toml").is_file())
        .ok_or("Compiler harness has no Cargo manifest")?;
    Ok(directory.to_path_buf())
}

pub(super) fn testing(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        attribute.path().is_ident("cfg")
            && matches!(&attribute.meta, syn::Meta::List(list) if list.tokens.to_string() == "test")
    })
}

pub(super) fn imports(inputs: &mut CompilerInputs, tree: &UseTree, prefix: &str) {
    match tree {
        UseTree::Path(value) => imports(inputs, &value.tree, &format!("{prefix}{}::", value.ident)),
        UseTree::Name(value) => {
            import(
                inputs,
                value.ident.to_string(),
                format!("{prefix}{}", value.ident),
            );
        }
        UseTree::Rename(value) => {
            import(
                inputs,
                value.rename.to_string(),
                format!("{prefix}{}", value.ident),
            );
        }
        UseTree::Group(value) => {
            for item in &value.items {
                imports(inputs, item, prefix);
            }
        }
        UseTree::Glob(_) => {}
    }
}

pub(super) fn import(inputs: &mut CompilerInputs, name: String, path: String) {
    match inputs.aliases.entry(name) {
        Entry::Occupied(mut entry) => {
            entry.insert(String::new());
        }
        Entry::Vacant(entry) => {
            entry.insert(path);
        }
    }
}

pub(super) fn external(inputs: &CompilerInputs, path: &syn::Path) -> String {
    let name = path.to_token_stream().to_string().replace(' ', "");
    let (root, suffix) = name.split_once("::").unwrap_or((&name, ""));
    match inputs.aliases.get(root) {
        Some(alias) if !suffix.is_empty() => format!("{alias}::{suffix}"),
        Some(alias) => alias.clone(),
        None => name,
    }
}

pub(super) fn scope_items(inputs: &mut CompilerInputs, block: &syn::Block) {
    for statement in &block.stmts {
        let Stmt::Item(item) = statement else {
            continue;
        };
        let (name, attributes) = match item {
            Item::Static(value) => (&value.ident, &value.attrs),
            Item::Const(value) => (&value.ident, &value.attrs),
            _ => continue,
        };
        if !super::analysis::effect_enabled(inputs, attributes) {
            continue;
        }
        inputs.mutexes.remove(&name.to_string());
        if let Item::Static(value) = item
            && unit_mutex(inputs, value)
        {
            inputs.mutexes.insert(name.to_string());
        }
    }
}
