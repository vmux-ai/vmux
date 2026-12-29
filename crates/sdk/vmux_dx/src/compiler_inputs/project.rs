use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::path::{Component, Path, PathBuf};
use std::ptr;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::Visit;
use syn::{Expr, Pat, Stmt, Type};

use super::CompilerInputs;
use super::targets::SourceWrite;

pub(super) fn constructor(function: &syn::ImplItemFn, owner: &str) -> bool {
    !function
        .sig
        .inputs
        .iter()
        .any(|input| matches!(input, syn::FnArg::Receiver(_)))
        && matches!(&function.sig.output, syn::ReturnType::Type(_, value) if matches!(value.as_ref(), Type::Path(value) if value.path.is_ident("Self") || value.path.is_ident(owner)))
}

pub(super) fn project(
    inputs: &mut CompilerInputs,
    function: &syn::ImplItemFn,
) -> Result<(), String> {
    let previous = mem::take(&mut inputs.projects);
    let mutexes = inputs.mutexes.clone();
    inputs.constructor = true;
    inputs.uncertain = false;
    inputs.local_paths.clear();
    inputs.fixed_paths.clear();
    inputs.local_temporaries.clear();
    inputs.written.clear();
    for input in &function.sig.inputs {
        if let syn::FnArg::Typed(input) = input
            && let Pat::Ident(binding) = input.pat.as_ref()
        {
            inputs.mutexes.remove(&binding.ident.to_string());
        }
    }
    super::interfaces::scope_items(inputs, &function.block);
    for statement in &function.block.stmts {
        if let Stmt::Local(local) = statement
            && let Some(init) = &local.init
            && init.diverge.is_none()
            && super::analysis::effect_enabled(inputs, &local.attrs)
            && super::analysis::effect_enabled(
                inputs,
                super::analysis::expression_attributes(&init.expr),
            )
            && super::interfaces::synchronized(inputs, &init.expr)
        {
            if let Pat::Ident(binding) = &local.pat {
                inputs.mutexes.remove(&binding.ident.to_string());
            }
            continue;
        }
        inputs.visit_stmt(statement);
        if matches!(
            statement,
            Stmt::Expr(Expr::Return(_) | Expr::Break(_) | Expr::Continue(_), _)
        ) {
            super::analysis::unknown(inputs);
            break;
        }
    }
    inputs.constructor = false;
    inputs.mutexes = mutexes;
    if inputs.uncertain {
        return Err("Compiler project has unproven control flow".into());
    }
    let Some(Stmt::Expr(Expr::Struct(value), _)) = function.block.stmts.last() else {
        return Err("Compiler project constructor must return its owned fields".into());
    };
    if !value.path.is_ident("Self") && !value.path.is_ident(&inputs.harness) {
        return Err("Compiler project constructor returns a different owner".into());
    }
    let (projects, owned) = collect_project_fields(inputs, previous, value)?;
    inputs.projects = projects;
    if owned {
        inputs.constructors.insert(function.sig.ident.to_string());
    }
    inputs.local_paths.clear();
    inputs.fixed_paths.clear();
    inputs.local_temporaries.clear();
    Ok(())
}

