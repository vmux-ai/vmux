use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    BinOp, Block, Expr, ExprCall, ExprIf, ExprMethodCall, File, GenericArgument, ImplItem, Item,
    ItemImpl, ItemMod, Path as SynPath, PathArguments, ReturnType, Token, Type, UnOp, UseTree,
};

use crate::Result;

use super::spec::{LayerKind, LayerSpec, PathScope, RuleSpec};
use super::syntax::CfgTestCheck;
use super::walk::WorkspaceWalker;

pub struct PluginBootstrapScanner<'a> {
    root: &'a Path,
    scope: PathScope,
}

impl<'a> PluginBootstrapScanner<'a> {
    pub fn new(
        root: &'a Path,
        layers: &'a LayerSpec,
        target_layers: &'a [LayerKind],
    ) -> Result<Self> {
        let scope = PathScope::new(layers, &[], target_layers, &[])?;
        Ok(Self { root, scope })
    }

    pub fn from_rule(root: &'a Path, layers: &'a LayerSpec, rule: &'a RuleSpec) -> Result<Self> {
        let scope = PathScope::new(layers, &rule.crate_globs, &rule.layers, &rule.exclude_globs)?;
        Ok(Self { root, scope })
    }

    pub fn scan(&self) -> BTreeMap<String, usize> {
        let files = WorkspaceWalker::new(self.root).collect_production_sources(self.root, true);
        let mut sites = BTreeMap::new();
        for path in files {
            let rel_str = WorkspaceWalker::new(self.root).rel_path(&path);
            if !self.scope.matches(&rel_str) {
                continue;
            }
            let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            else {
                continue;
            };
            for (key, count) in self.scan_source(&rel_str, &source) {
                *sites.entry(key).or_insert(0) += count;
            }
        }
        sites
    }

    pub fn scan_source(&self, rel_path: &str, source: &str) -> BTreeMap<String, usize> {
        let Ok(file) = syn::parse_file(source) else {
            return BTreeMap::new();
        };
        let mut sites = BTreeMap::new();
        let mut collector = ModuleBootstrapCollector {
            rel_path,
            sites: &mut sites,
        };
        let mut traits = BTreeSet::from(["Plugin".to_string()]);
        collector.visit_file(&file, &mut traits);
        sites
    }
}

struct ModuleBootstrapCollector<'a> {
    rel_path: &'a str,
    sites: &'a mut BTreeMap<String, usize>,
}

