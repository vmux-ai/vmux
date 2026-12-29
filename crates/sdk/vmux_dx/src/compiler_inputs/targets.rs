use std::collections::{BTreeMap, BTreeSet};

use syn::visit;
use syn::{Expr, Pat, Stmt};

use super::CompilerInputs;
use super::analysis;
use super::project;

#[derive(Clone)]
pub(super) struct Compilation {
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) manifest: toml::Value,
    pub(super) writes: Vec<SourceWrite>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct SourceWrite {
    pub(super) path: Vec<String>,
    pub(super) source: Option<usize>,
}

struct TargetPaths(Vec<Vec<String>>);

impl From<(&Compilation, &str)> for TargetPaths {
    fn from((compilation, name): (&Compilation, &str)) -> Self {
        let manifest = &compilation.manifest;
        let kind = compilation.kind.as_str();
        let group = match kind {
            "--example" => "example",
            "--bin" => "bin",
            "--lib" => "lib",
            _ => return Self(Vec::new()),
        };
        if group == "lib" {
            let path = manifest
                .get("lib")
                .and_then(|value| value.get("path"))
                .and_then(toml::Value::as_str)
                .unwrap_or("src/lib.rs");
            return Self(project::relative(path).into_iter().collect());
        }
        if let Some(targets) = manifest.get(group).and_then(toml::Value::as_array) {
            for target in targets {
                if target.get("name").and_then(toml::Value::as_str) != Some(name) {
                    continue;
                }
                if let Some(path) = target.get("path").and_then(toml::Value::as_str) {
                    return Self(project::relative(path).into_iter().collect());
                }
            }
        }
        let automatic = if group == "example" {
            "autoexamples"
        } else {
            "autobins"
        };
        if manifest
            .get("package")
            .and_then(|value| value.get(automatic))
            .and_then(toml::Value::as_bool)
            == Some(false)
        {
            return Self(Vec::new());
        }
        let parts = match project::relative(name) {
            Some(parts) if parts.len() == 1 => parts,
            _ => return Self(Vec::new()),
        };
        let prefix = if group == "example" {
            vec!["examples".into()]
        } else {
            vec!["src".into(), "bin".into()]
        };
        let mut file = prefix.clone();
        file.push(format!("{}.rs", parts[0]));
        let mut main = prefix;
        main.push(parts[0].clone());
        main.push("main.rs".into());
        let mut paths = vec![file, main];
        if group == "bin"
            && manifest
                .get("package")
                .and_then(|package| package.get("name"))
                .and_then(toml::Value::as_str)
                == Some(name)
        {
            paths.push(vec!["src".into(), "main.rs".into()]);
        }
        Self(paths)
    }
}

struct ResolvedSource(Option<usize>);

impl From<(&Compilation, &[Option<String>])> for ResolvedSource {
    fn from((compilation, arguments): (&Compilation, &[Option<String>])) -> Self {
        let Some(name) = concrete(&compilation.name, arguments) else {
            return Self(None);
        };
        let targets = TargetPaths::from((compilation, name.as_str())).0;
        let mut written = BTreeMap::new();
        for write in &compilation.writes {
            let mut resolved = Vec::new();
            for part in &write.path {
                let Some(part) = concrete(part, arguments) else {
                    return Self(None);
                };
                let Some(relative) = project::relative(&part) else {
                    return Self(None);
                };
                resolved.extend(relative);
            }
            written.insert(resolved, write.source);
        }
        let mut selected = None;
        for target in targets {
            let Some(source) = written.get(&target) else {
                continue;
            };
            if selected.is_some() {
                return Self(None);
            }
            selected = Some(*source);
        }
        Self(selected.flatten())
    }
}

fn concrete(value: &str, arguments: &[Option<String>]) -> Option<String> {
    let mut resolved = String::new();
    for (index, part) in value.split('\0').enumerate() {
        if index % 2 == 0 {
            resolved.push_str(part);
        } else {
            let position = part.parse::<usize>().ok()?;
            resolved.push_str(arguments.get(position)?.as_deref()?);
        }
    }
    Some(resolved)
}

