use std::collections::BTreeSet;

use quote::ToTokens;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprBlock, ExprMethodCall, FnArg, ImplItem, ImplItemFn, Item, ItemFn,
    ItemImpl, ItemMod, Local, Meta, Path as SynPath, Token, Type,
};

use super::{Configuration, Usage, format_path};

#[derive(Default)]
struct ExprPaths {
    paths: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for ExprPaths {
    fn visit_path(&mut self, path: &'ast SynPath) {
        let mut parts = Vec::with_capacity(path.segments.len());
        for part in &path.segments {
            parts.push(part.ident.to_string());
        }
        self.paths.insert(parts.join("::"));
        visit::visit_path(self, path);
    }
}

impl Configuration<'_> {
    pub(super) fn production(&self) -> bool {
        self.definite() != Some(false)
    }

    pub(super) fn definite(&self) -> Option<bool> {
        match self.0 {
            Expr::Path(value) if value.path.is_ident("test") => Some(false),
            Expr::Call(call) => {
                let Expr::Path(function) = call.func.as_ref() else {
                    return None;
                };
                if function.path.is_ident("not") && call.args.len() == 1 {
                    return Self(call.args.first().unwrap())
                        .definite()
                        .map(|value| !value);
                }
                let all = function.path.is_ident("all");
                if !all && !function.path.is_ident("any") {
                    return None;
                }
                let mut unknown = false;
                for argument in &call.args {
                    match Self(argument).definite() {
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
}

impl Usage {
    pub(super) fn item_attributes(item: &Item) -> &[Attribute] {
        match item {
            Item::Const(value) => &value.attrs,
            Item::Enum(value) => &value.attrs,
            Item::ExternCrate(value) => &value.attrs,
            Item::Fn(value) => &value.attrs,
            Item::ForeignMod(value) => &value.attrs,
            Item::Impl(value) => &value.attrs,
            Item::Macro(value) => &value.attrs,
            Item::Mod(value) => &value.attrs,
            Item::Static(value) => &value.attrs,
            Item::Struct(value) => &value.attrs,
            Item::Trait(value) => &value.attrs,
            Item::TraitAlias(value) => &value.attrs,
            Item::Type(value) => &value.attrs,
            Item::Union(value) => &value.attrs,
            Item::Use(value) => &value.attrs,
            _ => &[],
        }
    }

    pub(super) fn expression_attributes(expression: &Expr) -> &[Attribute] {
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

    pub(super) fn test_only(attributes: &[Attribute]) -> bool {
        attributes
            .iter()
            .any(|attribute| Self::test_meta(&attribute.meta))
    }

    fn test_meta(meta: &Meta) -> bool {
        if meta.path().is_ident("test") {
            return true;
        }
        let Meta::List(list) = meta else {
            return false;
        };
        if list.path.is_ident("cfg") {
            return syn::parse2::<Expr>(list.tokens.clone())
                .is_ok_and(|expression| !Configuration(&expression).production());
        }
        if !list.path.is_ident("cfg_attr") {
            return false;
        }
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        let Some(condition) = items.first() else {
            return false;
        };
        let Ok(condition) = syn::parse2::<Expr>(condition.to_token_stream()) else {
            return false;
        };
        if Configuration(&condition).definite() != Some(true) {
            return false;
        }
        items.iter().skip(1).any(Self::test_meta)
    }

    fn is_mut_app_arg(arg: &FnArg) -> bool {
        let FnArg::Typed(arg) = arg else {
            return false;
        };
        let Type::Reference(reference) = arg.ty.as_ref() else {
            return false;
        };
        if reference.mutability.is_none() {
            return false;
        }
        let Type::Path(path) = reference.elem.as_ref() else {
            return false;
        };
        path.path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "App")
    }
}

impl<'ast> Visit<'ast> for Usage {
    fn visit_local(&mut self, local: &'ast Local) {
        if !Self::test_only(&local.attrs) {
            visit::visit_local(self, local);
        }
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if !Self::test_only(&arm.attrs) {
            visit::visit_arm(self, arm);
        }
    }

    fn visit_expr(&mut self, expression: &'ast Expr) {
        if !Self::test_only(Self::expression_attributes(expression)) {
            visit::visit_expr(self, expression);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        let previous = self.namespace.clone();
        self.namespace = format!("{}::{}", self.namespace, module.ident);
        visit::visit_item_mod(self, module);
        self.namespace = previous;
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let previous = self.testing;
        self.testing |= Self::test_only(Self::item_attributes(item));
        visit::visit_item(self, item);
        self.testing = previous;
    }

    fn visit_item_impl(&mut self, implementation: &'ast ItemImpl) {
        let previous = self.plugin;
        self.plugin = implementation.trait_.as_ref().is_some_and(|(_, path, _)| {
            path.segments.last().is_some_and(|part| {
                matches!(part.ident.to_string().as_str(), "Plugin" | "BevyPlugin")
            })
        });
        let inherent_owner = if !self.plugin && implementation.trait_.is_none() {
            match implementation.self_ty.as_ref() {
                Type::Path(value) if value.qself.is_none() => Some(format_path(&value.path)),
                _ => None,
            }
        } else {
            None
        };
        if let Some(owner_name) = inherent_owner {
            for item in &implementation.items {
                let ImplItem::Fn(function) = item else {
                    visit::visit_impl_item(self, item);
                    continue;
                };
                let previous_testing = self.testing;
                self.testing |= Self::test_only(&function.attrs);
                let previous_configure = self.configure_owner.clone();
                if !self.testing
                    && function.sig.ident == "configure"
                    && function.sig.inputs.len() == 2
                    && function
                        .sig
                        .inputs
                        .iter()
                        .nth(1)
                        .is_some_and(Self::is_mut_app_arg)
                {
                    self.configure_owner = Some((self.namespace.clone(), owner_name.clone()));
                }
                visit::visit_impl_item_fn(self, function);
                self.configure_owner = previous_configure;
                self.testing = previous_testing;
            }
        } else {
            visit::visit_item_impl(self, implementation);
        }
        self.plugin = previous;
    }

    fn visit_impl_item_fn(&mut self, function: &'ast ImplItemFn) {
        let previous_testing = self.testing;
        self.testing |= Self::test_only(&function.attrs);
        let previous = self.registration;
        self.registration = self.plugin && function.sig.ident == "build";
        visit::visit_impl_item_fn(self, function);
        self.registration = previous;
        self.testing = previous_testing;
    }

    fn visit_expr_block(&mut self, block: &'ast ExprBlock) {
        let previous = self.testing;
        self.testing |= Self::test_only(&block.attrs);
        visit::visit_expr_block(self, block);
        self.testing = previous;
    }

    fn visit_item_fn(&mut self, function: &'ast ItemFn) {
        let previous_registration = self.registration;
        let previous_configure = self.configure_owner.clone();
        self.registration = !self.testing && function.sig.ident == "main";
        if !self.testing
            && !self.registration
            && function.sig.inputs.len() == 1
            && function
                .sig
                .inputs
                .first()
                .is_some_and(Self::is_mut_app_arg)
        {
            self.configure_owner =
                Some((self.namespace.clone(), format!("fn:{}", function.sig.ident)));
        }
        visit::visit_item_fn(self, function);
        self.registration = previous_registration;
        self.configure_owner = previous_configure;
    }

    fn visit_expr_method_call(&mut self, value: &'ast ExprMethodCall) {
        if self.testing {
            return;
        }
        let method = value.method.to_string();
        let registering = self.registration || self.configure_owner.is_some();
        if registering && matches!(method.as_str(), "add_systems" | "add_observer" | "observe") {
            for argument in &value.args {
                let mut collector = ExprPaths::default();
                collector.visit_expr(argument);
                for reference in collector.paths {
                    let mut namespace = self.namespace.as_str();
                    let mut path = reference.as_str();
                    while let Some(rest) = path.strip_prefix("super::") {
                        namespace = namespace
                            .rsplit_once("::")
                            .map_or(namespace, |(parent, _)| parent);
                        path = rest;
                    }
                    let symbol = if let Some(rest) = path.strip_prefix("crate::") {
                        let root = namespace.split("::").next().unwrap();
                        format!("{root}::{rest}")
                    } else {
                        let path = path.strip_prefix("self::").unwrap_or(path);
                        format!("{namespace}::{path}")
                    };
                    if let Some(key) = &self.configure_owner {
                        self.configure_systems
                            .entry(key.clone())
                            .or_default()
                            .insert(symbol);
                    } else {
                        self.systems.insert(symbol);
                    }
                }
            }
        }
        visit::visit_expr_method_call(self, value);
    }
}