impl ModuleBootstrapCollector<'_> {
    fn visit_file(&mut self, file: &File, plugin_traits: &mut BTreeSet<String>) {
        self.visit_items(&file.items, plugin_traits);
    }

    fn visit_items(&mut self, items: &[Item], parent_traits: &BTreeSet<String>) {
        let mut plugin_traits = parent_traits.clone();
        for item in items {
            if let Item::Use(item_use) = item
                && !CfgTestCheck(&item_use.attrs).is_test_only()
            {
                Self::collect_aliases(&item_use.tree, &mut plugin_traits);
            }
        }
        for item in items {
            match item {
                Item::Impl(item_impl) if !CfgTestCheck(&item_impl.attrs).is_test_only() => {
                    self.visit_impl(item_impl, &plugin_traits);
                }
                Item::Mod(ItemMod {
                    attrs,
                    content: Some((_, nested)),
                    ..
                }) if !CfgTestCheck(attrs).is_test_only() => {
                    self.visit_items(nested, &plugin_traits);
                }
                _ => {}
            }
        }
    }

    fn collect_aliases(tree: &UseTree, aliases: &mut BTreeSet<String>) {
        match tree {
            UseTree::Path(path) => Self::collect_aliases(&path.tree, aliases),
            UseTree::Group(group) => {
                for item in &group.items {
                    Self::collect_aliases(item, aliases);
                }
            }
            UseTree::Rename(rename) => {
                if rename.ident == "Plugin" {
                    aliases.insert(rename.rename.to_string());
                }
            }
            UseTree::Name(_) | UseTree::Glob(_) => {}
        }
    }

    fn visit_impl(&mut self, item_impl: &ItemImpl, plugin_traits: &BTreeSet<String>) {
        let Some((_, trait_path, _)) = &item_impl.trait_ else {
            return;
        };
        let Some(last_segment) = trait_path.segments.last() else {
            return;
        };
        if !plugin_traits.contains(&last_segment.ident.to_string()) {
            return;
        }
        let plugin_name = SyntaxFormatter::format_type(&item_impl.self_ty);
        for member in &item_impl.items {
            let ImplItem::Fn(method) = member else {
                continue;
            };
            if CfgTestCheck(&method.attrs).is_test_only() {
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
}

struct BootstrapGuardVisitor {
    targets: Vec<String>,
}

impl<'ast> Visit<'ast> for BootstrapGuardVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !CfgTestCheck(&node.attrs).is_test_only() {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_expr_if(&mut self, expr_if: &'ast ExprIf) {
        if CfgTestCheck(&expr_if.attrs).is_test_only() {
            return;
        }
        let mut negated = Vec::new();
        PluginConditionCheck(&expr_if.cond).collect_negated(&mut negated);
        if !negated.is_empty() && AddPluginsFinder::block_has_add_plugins(&expr_if.then_branch) {
            self.targets.extend(negated);
        } else if let Some((_, else_expr)) = &expr_if.else_branch
            && let Expr::Block(else_block) = else_expr.as_ref()
            && AddPluginsFinder::block_has_add_plugins(&else_block.block)
        {
            let mut positive = Vec::new();
            PluginConditionCheck(&expr_if.cond).collect_positive(&mut positive);
            self.targets.extend(positive);
        }
        visit::visit_expr_if(self, expr_if);
    }
}

struct PluginConditionCheck<'a>(&'a Expr);

impl PluginConditionCheck<'_> {
    fn collect_negated(&self, targets: &mut Vec<String>) {
        match self.0 {
            Expr::Paren(paren) => Self(&paren.expr).collect_negated(targets),
            Expr::Group(group) => Self(&group.expr).collect_negated(targets),
            Expr::Unary(unary) if matches!(unary.op, UnOp::Not(_)) => {
                if let Some(target) = Self(&unary.expr).extract_target() {
                    targets.push(target);
                }
            }
            Expr::Binary(binary) if matches!(binary.op, BinOp::And(_) | BinOp::Or(_)) => {
                Self(&binary.left).collect_negated(targets);
                Self(&binary.right).collect_negated(targets);
            }
            _ => {}
        }
    }

    fn collect_positive(&self, targets: &mut Vec<String>) {
        match self.0 {
            Expr::Paren(paren) => Self(&paren.expr).collect_positive(targets),
            Expr::Group(group) => Self(&group.expr).collect_positive(targets),
            Expr::Binary(binary) if matches!(binary.op, BinOp::And(_) | BinOp::Or(_)) => {
                Self(&binary.left).collect_positive(targets);
                Self(&binary.right).collect_positive(targets);
            }
            _ => {
                if let Some(target) = self.extract_target() {
                    targets.push(target);
                }
            }
        }
    }

    fn extract_target(&self) -> Option<String> {
        match self.0 {
            Expr::Paren(paren) => Self(&paren.expr).extract_target(),
            Expr::Group(group) => Self(&group.expr).extract_target(),
            Expr::MethodCall(call) if call.method == "is_plugin_added" => {
                let target = call
                    .turbofish
                    .as_ref()
                    .map(|tf| SyntaxFormatter::format_generic_args(&tf.args))
                    .unwrap_or_else(|| "<inferred>".to_string());
                Some(target)
            }
            Expr::Call(call) => {
                let Expr::Path(func_path) = call.func.as_ref() else {
                    return None;
                };
                let last = func_path.path.segments.last()?;
                if last.ident != "is_plugin_added" {
                    return None;
                }
                let target = match &last.arguments {
                    PathArguments::AngleBracketed(args) => {
                        SyntaxFormatter::format_generic_args(&args.args)
                    }
                    _ => "<inferred>".to_string(),
                };
                Some(target)
            }
            _ => None,
        }
    }
}

