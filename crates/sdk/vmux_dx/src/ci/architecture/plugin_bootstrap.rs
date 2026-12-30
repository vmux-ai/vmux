use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    BinOp, Expr, ExprCall, ExprIf, ExprMethodCall, GenericArgument, ImplItem, Item, ItemMod,
    Path as SynPath, PathArguments, ReturnType, Token, Type, UnOp, UseTree,
};

use crate::Result;

use super::scope::PathScopeMatch;
use super::spec::{LayerSpec, PathScope, RuleSpec};
use super::syntax::CfgTestCheck;
use super::walk::{RelativePath, WorkspaceWalker};

pub struct PluginBootstrapScanner<'a> {
    root: &'a Path,
    scope: PathScope,
}

impl<'a> TryFrom<(&'a Path, &'a LayerSpec, &'a RuleSpec)> for PluginBootstrapScanner<'a> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, layers, rule): (&'a Path, &'a LayerSpec, &'a RuleSpec)) -> Result<Self> {
        let scope = PathScope::try_from((
            layers,
            rule.crate_globs.as_slice(),
            rule.layers.as_slice(),
            rule.exclude_globs.as_slice(),
        ))?;
        Ok(Self { root, scope })
    }
}

impl From<&PluginBootstrapScanner<'_>> for BTreeMap<String, usize> {
    fn from(scanner: &PluginBootstrapScanner<'_>) -> Self {
        let files = Vec::<PathBuf>::from(WorkspaceWalker::ProductionSources {
            dir: scanner.root,
            skip_build_rs: true,
        });
        let mut sites = BTreeMap::new();
        for path in files {
            let rel_str = String::from(RelativePath(scanner.root, &path));
            if !bool::from(PathScopeMatch(&scanner.scope, &rel_str)) {
                continue;
            }
            let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            else {
                continue;
            };
            let Ok(file) = syn::parse_file(&source) else {
                continue;
            };
            let mut collector = ModuleBootstrapCollector {
                rel_path: &rel_str,
                sites: &mut sites,
            };
            collector.extend([file.items.as_slice()]);
        }
        sites
    }
}

struct ModuleBootstrapCollector<'a> {
    rel_path: &'a str,
    sites: &'a mut BTreeMap<String, usize>,
}

impl<'ast> Extend<&'ast [Item]> for ModuleBootstrapCollector<'_> {
    fn extend<T: IntoIterator<Item = &'ast [Item]>>(&mut self, iter: T) {
        let initial_traits = BTreeSet::from(["Plugin".to_string()]);
        let mut stack: Vec<(&'ast [Item], BTreeSet<String>)> = iter
            .into_iter()
            .map(|items| (items, initial_traits.clone()))
            .collect();
        while let Some((items, mut plugin_traits)) = stack.pop() {
            for item in items {
                if let Item::Use(item_use) = item
                    && !bool::from(CfgTestCheck::TestOnly(&item_use.attrs))
                {
                    let mut use_stack = vec![&item_use.tree];
                    while let Some(tree) = use_stack.pop() {
                        match tree {
                            UseTree::Path(path) => use_stack.push(&path.tree),
                            UseTree::Group(group) => use_stack.extend(group.items.iter()),
                            UseTree::Rename(rename) if rename.ident == "Plugin" => {
                                plugin_traits.insert(rename.rename.to_string());
                            }
                            UseTree::Rename(_) | UseTree::Name(_) | UseTree::Glob(_) => {}
                        }
                    }
                }
            }
            for item in items {
                match item {
                    Item::Impl(item_impl)
                        if !bool::from(CfgTestCheck::TestOnly(&item_impl.attrs)) =>
                    {
                        let Some((_, trait_path, _)) = &item_impl.trait_ else {
                            continue;
                        };
                        let Some(last_segment) = trait_path.segments.last() else {
                            continue;
                        };
                        if !plugin_traits.contains(&last_segment.ident.to_string()) {
                            continue;
                        }
                        let plugin_name = SyntaxDisplay::Type(&item_impl.self_ty).to_string();
                        for member in &item_impl.items {
                            let ImplItem::Fn(method) = member else {
                                continue;
                            };
                            if bool::from(CfgTestCheck::TestOnly(&method.attrs)) {
                                continue;
                            }
                            let mut visitor = BootstrapGuardVisitor {
                                targets: Vec::new(),
                            };
                            visitor.visit_block(&method.block);
                            for target in visitor.targets {
                                let key = format!("{}|{plugin_name}|{target}", self.rel_path);
                                *self.sites.entry(key).or_insert(0) += 1;
                            }
                        }
                    }
                    Item::Mod(ItemMod {
                        attrs,
                        content: Some((_, nested)),
                        ..
                    }) if !bool::from(CfgTestCheck::TestOnly(attrs)) => {
                        stack.push((nested.as_slice(), plugin_traits.clone()));
                    }
                    _ => {}
                }
            }
        }
    }
}