pub(super) fn record_tuple_call(
    inputs: &mut CompilerInputs,
    pattern: &syn::PatTuple,
    elements: &syn::ExprArray,
    call: &syn::ExprMethodCall,
    invalid: &BTreeSet<String>,
    compilations: &[Compilation],
) {
    for input in &elements.elems {
        if !analysis::enabled(analysis::expression_attributes(input), false, Some(true)) {
            continue;
        }
        let Expr::Tuple(tuple) = input else {
            continue;
        };
        let mut arguments = Vec::new();
        for argument in &call.args {
            let value = match argument {
                Expr::Path(value) => {
                    let Some(name) = value.path.get_ident() else {
                        arguments.push(None);
                        continue;
                    };
                    if invalid.contains(&name.to_string()) {
                        arguments.push(None);
                        continue;
                    }
                    let position = pattern.elems.iter().position(
                        |value| matches!(value, Pat::Ident(binding) if binding.ident == *name),
                    );
                    position.and_then(|position| tuple.elems.iter().nth(position))
                }
                value => Some(value),
            };
            let literal = match value {
                Some(Expr::Lit(value)) => match &value.lit {
                    syn::Lit::Str(value) if !value.value().contains('\0') => Some(value.value()),
                    _ => None,
                },
                _ => None,
            };
            arguments.push(literal);
        }
        for compilation in compilations {
            let Some(position) = ResolvedSource::from((compilation, arguments.as_slice())).0 else {
                continue;
            };
            let Some(Expr::Path(argument)) = call.args.iter().nth(position) else {
                continue;
            };
            let Some(argument) = argument.path.get_ident() else {
                continue;
            };
            if invalid.contains(&argument.to_string()) {
                continue;
            }
            let Some(index) = pattern.elems.iter().position(
                |value| matches!(value, Pat::Ident(binding) if binding.ident == *argument),
            ) else {
                continue;
            };
            if let Some(Expr::Macro(value)) = tuple.elems.iter().nth(index)
                && value.mac.path.is_ident("include_str")
                && let Ok(path) = syn::parse2::<syn::LitStr>(value.mac.tokens.clone())
            {
                inputs.included.insert(path.value());
            }
        }
    }
}

pub(super) fn visit_for_loop(inputs: &mut CompilerInputs, expression: &syn::ExprForLoop) {
    if !inputs.method.is_empty() || inputs.constructor {
        analysis::unknown(inputs);
        return;
    }
    if inputs.uncertain {
        visit::visit_expr_for_loop(inputs, expression);
        return;
    }
    let (Pat::Tuple(pattern), Expr::Array(elements)) =
        (expression.pat.as_ref(), expression.expr.as_ref())
    else {
        visit::visit_expr_for_loop(inputs, expression);
        return;
    };
    let mut invalid = BTreeSet::new();
    for statement in &expression.body.stmts {
        match statement {
            Stmt::Local(local) => {
                if let Pat::Ident(binding) = &local.pat {
                    invalid.insert(binding.ident.to_string());
                }
            }
            Stmt::Expr(Expr::Assign(value), _) => {
                if let Expr::Path(value) = value.left.as_ref()
                    && let Some(name) = value.path.get_ident()
                {
                    invalid.insert(name.to_string());
                }
            }
            Stmt::Expr(Expr::Return(_) | Expr::Break(_) | Expr::Continue(_), _) => break,
            Stmt::Expr(Expr::MethodCall(call), _) => {
                if !analysis::effect_enabled(inputs, &call.attrs) {
                    if inputs.uncertain {
                        inputs.bindings.clear();
                    }
                    continue;
                }
                let Expr::Path(receiver) = call.receiver.as_ref() else {
                    continue;
                };
                let Some(receiver) = receiver.path.get_ident() else {
                    continue;
                };
                if !inputs.bindings.contains(&receiver.to_string())
                    || invalid.contains(&receiver.to_string())
                {
                    continue;
                }
                let Some(compilations) = inputs.methods.get(&call.method.to_string()).cloned()
                else {
                    invalid.insert(receiver.to_string());
                    continue;
                };
                record_tuple_call(inputs, pattern, elements, call, &invalid, &compilations);
            }
            _ => {
                inputs.bindings.clear();
            }
        }
    }
    visit::visit_expr_for_loop(inputs, expression);
}