struct AddPluginsFinder {
    found: bool,
}

impl AddPluginsFinder {
    fn block_has_add_plugins(block: &Block) -> bool {
        let mut finder = Self { found: false };
        finder.visit_block(block);
        finder.found
    }
}

impl<'ast> Visit<'ast> for AddPluginsFinder {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !CfgTestCheck(&node.attrs).is_test_only() {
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

struct SyntaxFormatter<'a> {
    out: &'a mut String,
}

impl SyntaxFormatter<'_> {
    fn format_type(ty: &Type) -> String {
        let mut out = String::new();
        SyntaxFormatter { out: &mut out }.push_type(ty);
        out
    }

    fn format_generic_args(args: &Punctuated<GenericArgument, Token![,]>) -> String {
        let mut out = String::new();
        SyntaxFormatter { out: &mut out }.push_generic_args(args);
        out
    }

    fn push_type(&mut self, ty: &Type) {
        match ty {
            Type::Path(type_path) => self.push_path(&type_path.path),
            Type::Reference(reference) => {
                self.out.push('&');
                if let Some(lifetime) = &reference.lifetime {
                    self.out.push('\'');
                    self.out.push_str(&lifetime.ident.to_string());
                }
                if reference.mutability.is_some() {
                    self.out.push_str("mut");
                }
                self.push_type(&reference.elem);
            }
            Type::Tuple(tuple) => {
                self.out.push('(');
                for (index, elem) in tuple.elems.iter().enumerate() {
                    if index > 0 {
                        self.out.push(',');
                    }
                    self.push_type(elem);
                }
                self.out.push(')');
            }
            Type::Slice(slice) => {
                self.out.push('[');
                self.push_type(&slice.elem);
                self.out.push(']');
            }
            Type::Paren(paren) => self.push_type(&paren.elem),
            Type::Group(group) => self.push_type(&group.elem),
            _ => self.out.push('_'),
        }
    }

    fn push_path(&mut self, path: &SynPath) {
        if path.leading_colon.is_some() {
            self.out.push_str("::");
        }
        for (index, segment) in path.segments.iter().enumerate() {
            if index > 0 {
                self.out.push_str("::");
            }
            self.out.push_str(&segment.ident.to_string());
            match &segment.arguments {
                PathArguments::None => {}
                PathArguments::AngleBracketed(args) => {
                    self.out.push('<');
                    self.push_generic_args(&args.args);
                    self.out.push('>');
                }
                PathArguments::Parenthesized(args) => {
                    self.out.push('(');
                    for (arg_index, input) in args.inputs.iter().enumerate() {
                        if arg_index > 0 {
                            self.out.push(',');
                        }
                        self.push_type(input);
                    }
                    self.out.push(')');
                    if let ReturnType::Type(_, ret) = &args.output {
                        self.out.push_str("->");
                        self.push_type(ret);
                    }
                }
            }
        }
    }

    fn push_generic_args(&mut self, args: &Punctuated<GenericArgument, Token![,]>) {
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                self.out.push(',');
            }
            match arg {
                GenericArgument::Type(ty) => self.push_type(ty),
                GenericArgument::Lifetime(lifetime) => {
                    self.out.push('\'');
                    self.out.push_str(&lifetime.ident.to_string());
                }
                GenericArgument::AssocType(assoc) => {
                    self.out.push_str(&assoc.ident.to_string());
                    self.out.push('=');
                    self.push_type(&assoc.ty);
                }
                _ => self.out.push('_'),
            }
        }
    }
}