struct BootstrapGuardVisitor {
    targets: Vec<String>,
}

impl<'ast> Visit<'ast> for BootstrapGuardVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !bool::from(CfgTestCheck::TestOnly(&node.attrs)) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_expr_if(&mut self, expr_if: &'ast ExprIf) {
        if bool::from(CfgTestCheck::TestOnly(&expr_if.attrs)) {
            return;
        }
        let negated = Vec::<String>::from(PluginConditionCheck::Negated(&expr_if.cond));
        let mut then_finder = AddPluginsFinder { found: false };
        if !negated.is_empty() {
            then_finder.visit_block(&expr_if.then_branch);
        }
        if then_finder.found {
            self.targets.extend(negated);
        } else if let Some((_, else_expr)) = &expr_if.else_branch
            && let Expr::Block(else_block) = else_expr.as_ref()
        {
            let mut else_finder = AddPluginsFinder { found: false };
            else_finder.visit_block(&else_block.block);
            if else_finder.found {
                self.targets
                    .extend(Vec::<String>::from(PluginConditionCheck::Positive(
                        &expr_if.cond,
                    )));
            }
        }
        visit::visit_expr_if(self, expr_if);
    }
}

#[derive(Clone, Copy)]
enum PluginConditionCheck<'a> {
    Negated(&'a Expr),
    Positive(&'a Expr),
}

impl From<PluginConditionCheck<'_>> for Vec<String> {
    fn from(check: PluginConditionCheck<'_>) -> Self {
        let mut targets = Vec::new();
        let mut stack = match check {
            PluginConditionCheck::Negated(expr) => vec![(true, expr)],
            PluginConditionCheck::Positive(expr) => vec![(false, expr)],
        };
        while let Some((negated, expr)) = stack.pop() {
            let candidate = match (negated, expr) {
                (_, Expr::Paren(paren)) => {
                    stack.push((negated, &paren.expr));
                    None
                }
                (_, Expr::Group(group)) => {
                    stack.push((negated, &group.expr));
                    None
                }
                (_, Expr::Binary(binary)) if matches!(binary.op, BinOp::And(_) | BinOp::Or(_)) => {
                    stack.push((negated, &binary.right));
                    stack.push((negated, &binary.left));
                    None
                }
                (true, Expr::Unary(unary)) if matches!(unary.op, UnOp::Not(_)) => {
                    Some(unary.expr.as_ref())
                }
                (false, other) => Some(other),
                (true, _) => None,
            };
            let Some(mut inner) = candidate else {
                continue;
            };
            loop {
                match inner {
                    Expr::Paren(paren) => inner = &paren.expr,
                    Expr::Group(group) => inner = &group.expr,
                    _ => break,
                }
            }
            match inner {
                Expr::MethodCall(call) if call.method == "is_plugin_added" => {
                    let target = call
                        .turbofish
                        .as_ref()
                        .map(|tf| SyntaxDisplay::GenericArgs(&tf.args).to_string())
                        .unwrap_or_else(|| "<inferred>".to_string());
                    targets.push(target);
                }
                Expr::Call(call) => {
                    let Expr::Path(func_path) = call.func.as_ref() else {
                        continue;
                    };
                    let Some(last) = func_path.path.segments.last() else {
                        continue;
                    };
                    if last.ident != "is_plugin_added" {
                        continue;
                    }
                    let target = match &last.arguments {
                        PathArguments::AngleBracketed(args) => {
                            SyntaxDisplay::GenericArgs(&args.args).to_string()
                        }
                        _ => "<inferred>".to_string(),
                    };
                    targets.push(target);
                }
                _ => {}
            }
        }
        targets
    }
}

