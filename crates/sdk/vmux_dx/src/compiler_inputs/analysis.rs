use quote::ToTokens;
use syn::parse::Parser;
use syn::{Expr, Stmt};

use super::CompilerInputs;
use super::targets::{Compilation, SourceWrite};

pub(super) fn command<'a>(
    inputs: &CompilerInputs,
    expression: &'a Expr,
) -> Option<(String, Vec<&'a Expr>)> {
    match expression {
        Expr::Call(call)
            if matches!(call.func.as_ref(), Expr::Path(value) if super::interfaces::external(inputs, &value.path) == "std::process::Command::new")
                && matches!(call.args.first(), Some(Expr::Lit(value)) if matches!(&value.lit, syn::Lit::Str(value) if value.value() == "cargo")) =>
        {
            Some((String::new(), Vec::new()))
        }
        Expr::MethodCall(call) => {
            let (mut directory, mut arguments) = command(inputs, &call.receiver)?;
            match call.method.to_string().as_str() {
                "args" => {
                    let Some(Expr::Array(values)) = call.args.first() else {
                        return None;
                    };
                    arguments.extend(values.elems.iter());
                }
                "arg" => arguments.push(call.args.first()?),
                "current_dir" => {
                    let (root, parts) = super::project::destination(inputs, call.args.first()?)?;
                    if !parts.is_empty() {
                        return None;
                    }
                    directory = root;
                }
                "env" => {
                    if call.args.len() != 2
                        || super::project::string(inputs, call.args.first()?)? != "DYLINT_RUSTFLAGS"
                    {
                        return None;
                    }
                    let flags = super::project::string(inputs, call.args.iter().nth(1)?)?;
                    let mut flags = flags.split_whitespace();
                    while let Some(level) = flags.next() {
                        if !matches!(level, "-A" | "-W" | "-D" | "-F") {
                            return None;
                        }
                        let name = flags.next()?;
                        if !name
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                        {
                            return None;
                        }
                    }
                }
                _ => return None,
            }
            Some((directory, arguments))
        }
        Expr::Paren(value) => command(inputs, &value.expr),
        _ => None,
    }
}

pub(super) fn compilation(inputs: &mut CompilerInputs, expression: &Expr) {
    if inputs.uncertain {
        return;
    }
    let Some((directory, arguments)) = command(inputs, expression) else {
        return;
    };
    let Some(separator) = arguments
        .iter()
        .position(|argument| super::project::string(inputs, argument).as_deref() == Some("--"))
    else {
        return;
    };
    if !dylint_arguments(inputs, &arguments[..separator]) {
        return;
    }
    let mut selected = None;
    let mut index = separator + 1;
    while index < arguments.len() {
        let Some(argument) = super::project::string(inputs, arguments[index]) else {
            return;
        };
        match argument.as_str() {
            "--example" | "--bin" => {
                if selected.is_some() {
                    return;
                }
                index += 1;
                let Some(name) = arguments
                    .get(index)
                    .and_then(|value| super::project::string(inputs, value))
                else {
                    return;
                };
                selected = Some((argument, name));
            }
            "--lib" => {
                if selected.is_some() {
                    return;
                }
                selected = Some((argument, String::new()));
            }
            "--locked" | "--offline" | "--release" | "--message-format=json" => {}
            _ => return,
        }
        index += 1;
    }
    let Some((kind, name)) = selected else {
        return;
    };
    let Some(manifest) = inputs.projects.get(&directory) else {
        return;
    };
    let mut writes = inputs
        .project_writes
        .get(&directory)
        .cloned()
        .unwrap_or_default();
    for (root, path, source) in &inputs.written {
        if root == &directory {
            writes.push(SourceWrite {
                path: path.clone(),
                source: *source,
            });
        }
    }
    inputs
        .methods
        .entry(inputs.method.clone())
        .or_default()
        .push(Compilation {
            kind,
            name,
            manifest: manifest.clone(),
            writes,
        });
}