pub(super) fn collect_project_fields(
    inputs: &mut CompilerInputs,
    mut projects: BTreeMap<String, toml::Value>,
    value: &syn::ExprStruct,
) -> Result<(BTreeMap<String, toml::Value>, bool), String> {
    let mut owned = false;
    for field in &value.fields {
        let syn::Member::Named(name) = &field.member else {
            continue;
        };
        if let Some(path) = fixed(inputs, &field.expr)
            && let Some(previous) = inputs.source_paths.insert(name.to_string(), path.clone())
            && previous != path
        {
            return Err("Compiler project constructors use different source roots".into());
        }
        if !inputs.temporaries.contains(&name.to_string()) {
            continue;
        }
        let Expr::Path(path) = &field.expr else {
            return Err("Compiler project field must retain its created temporary".into());
        };
        let local = path
            .path
            .get_ident()
            .ok_or("Compiler project field is unresolved")?;
        let identity = inputs
            .local_temporaries
            .get(&local.to_string())
            .ok_or("Compiler project temporary is unresolved")?;
        let manifest = inputs
            .projects
            .get(identity)
            .ok_or("Compiler project has no proven manifest")?;
        if let Some(previous) = projects.insert(name.to_string(), manifest.clone())
            && previous != *manifest
        {
            return Err("Compiler project constructors use different targets".into());
        }
        let writes: Vec<_> = inputs
            .written
            .iter()
            .filter(|(root, _, _)| root == identity)
            .map(|(_, path, source)| SourceWrite {
                path: path.clone(),
                source: *source,
            })
            .collect();
        if let Some(previous) = inputs
            .project_writes
            .insert(name.to_string(), writes.clone())
            && previous != writes
        {
            return Err("Compiler project constructors create different source paths".into());
        }
        owned = true;
    }
    Ok((projects, owned))
}