struct AddPluginsFinder {
    found: bool,
}

impl<'ast> Visit<'ast> for AddPluginsFinder {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !bool::from(CfgTestCheck::TestOnly(&node.attrs)) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method == "add_plugins" {
            self.found = true;
            return;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(func_path) = call.func.as_ref()
            && func_path
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "add_plugins")
        {
            self.found = true;
            return;
        }
        visit::visit_expr_call(self, call);
    }
}

#[derive(Clone, Copy)]
enum SyntaxDisplay<'a> {
    Type(&'a Type),
    Path(&'a SynPath),
    GenericArgs(&'a Punctuated<GenericArgument, Token![,]>),
}

impl fmt::Display for SyntaxDisplay<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SyntaxDisplay::Type(ty) => match ty {
                Type::Path(type_path) => write!(f, "{}", SyntaxDisplay::Path(&type_path.path)),
                Type::Reference(reference) => {
                    write!(f, "&")?;
                    if let Some(lifetime) = &reference.lifetime {
                        write!(f, "'{}", lifetime.ident)?;
                    }
                    if reference.mutability.is_some() {
                        write!(f, "mut")?;
                    }
                    write!(f, "{}", SyntaxDisplay::Type(&reference.elem))
                }
                Type::Tuple(tuple) => {
                    write!(f, "(")?;
                    for (index, elem) in tuple.elems.iter().enumerate() {
                        if index > 0 {
                            write!(f, ",")?;
                        }
                        write!(f, "{}", SyntaxDisplay::Type(elem))?;
                    }
                    write!(f, ")")
                }
                Type::Slice(slice) => write!(f, "[{}]", SyntaxDisplay::Type(&slice.elem)),
                Type::Paren(paren) => write!(f, "{}", SyntaxDisplay::Type(&paren.elem)),
                Type::Group(group) => write!(f, "{}", SyntaxDisplay::Type(&group.elem)),
                _ => write!(f, "_"),
            },
            SyntaxDisplay::Path(path) => {
                if path.leading_colon.is_some() {
                    write!(f, "::")?;
                }
                for (index, segment) in path.segments.iter().enumerate() {
                    if index > 0 {
                        write!(f, "::")?;
                    }
                    write!(f, "{}", segment.ident)?;
                    match &segment.arguments {
                        PathArguments::None => {}
                        PathArguments::AngleBracketed(args) => {
                            write!(f, "<{}>", SyntaxDisplay::GenericArgs(&args.args))?;
                        }
                        PathArguments::Parenthesized(args) => {
                            write!(f, "(")?;
                            for (arg_index, input) in args.inputs.iter().enumerate() {
                                if arg_index > 0 {
                                    write!(f, ",")?;
                                }
                                write!(f, "{}", SyntaxDisplay::Type(input))?;
                            }
                            write!(f, ")")?;
                            if let ReturnType::Type(_, ret) = &args.output {
                                write!(f, "->{}", SyntaxDisplay::Type(ret))?;
                            }
                        }
                    }
                }
                Ok(())
            }
            SyntaxDisplay::GenericArgs(args) => {
                for (index, arg) in args.iter().enumerate() {
                    if index > 0 {
                        write!(f, ",")?;
                    }
                    match arg {
                        GenericArgument::Type(ty) => write!(f, "{}", SyntaxDisplay::Type(ty))?,
                        GenericArgument::Lifetime(lifetime) => write!(f, "'{}", lifetime.ident)?,
                        GenericArgument::AssocType(assoc) => {
                            write!(f, "{}={}", assoc.ident, SyntaxDisplay::Type(&assoc.ty))?;
                        }
                        _ => write!(f, "_")?,
                    }
                }
                Ok(())
            }
        }
    }
}