pub(super) fn dylint_arguments(inputs: &CompilerInputs, arguments: &[&Expr]) -> bool {
    if arguments
        .first()
        .and_then(|value| super::project::string(inputs, value))
        .as_deref()
        != Some("dylint")
    {
        return false;
    }
    let mut index = 1;
    let mut library = false;
    while index < arguments.len() {
        if super::project::string(inputs, arguments[index]).as_deref() != Some("--path") || library
        {
            return false;
        }
        index += 1;
        if arguments
            .get(index)
            .and_then(|value| super::project::fixed(inputs, value))
            .as_deref()
            != Some(inputs.source_directory.as_path())
        {
            return false;
        }
        library = true;
        index += 1;
    }
    library
}

pub(super) fn filesystem(
    inputs: &mut CompilerInputs,
    call: &syn::ExprCall,
    successful: bool,
) -> bool {
    let Expr::Path(function) = call.func.as_ref() else {
        return false;
    };
    let operation = super::interfaces::external(inputs, &function.path);
    if operation != "std::fs::write" && operation != "std::fs::copy" {
        return false;
    }
    let destination = if operation == "std::fs::copy" {
        call.args.iter().nth(1)
    } else {
        call.args.first()
    };
    let Some(destination) =
        destination.and_then(|value| super::project::destination(inputs, value))
    else {
        unknown(inputs);
        return true;
    };
    if destination.1 == ["Cargo.toml"] {
        let source = if operation == "std::fs::copy" {
            call.args
                .first()
                .and_then(|value| super::project::fixed(inputs, value))
                .and_then(|path| super::discovery::regular(&path).ok())
        } else {
            call.args
                .iter()
                .nth(1)
                .and_then(|value| super::project::string(inputs, value))
        };
        let manifest = source
            .filter(|_| successful)
            .and_then(|source| toml::from_str::<toml::Value>(&source).ok());
        match manifest {
            Some(manifest)
                if manifest
                    .get("package")
                    .and_then(|value| value.get("name"))
                    .and_then(toml::Value::as_str)
                    .is_some() =>
            {
                inputs.projects.insert(destination.0, manifest);
            }
            _ => {
                inputs.projects.remove(&destination.0);
            }
        }
        return true;
    }
    let position = if successful && operation == "std::fs::write" {
        call.args.iter().nth(1).and_then(|value| match value {
            Expr::Path(path) => inputs
                .parameters
                .get(&path.path.get_ident()?.to_string())
                .copied(),
            _ => None,
        })
    } else {
        None
    };
    inputs
        .written
        .push((destination.0, destination.1, position));
    true
}

pub(super) fn guarded(call: &syn::ExprMethodCall) -> bool {
    match call.method.to_string().as_str() {
        "unwrap" => call.args.is_empty(),
        "expect" => {
            call.args.len() == 1
                && matches!(call.args.first(), Some(Expr::Lit(value)) if matches!(value.lit, syn::Lit::Str(_)))
        }
        _ => false,
    }
}

pub(super) fn unknown(inputs: &mut CompilerInputs) {
    inputs.written.clear();
    inputs.projects.clear();
    inputs.uncertain = true;
}

pub(super) fn effect_enabled(inputs: &mut CompilerInputs, attributes: &[syn::Attribute]) -> bool {
    if enabled(attributes, false, Some(true)) {
        return true;
    }
    if !inputs.harness.is_empty() && enabled(attributes, true, Some(true)) {
        unknown(inputs);
    }
    false
}

