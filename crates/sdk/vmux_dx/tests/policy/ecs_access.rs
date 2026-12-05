use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{Attribute, Item, Type};

impl Registration {
    pub(super) fn binds(pattern: &syn::Pat, name: &str) -> bool {
        match pattern {
            syn::Pat::Ident(value) => {
                value.ident.unraw() == name
                    || value
                        .subpat
                        .as_ref()
                        .is_some_and(|(_, pattern)| Self::binds(pattern, name))
            }
            syn::Pat::Type(value) => Self::binds(&value.pat, name),
            syn::Pat::Reference(value) => Self::binds(&value.pat, name),
            syn::Pat::Paren(value) => Self::binds(&value.pat, name),
            syn::Pat::Tuple(value) => {
                for pattern in &value.elems {
                    if Self::binds(pattern, name) {
                        return true;
                    }
                }
                false
            }
            syn::Pat::TupleStruct(value) => {
                for pattern in &value.elems {
                    if Self::binds(pattern, name) {
                        return true;
                    }
                }
                false
            }
            syn::Pat::Slice(value) => {
                for pattern in &value.elems {
                    if Self::binds(pattern, name) {
                        return true;
                    }
                }
                false
            }
            syn::Pat::Struct(value) => {
                for field in &value.fields {
                    if Self::binds(&field.pat, name) {
                        return true;
                    }
                }
                false
            }
            syn::Pat::Or(value) => {
                for pattern in &value.cases {
                    if Self::binds(pattern, name) {
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn scope(attributes: &[Attribute], production: bool) -> Option<bool> {
        if production && Self::enabled(attributes, true) {
            return Some(true);
        }
        Self::enabled(attributes, false).then_some(false)
    }

    pub(super) fn enabled(attributes: &[Attribute], production: bool) -> bool {
        let mut pending: Vec<_> = attributes
            .iter()
            .map(|attribute| attribute.meta.clone())
            .collect();
        while let Some(meta) = pending.pop() {
            if meta.path().is_ident("test") && production {
                return false;
            }
            let syn::Meta::List(list) = meta else {
                continue;
            };
            if list.path.is_ident("cfg") {
                let Ok(expression) = syn::parse2::<syn::Expr>(list.tokens) else {
                    return false;
                };
                if Configuration(&expression).in_scope(production) == Some(false) {
                    return false;
                }
            } else if list.path.is_ident("cfg_attr") {
                let parser =
                    syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
                let Ok(items) = parser.parse2(list.tokens) else {
                    return false;
                };
                let Some(condition) = items.first() else {
                    return false;
                };
                let Ok(expression) = syn::parse2::<syn::Expr>(condition.to_token_stream()) else {
                    return false;
                };
                match Configuration(&expression).in_scope(production) {
                    Some(false) => {}
                    Some(true) => pending.extend(items.into_iter().skip(1)),
                    None => return false,
                }
            }
        }
        true
    }
}

impl<'a> EcsAccess<'a> {
    pub(super) fn new(inventory: &'a Inventory, entry: &'a Declaration) -> Self {
        Self {
            inventory,
            entry,
            production: entry.production,
            variables: BTreeMap::new(),
            bundles: Vec::new(),
        }
    }

    pub(super) fn parameters(&mut self, signature: &syn::Signature) {
        self.variables.clear();
        for parameter in &signature.inputs {
            let syn::FnArg::Typed(parameter) = parameter else {
                continue;
            };
            let syn::Pat::Ident(name) = parameter.pat.as_ref() else {
                continue;
            };
            self.variables
                .insert(name.ident.unraw().to_string(), *parameter.ty.clone());
        }
    }

    pub(super) fn handle(&self, value: &Type) -> Option<String> {
        match value {
            Type::Reference(value) => self.handle(&value.elem),
            Type::Path(value) if value.qself.is_none() => self.inventory.framework_handle(
                &self.entry.namespace,
                &References::path(&value.path),
                &mut BTreeSet::new(),
            ),
            _ => None,
        }
    }

    pub(super) fn receiver(&self, value: &syn::Expr) -> Option<String> {
        match value {
            syn::Expr::Path(value) if value.path.segments.len() == 1 => self.handle(
                self.variables
                    .get(&value.path.segments[0].ident.unraw().to_string())?,
            ),
            syn::Expr::Reference(value) => self.receiver(&value.expr),
            syn::Expr::Paren(value) => self.receiver(&value.expr),
            syn::Expr::Group(value) => self.receiver(&value.expr),
            syn::Expr::Try(value) => self.receiver(&value.expr),
            syn::Expr::Field(value) => {
                let owner = self.field_owner(&value.base)?;
                let namespace = &owner.namespace;
                let Some(Item::Struct(owner)) = &owner.syntax else {
                    return None;
                };
                for (index, field) in owner.fields.iter().enumerate() {
                    let matches = match &value.member {
                        syn::Member::Named(name) => {
                            field.ident.as_ref().is_some_and(|field| field == name)
                        }
                        syn::Member::Unnamed(value) => index == value.index as usize,
                    };
                    if matches {
                        let value =
                            Bindings::apply(self.inventory, namespace, &BTreeMap::new(), &field.ty);
                        return self.handle(&value);
                    }
                }
                None
            }
            syn::Expr::Call(value) => {
                let syn::Expr::Path(path) = value.func.as_ref() else {
                    return None;
                };
                let mut path = path.path.clone();
                if path.segments.pop()?.value().ident != "new" {
                    return None;
                }
                path.segments.pop_punct();
                let handle = self.inventory.framework_handle(
                    &self.entry.namespace,
                    &References::path(&path),
                    &mut BTreeSet::new(),
                )?;
                (handle == "World" || handle == "App").then_some(handle)
            }
            syn::Expr::MethodCall(value) => {
                let receiver = self.receiver(&value.receiver)?;
                match (receiver.as_str(), value.method.to_string().as_str()) {
                    ("App", "world_mut") => Some("World".into()),
                    ("World", "entity_mut" | "get_entity_mut" | "spawn") => {
                        Some("EntityWorldMut".into())
                    }
                    ("Commands", "entity" | "get_entity" | "spawn") => {
                        Some("EntityCommands".into())
                    }
                    (_, "unwrap" | "expect" | "ok") => Some(receiver),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(super) fn field_owner(&self, value: &syn::Expr) -> Option<&'a Declaration> {
        let syn::Expr::Path(value) = value else {
            return None;
        };
        if value.path.is_ident("self") {
            let name = self.entry.owner.as_deref()?;
            return self
                .inventory
                .resolve(&self.entry.namespace, name, &mut BTreeSet::new());
        }
        let name = value.path.get_ident()?.unraw().to_string();
        let mut value = self.variables.get(&name)?;
        while let Type::Reference(reference) = value {
            value = &reference.elem;
        }
        let Type::Path(value) = value else {
            return None;
        };
        if value.qself.is_some() {
            return None;
        }
        let owner = self.inventory.resolve(
            &self.entry.namespace,
            &References::path(&value.path),
            &mut BTreeSet::new(),
        )?;
        let owner = self.inventory.nominal(owner).unwrap_or(owner);
        if !owner.parameter {
            return None;
        }
        let interface = owner.parameter_path.as_deref()?;
        if self
            .inventory
            .framework_handle(&owner.namespace, interface, &mut BTreeSet::new())
            .as_deref()
            != Some("SystemParam")
        {
            return None;
        }
        Some(owner)
    }

    pub(super) fn bundle_value(&self, value: &syn::Expr) -> Option<Type> {
        match value {
            syn::Expr::Struct(value) => Some(Type::Path(syn::TypePath {
                qself: value.qself.clone(),
                path: value.path.clone(),
            })),
            syn::Expr::Path(value) if value.qself.is_none() => {
                if let Some(value) = self.variables.get(&References::path(&value.path)) {
                    return Some(value.clone());
                }
                Some(Type::Path(syn::TypePath {
                    qself: None,
                    path: value.path.clone(),
                }))
            }
            syn::Expr::Paren(value) => self.bundle_value(&value.expr),
            syn::Expr::Group(value) => self.bundle_value(&value.expr),
            syn::Expr::Tuple(value) => {
                let mut tuple: syn::TypeTuple = syn::parse_quote!(());
                for value in &value.elems {
                    tuple.elems.push(self.bundle_value(value)?);
                }
                Some(Type::Tuple(tuple))
            }
            syn::Expr::Call(value) => {
                let syn::Expr::Path(value) = value.func.as_ref() else {
                    return None;
                };
                let mut path = value.path.clone();
                if self
                    .inventory
                    .framework_handle(
                        &self.entry.namespace,
                        &References::path(&path),
                        &mut BTreeSet::new(),
                    )
                    .as_deref()
                    == Some("ChildOf")
                {
                    return Some(Type::Path(syn::TypePath {
                        qself: value.qself.clone(),
                        path,
                    }));
                }
                if self
                    .inventory
                    .resolve(
                        &self.entry.namespace,
                        &References::path(&path),
                        &mut BTreeSet::new(),
                    )
                    .is_some()
                {
                    return Some(Type::Path(syn::TypePath {
                        qself: value.qself.clone(),
                        path,
                    }));
                }
                let method = path.segments.pop()?.value().ident.unraw().to_string();
                path.segments.pop_punct();
                let owner = self.inventory.resolve(
                    &self.entry.namespace,
                    &References::path(&path),
                    &mut BTreeSet::new(),
                )?;
                if !self.constructor(owner, &method) {
                    return None;
                }
                Some(Type::Path(syn::TypePath {
                    qself: value.qself.clone(),
                    path,
                }))
            }
            _ => None,
        }
    }

    pub(super) fn constructor(&self, owner: &Declaration, method: &str) -> bool {
        let owner = self.inventory.nominal(owner).unwrap_or(owner);
        self.inventory.has_constructor(&owner.key, method)
    }

    pub(super) fn visit_operation(&mut self, value: &syn::ExprMethodCall) {
        let Some(receiver) = self.receiver(&value.receiver) else {
            return;
        };
        let method = value.method.to_string();
        if matches!(receiver.as_str(), "World" | "Commands") && method == "spawn"
            || matches!(receiver.as_str(), "EntityWorldMut" | "EntityCommands")
                && method == "insert"
        {
            for value in &value.args {
                if let Some(value) = self.bundle_value(value) {
                    self.bundles.push((value, false, self.production));
                }
            }
        }
        if matches!(receiver.as_str(), "EntityWorldMut" | "EntityCommands")
            && matches!(method.as_str(), "take" | "remove")
            && let Some(arguments) = &value.turbofish
        {
            for argument in &arguments.args {
                if let syn::GenericArgument::Type(value) = argument {
                    self.bundles
                        .push((value.clone(), method == "take", self.production));
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for EcsAccess<'_> {
    fn visit_block(&mut self, value: &'ast syn::Block) {
        let variables = self.variables.clone();
        visit::visit_block(self, value);
        self.variables = variables;
    }

    fn visit_expr(&mut self, value: &'ast syn::Expr) {
        let production = self.production;
        let Some(scope) = Registration::scope(Usage::expression_attributes(value), production)
        else {
            return;
        };
        self.production = scope;
        visit::visit_expr(self, value);
        self.production = production;
    }

    fn visit_local(&mut self, value: &'ast syn::Local) {
        let production = self.production;
        let Some(scope) = Registration::scope(&value.attrs, production) else {
            return;
        };
        self.production = scope;
        visit::visit_local(self, value);
        self.production = production;
        let (key, annotation) = match &value.pat {
            syn::Pat::Ident(name) => (name.ident.unraw().to_string(), None),
            syn::Pat::Type(value) => {
                let syn::Pat::Ident(name) = value.pat.as_ref() else {
                    return;
                };
                (name.ident.unraw().to_string(), Some(*value.ty.clone()))
            }
            _ => return,
        };
        let bundle = annotation.or_else(|| {
            value
                .init
                .as_ref()
                .and_then(|value| self.bundle_value(&value.expr))
        });
        let handle = value
            .init
            .as_ref()
            .and_then(|value| self.receiver(&value.expr));
        self.variables.remove(&key);
        if let Some(value) = bundle {
            self.variables.insert(key.clone(), value);
        }
        if let Some(handle) = handle {
            let value = match handle.as_str() {
                "World" => syn::parse_quote!(bevy_ecs::world::World),
                "App" => syn::parse_quote!(bevy_app::App),
                "EntityWorldMut" => syn::parse_quote!(bevy_ecs::world::EntityWorldMut),
                "EntityCommands" => syn::parse_quote!(bevy_ecs::system::EntityCommands),
                _ => return,
            };
            self.variables.insert(key, value);
        }
    }

    fn visit_arm(&mut self, value: &'ast syn::Arm) {
        let production = self.production;
        let Some(scope) = Registration::scope(&value.attrs, production) else {
            return;
        };
        self.production = scope;
        visit::visit_arm(self, value);
        self.production = production;
    }

    fn visit_expr_assign(&mut self, value: &'ast syn::ExprAssign) {
        if let syn::Expr::Path(path) = value.left.as_ref() {
            self.variables.remove(&References::path(&path.path));
        }
        visit::visit_expr_assign(self, value);
    }

    fn visit_expr_method_call(&mut self, value: &'ast syn::ExprMethodCall) {
        self.visit_operation(value);
        visit::visit_expr_method_call(self, value);
    }

    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
    fn visit_expr_async(&mut self, _: &'ast syn::ExprAsync) {}

    fn visit_expr_if(&mut self, value: &'ast syn::ExprIf) {
        if let syn::Expr::Lit(literal) = value.cond.as_ref()
            && let syn::Lit::Bool(literal) = &literal.lit
        {
            if literal.value {
                self.visit_block(&value.then_branch);
            } else if let Some((_, branch)) = &value.else_branch {
                self.visit_expr(branch);
            }
            return;
        }
        visit::visit_expr_if(self, value);
    }
}