pub(super) fn relative(value: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    for part in Path::new(value).components() {
        match part {
            Component::Normal(value) => parts.push(value.to_str()?.to_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts)
}

pub(super) fn string(inputs: &CompilerInputs, expression: &Expr) -> Option<String> {
    match expression {
        Expr::Lit(value) => {
            let syn::Lit::Str(value) = &value.lit else {
                return None;
            };
            let value = value.value();
            (!value.contains('\0')).then_some(value)
        }
        Expr::Path(value) => {
            let position = inputs
                .parameters
                .get(&value.path.get_ident()?.to_string())?;
            Some(format!("\0{position}\0"))
        }
        Expr::Macro(value) if value.mac.path.is_ident("format") => formatted(inputs, &value.mac),
        Expr::Reference(value) => string(inputs, &value.expr),
        Expr::Paren(value) => string(inputs, &value.expr),
        _ => None,
    }
}

pub(super) fn formatted(inputs: &CompilerInputs, value: &syn::Macro) -> Option<String> {
    let arguments = Punctuated::<Expr, syn::Token![,]>::parse_terminated
        .parse2(value.tokens.clone())
        .ok()?;
    let Expr::Lit(first) = arguments.first()? else {
        return None;
    };
    let syn::Lit::Str(template) = &first.lit else {
        return None;
    };
    let template = template.value();
    if template.contains('\0') {
        return None;
    }
    let mut result = String::new();
    let mut chars = template.chars().peekable();
    let mut positional = 1;
    let mut consumed = BTreeSet::new();
    while let Some(character) = chars.next() {
        if character != '{' {
            if character == '}' && chars.next()? != '}' {
                return None;
            }
            result.push(character);
            continue;
        }
        if chars.peek() == Some(&'{') {
            chars.next();
            result.push('{');
            continue;
        }
        let mut placeholder = String::new();
        loop {
            let character = chars.next()?;
            if character == '}' {
                break;
            }
            placeholder.push(character);
        }
        if placeholder.is_empty() {
            result.push_str(&string(inputs, arguments.iter().nth(positional)?)?);
            consumed.insert(positional);
            positional += 1;
        } else if let Ok(index) = placeholder.parse::<usize>() {
            result.push_str(&string(inputs, arguments.iter().nth(index + 1)?)?);
            consumed.insert(index + 1);
        } else {
            let expression = syn::parse_str::<Expr>(&placeholder).ok()?;
            result.push_str(&string(inputs, &expression)?);
        }
    }
    if consumed.len() + 1 != arguments.len() {
        return None;
    }
    Some(result)
}

pub(super) fn destination(
    inputs: &CompilerInputs,
    expression: &Expr,
) -> Option<(String, Vec<String>)> {
    match expression {
        Expr::MethodCall(call) if call.method == "path" && call.args.is_empty() => {
            let name = match call.receiver.as_ref() {
                Expr::Field(field) if matches!(field.base.as_ref(), Expr::Path(value) if value.path.is_ident("self")) =>
                {
                    let syn::Member::Named(name) = &field.member else {
                        return None;
                    };
                    inputs
                        .temporaries
                        .contains(&name.to_string())
                        .then(|| name.to_string())?
                }
                Expr::Path(path) => {
                    let name = path.path.get_ident()?.to_string();
                    inputs.local_temporaries.get(&name)?.clone()
                }
                _ => return None,
            };
            Some((name, Vec::new()))
        }
        Expr::MethodCall(call) if call.method == "join" && call.args.len() == 1 => {
            let (root, mut parts) = destination(inputs, &call.receiver)?;
            parts.extend(relative(&string(inputs, call.args.first()?)?)?);
            Some((root, parts))
        }
        Expr::Path(path) => inputs
            .local_paths
            .get(&path.path.get_ident()?.to_string())
            .cloned(),
        Expr::Reference(value) => destination(inputs, &value.expr),
        Expr::Paren(value) => destination(inputs, &value.expr),
        _ => None,
    }
}

pub(super) fn fixed(inputs: &CompilerInputs, expression: &Expr) -> Option<PathBuf> {
    match expression {
        Expr::Path(path) => inputs
            .fixed_paths
            .get(&path.path.get_ident()?.to_string())
            .cloned(),
        Expr::MethodCall(call) if call.method == "join" && call.args.len() == 1 => {
            let mut path = fixed(inputs, &call.receiver)?;
            let value = string(inputs, call.args.first()?)?;
            if value.contains('\0') {
                return None;
            }
            for part in relative(&value)? {
                path.push(part);
            }
            Some(path)
        }
        Expr::Field(field) if matches!(field.base.as_ref(), Expr::Path(value) if value.path.is_ident("self")) =>
        {
            let syn::Member::Named(name) = &field.member else {
                return None;
            };
            inputs.source_paths.get(&name.to_string()).cloned()
        }
        Expr::MethodCall(call)
            if call.method == "to_str" && call.args.is_empty()
                || super::analysis::guarded(call) =>
        {
            fixed(inputs, &call.receiver)
        }
        Expr::Reference(value) => fixed(inputs, &value.expr),
        Expr::Paren(value) => fixed(inputs, &value.expr),
        _ => None,
    }
}

pub(super) fn local_origin(inputs: &mut CompilerInputs, name: &str, expression: &Expr) {
    let temporary = match expression {
        Expr::Path(path) => path
            .path
            .get_ident()
            .and_then(|name| inputs.local_temporaries.get(&name.to_string()))
            .cloned(),
        _ => None,
    };
    inputs.local_paths.remove(name);
    inputs.fixed_paths.remove(name);
    inputs.local_temporaries.remove(name);
    if let Some(temporary) = temporary {
        inputs.local_temporaries.insert(name.to_owned(), temporary);
        return;
    }
    let origin = match expression {
        Expr::MethodCall(call) if super::analysis::guarded(call) => call.receiver.as_ref(),
        _ => expression,
    };
    if inputs.constructor
        && let Expr::Call(call) = origin
        && let Expr::Path(function) = call.func.as_ref()
    {
        match super::interfaces::external(inputs, &function.path).as_str() {
            "tempfile::tempdir" if !ptr::eq(origin, expression) => {
                let identity = format!("temporary:{}", inputs.next_temporary);
                inputs.next_temporary += 1;
                inputs.local_temporaries.insert(name.to_owned(), identity);
                return;
            }
            "std::path::PathBuf::from" => {
                if let Some(Expr::Macro(value)) = call.args.first()
                    && value.mac.path.is_ident("env")
                    && let Ok(value) = syn::parse2::<syn::LitStr>(value.mac.tokens.clone())
                    && value.value() == "CARGO_MANIFEST_DIR"
                {
                    inputs
                        .fixed_paths
                        .insert(name.to_owned(), inputs.source_directory.clone());
                    return;
                }
            }
            _ => {}
        }
    }
    if let Some(path) = destination(inputs, expression) {
        inputs.local_paths.insert(name.to_owned(), path);
    }
    if let Some(path) = fixed(inputs, expression) {
        inputs.fixed_paths.insert(name.to_owned(), path);
    }
}