pub(super) fn expression_attributes(expression: &Expr) -> &[syn::Attribute] {
    match expression {
        Expr::Array(value) => &value.attrs,
        Expr::Assign(value) => &value.attrs,
        Expr::Async(value) => &value.attrs,
        Expr::Await(value) => &value.attrs,
        Expr::Binary(value) => &value.attrs,
        Expr::Block(value) => &value.attrs,
        Expr::Break(value) => &value.attrs,
        Expr::Call(value) => &value.attrs,
        Expr::Cast(value) => &value.attrs,
        Expr::Closure(value) => &value.attrs,
        Expr::Const(value) => &value.attrs,
        Expr::Continue(value) => &value.attrs,
        Expr::Field(value) => &value.attrs,
        Expr::ForLoop(value) => &value.attrs,
        Expr::Group(value) => &value.attrs,
        Expr::If(value) => &value.attrs,
        Expr::Index(value) => &value.attrs,
        Expr::Infer(value) => &value.attrs,
        Expr::Let(value) => &value.attrs,
        Expr::Lit(value) => &value.attrs,
        Expr::Loop(value) => &value.attrs,
        Expr::Macro(value) => &value.attrs,
        Expr::Match(value) => &value.attrs,
        Expr::MethodCall(value) => &value.attrs,
        Expr::Paren(value) => &value.attrs,
        Expr::Path(value) => &value.attrs,
        Expr::Range(value) => &value.attrs,
        Expr::RawAddr(value) => &value.attrs,
        Expr::Reference(value) => &value.attrs,
        Expr::Repeat(value) => &value.attrs,
        Expr::Return(value) => &value.attrs,
        Expr::Struct(value) => &value.attrs,
        Expr::Try(value) => &value.attrs,
        Expr::TryBlock(value) => &value.attrs,
        Expr::Tuple(value) => &value.attrs,
        Expr::Unary(value) => &value.attrs,
        Expr::Unsafe(value) => &value.attrs,
        Expr::While(value) => &value.attrs,
        Expr::Yield(value) => &value.attrs,
        _ => &[],
    }
}

pub(super) fn enabled(attributes: &[syn::Attribute], unknown: bool, testing: Option<bool>) -> bool {
    for attribute in attributes {
        if attribute.path().is_ident("ignore") {
            return false;
        }
        if attribute.path().is_ident("cfg_attr")
            && let syn::Meta::List(list) = &attribute.meta
        {
            let Ok(values) =
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated
                    .parse2(list.tokens.clone())
            else {
                return false;
            };
            let Some(predicate) = values
                .first()
                .and_then(|value| syn::parse2::<Expr>(value.to_token_stream()).ok())
            else {
                return false;
            };
            match condition(&predicate, testing) {
                Some(false) => continue,
                None => return unknown,
                Some(true) => {
                    let mut nested = Vec::new();
                    for value in values.iter().skip(1) {
                        nested.push(syn::parse_quote!(#[#value]));
                    }
                    if !enabled(&nested, unknown, testing) {
                        return false;
                    }
                }
            }
        }
        if attribute.path().is_ident("cfg")
            && let syn::Meta::List(list) = &attribute.meta
        {
            let Ok(predicate) = syn::parse2::<Expr>(list.tokens.clone()) else {
                return false;
            };
            if !condition(&predicate, testing).unwrap_or(unknown) {
                return false;
            }
        }
    }
    true
}

pub(super) fn condition(expression: &Expr, testing: Option<bool>) -> Option<bool> {
    match expression {
        Expr::Path(value) if value.path.is_ident("test") => testing,
        Expr::Call(call) => {
            let Expr::Path(function) = call.func.as_ref() else {
                return None;
            };
            if function.path.is_ident("not") && call.args.len() == 1 {
                return Some(!condition(call.args.first()?, testing)?);
            }
            let all = function.path.is_ident("all");
            if !all && !function.path.is_ident("any") {
                return None;
            }
            let mut unknown = false;
            for argument in &call.args {
                match condition(argument, testing) {
                    Some(value) if value != all => return Some(!all),
                    Some(_) => {}
                    None => unknown = true,
                }
            }
            if unknown { None } else { Some(all) }
        }
        _ => None,
    }
}

pub(super) fn boolean(expression: &Expr) -> Option<bool> {
    match expression {
        Expr::Lit(value) => match &value.lit {
            syn::Lit::Bool(value) => Some(value.value),
            _ => None,
        },
        Expr::Paren(value) => boolean(&value.expr),
        Expr::Group(value) => boolean(&value.expr),
        Expr::Block(value) => match value.block.stmts.last() {
            Some(Stmt::Expr(value, None)) => boolean(value),
            _ => None,
        },
        _ => None,
    }
}
