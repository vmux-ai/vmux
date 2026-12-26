use super::*;
use quote::ToTokens;
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{Attribute, Item, Type};

impl Configuration<'_> {
    pub(super) fn in_scope(&self, production: bool) -> Option<bool> {
        match self.0 {
            syn::Expr::Path(value) if value.path.is_ident("test") => Some(!production),
            syn::Expr::Call(call) => {
                let syn::Expr::Path(function) = call.func.as_ref() else {
                    return None;
                };
                if function.path.is_ident("not") && call.args.len() == 1 {
                    return Self(call.args.first().unwrap())
                        .in_scope(production)
                        .map(|value| !value);
                }
                let all = function.path.is_ident("all");
                if !all && !function.path.is_ident("any") {
                    return None;
                }
                let mut unknown = false;
                for argument in &call.args {
                    match Self(argument).in_scope(production) {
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

    pub(super) fn production(&self) -> bool {
        self.definite() != Some(false)
    }

    pub(super) fn definite(&self) -> Option<bool> {
        match self.0 {
            syn::Expr::Path(value) if value.path.is_ident("test") => Some(false),
            syn::Expr::Call(call) => {
                let syn::Expr::Path(function) = call.func.as_ref() else {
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

    pub(super) fn expression_attributes(expression: &syn::Expr) -> &[Attribute] {
        match expression {
            syn::Expr::Array(value) => &value.attrs,
            syn::Expr::Assign(value) => &value.attrs,
            syn::Expr::Async(value) => &value.attrs,
            syn::Expr::Await(value) => &value.attrs,
            syn::Expr::Binary(value) => &value.attrs,
            syn::Expr::Block(value) => &value.attrs,
            syn::Expr::Break(value) => &value.attrs,
            syn::Expr::Call(value) => &value.attrs,
            syn::Expr::Cast(value) => &value.attrs,
            syn::Expr::Closure(value) => &value.attrs,
            syn::Expr::Const(value) => &value.attrs,
            syn::Expr::Continue(value) => &value.attrs,
            syn::Expr::Field(value) => &value.attrs,
            syn::Expr::ForLoop(value) => &value.attrs,
            syn::Expr::Group(value) => &value.attrs,
            syn::Expr::If(value) => &value.attrs,
            syn::Expr::Index(value) => &value.attrs,
            syn::Expr::Infer(value) => &value.attrs,
            syn::Expr::Let(value) => &value.attrs,
            syn::Expr::Lit(value) => &value.attrs,
            syn::Expr::Loop(value) => &value.attrs,
            syn::Expr::Macro(value) => &value.attrs,
            syn::Expr::Match(value) => &value.attrs,
            syn::Expr::MethodCall(value) => &value.attrs,
            syn::Expr::Paren(value) => &value.attrs,
            syn::Expr::Path(value) => &value.attrs,
            syn::Expr::Range(value) => &value.attrs,
            syn::Expr::RawAddr(value) => &value.attrs,
            syn::Expr::Reference(value) => &value.attrs,
            syn::Expr::Repeat(value) => &value.attrs,
            syn::Expr::Return(value) => &value.attrs,
            syn::Expr::Struct(value) => &value.attrs,
            syn::Expr::Try(value) => &value.attrs,
            syn::Expr::TryBlock(value) => &value.attrs,
            syn::Expr::Tuple(value) => &value.attrs,
            syn::Expr::Unary(value) => &value.attrs,
            syn::Expr::Unsafe(value) => &value.attrs,
            syn::Expr::While(value) => &value.attrs,
            syn::Expr::Yield(value) => &value.attrs,
            _ => &[],
        }
    }

    pub(super) fn test_only(attributes: &[Attribute]) -> bool {
        for attribute in attributes {
            if Self::test_meta(&attribute.meta) {
                return true;
            }
        }
        false
    }

    pub(super) fn test_meta(meta: &syn::Meta) -> bool {
        if meta.path().is_ident("test") {
            return true;
        }
        let syn::Meta::List(list) = meta else {
            return false;
        };
        if list.path.is_ident("cfg") {
            return syn::parse2::<syn::Expr>(list.tokens.clone())
                .is_ok_and(|expression| !Configuration(&expression).production());
        }
        if !list.path.is_ident("cfg_attr") {
            return false;
        }
        let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        let Some(condition) = items.first() else {
            return false;
        };
        let Ok(condition) = syn::parse2::<syn::Expr>(condition.to_token_stream()) else {
            return false;
        };
        if Configuration(&condition).definite() != Some(true) {
            return false;
        }
        for item in items.iter().skip(1) {
            if Self::test_meta(item) {
                return true;
            }
        }
        false
    }

    pub(super) fn arguments(&mut self, arguments: &syn::AngleBracketedGenericArguments) {
        let mut references = References::default();
        for argument in &arguments.args {
            if let syn::GenericArgument::Type(value) = argument {
                references.visit_type(value);
            }
        }
        if let Some(key) = &self.configure_owner {
            let bucket = self.configure_references.entry(key.clone()).or_default();
            for path in references.paths {
                bucket.insert((self.namespace.clone(), path));
            }
            return;
        }
        self.types.extend(references.names);
        for path in references.paths {
            self.references.insert((self.namespace.clone(), path));
        }
    }

    fn is_mut_app_arg(arg: &syn::FnArg) -> bool {
        let syn::FnArg::Typed(arg) = arg else {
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
    fn visit_local(&mut self, local: &'ast syn::Local) {
        if !Self::test_only(&local.attrs) {
            visit::visit_local(self, local);
        }
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if !Self::test_only(&arm.attrs) {
            visit::visit_arm(self, arm);
        }
    }
    fn visit_expr(&mut self, expression: &'ast syn::Expr) {
        if !Self::test_only(Self::expression_attributes(expression)) {
            visit::visit_expr(self, expression);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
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

    fn visit_item_struct(&mut self, value: &'ast syn::ItemStruct) {
        if !self.testing {
            for attr in &value.attrs {
                if attr
                    .path()
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "plugin")
                    && let syn::Meta::List(list) = &attr.meta
                {
                    let parser =
                        syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
                    if let Ok(clauses) = parser.parse2(list.tokens.clone()) {
                        for clause in clauses {
                            let syn::Meta::List(items) = clause else {
                                continue;
                            };
                            if !items.path.get_ident().is_some_and(|ident| {
                                matches!(
                                    ident.to_string().as_str(),
                                    "jobs"
                                        | "messages"
                                        | "resources"
                                        | "types"
                                        | "ui_states"
                                        | "ui_events"
                                )
                            }) {
                                continue;
                            }
                            let type_parser =
                                syn::punctuated::Punctuated::<Type, syn::Token![,]>::parse_terminated;
                            if let Ok(types) = type_parser.parse2(items.tokens) {
                                let mut references = References::default();
                                for ty in &types {
                                    references.visit_type(ty);
                                }
                                let bucket = self
                                    .plugin_attr_references
                                    .entry((self.namespace.clone(), value.ident.to_string()))
                                    .or_default();
                                for path in references.paths {
                                    bucket.insert((self.namespace.clone(), path));
                                }
                            }
                        }
                    }
                }
            }
        }
        visit::visit_item_struct(self, value);
    }

    fn visit_item_impl(&mut self, implementation: &'ast syn::ItemImpl) {
        let previous = self.plugin;
        let previous_owner = self.owner.clone();
        self.plugin = implementation.trait_.as_ref().is_some_and(|(_, path, _)| {
            path.segments.last().is_some_and(|part| {
                matches!(part.ident.to_string().as_str(), "Plugin" | "BevyPlugin")
            })
        });
        self.owner = if self.plugin {
            match implementation.self_ty.as_ref() {
                Type::Path(value) if value.qself.is_none() => Some(References::path(&value.path)),
                _ => None,
            }
        } else {
            None
        };
        let inherent_owner = if !self.plugin && implementation.trait_.is_none() {
            match implementation.self_ty.as_ref() {
                Type::Path(value) if value.qself.is_none() => Some(References::path(&value.path)),
                _ => None,
            }
        } else {
            None
        };
        if let Some(owner_name) = inherent_owner {
            for item in &implementation.items {
                let syn::ImplItem::Fn(function) = item else {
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
        self.owner = previous_owner;
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        let previous_testing = self.testing;
        self.testing |= Self::test_only(&function.attrs);
        let previous = self.registration;
        self.registration = self.plugin && function.sig.ident == "build";
        visit::visit_impl_item_fn(self, function);
        self.registration = previous;
        self.testing = previous_testing;
    }

    fn visit_expr_block(&mut self, block: &'ast syn::ExprBlock) {
        let previous = self.testing;
        self.testing |= Self::test_only(&block.attrs);
        visit::visit_expr_block(self, block);
        self.testing = previous;
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        let previous_function = self
            .function
            .replace(format!("{}::{}", self.namespace, function.sig.ident));
        let previous = self.active;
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
        self.active = self
            .systems
            .contains(&format!("{}::{}", self.namespace, function.sig.ident))
            || function.sig.ident == "main";
        self.active &= !self.testing;
        if self.active {
            let mut references = References::default();
            references.visit_signature(&function.sig);
            self.types.extend(references.names);
            for path in references.paths {
                self.references.insert((self.namespace.clone(), path));
            }
        }
        visit::visit_item_fn(self, function);
        self.function = previous_function;
        self.active = previous;
        self.registration = previous_registration;
        self.configure_owner = previous_configure;
    }

    fn visit_type_path(&mut self, value: &'ast syn::TypePath) {
        if self.active
            && let Some(part) = value.path.segments.last()
            && matches!(
                part.ident.to_string().as_str(),
                "Query"
                    | "Single"
                    | "Populated"
                    | "If"
                    | "Res"
                    | "ResMut"
                    | "NonSend"
                    | "NonSendMut"
                    | "MessageReader"
                    | "PopulatedMessageReader"
                    | "MessageWriter"
                    | "MessageMutator"
                    | "On"
                    | "State"
                    | "NextState"
                    | "PreviousState"
                    | "StateTransitionEvent"
                    | "DespawnOnExit"
                    | "DespawnOnEnter"
                    | "DespawnWhen"
            )
            && let syn::PathArguments::AngleBracketed(arguments) = &part.arguments
        {
            self.arguments(arguments);
        }
        visit::visit_type_path(self, value);
    }

    fn visit_expr_method_call(&mut self, value: &'ast syn::ExprMethodCall) {
        if self.testing {
            return;
        }
        let method = value.method.to_string();
        let registering = self.registration || self.configure_owner.is_some();
        if registering
            && matches!(
                method.as_str(),
                "configure_sets" | "in_set" | "before" | "after" | "run_if" | "distributive_run_if"
            )
        {
            for argument in &value.args {
                let mut references = References::default();
                references.visit_expr(argument);
                for path in references.paths {
                    if let Some(key) = &self.configure_owner {
                        let bucket = self.configure_references.entry(key.clone()).or_default();
                        bucket.insert((self.namespace.clone(), path.clone()));
                        if let Some((owner, _)) = path.rsplit_once("::") {
                            bucket.insert((self.namespace.clone(), owner.to_string()));
                        }
                    } else {
                        self.references
                            .insert((self.namespace.clone(), path.clone()));
                        if let Some((owner, _)) = path.rsplit_once("::") {
                            self.references
                                .insert((self.namespace.clone(), owner.to_string()));
                        }
                    }
                }
            }
        }
        if registering && matches!(method.as_str(), "add_systems" | "add_observer" | "observe") {
            for argument in &value.args {
                let mut references = References::default();
                references.visit_expr(argument);
                for reference in references.paths {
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
                        self.systems.insert(symbol.clone());
                        if let Some(owner) = &self.owner {
                            self.owners
                                .entry((self.namespace.clone(), owner.clone()))
                                .or_default()
                                .insert(symbol);
                        }
                    }
                }
            }
        }
        if (registering || self.active)
            && matches!(
                method.as_str(),
                "spawn"
                    | "insert"
                    | "insert_resource"
                    | "configure_sets"
                    | "insert_state"
                    | "set_state"
            )
        {
            for argument in &value.args {
                let mut references = References::default();
                references.visit_expr(argument);
                if let Some(key) = &self.configure_owner {
                    let bucket = self.configure_references.entry(key.clone()).or_default();
                    for path in references.paths {
                        bucket.insert((self.namespace.clone(), path.clone()));
                        if let Some((owner, _)) = path.rsplit_once("::") {
                            bucket.insert((self.namespace.clone(), owner.to_string()));
                        }
                    }
                } else {
                    self.types.extend(references.names);
                    for path in references.paths {
                        self.references
                            .insert((self.namespace.clone(), path.clone()));
                        if let Some((owner, _)) = path.rsplit_once("::") {
                            self.references
                                .insert((self.namespace.clone(), owner.to_string()));
                        }
                    }
                }
            }
        }
        if (registering || self.active)
            && matches!(
                method.as_str(),
                "init_resource"
                    | "insert_resource"
                    | "init_non_send"
                    | "init_state"
                    | "insert_state"
                    | "add_sub_state"
                    | "add_computed_state"
                    | "add_message"
                    | "get"
                    | "get_mut"
                    | "query"
                    | "query_filtered"
                    | "resource"
                    | "resource_mut"
            )
            && let Some(arguments) = &value.turbofish
        {
            self.arguments(arguments);
        }
        visit::visit_expr_method_call(self, value);
    }

    fn visit_expr_call(&mut self, value: &'ast syn::ExprCall) {
        if !self.testing
            && self.function.is_some()
            && let syn::Expr::Path(function) = value.func.as_ref()
            && function
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "new")
        {
            let mut state = Vec::new();
            for segment in &function.path.segments {
                state.push(segment.ident.unraw().to_string());
                if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
                    let mut references = References::default();
                    for argument in &arguments.args {
                        if let syn::GenericArgument::Type(value) = argument {
                            references.visit_type(value);
                        }
                    }
                    for reference in references.paths {
                        self.states.insert((
                            self.function.as_ref().unwrap().clone(),
                            self.namespace.clone(),
                            state.join("::"),
                            reference,
                        ));
                    }
                }
            }
        }
        visit::visit_expr_call(self, value);
    }
}
