use super::*;
use quote::ToTokens;
use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{Attribute, Item, Type};

impl BodyShape {
    pub(super) fn items(key: &str, item: Option<&Item>) -> Vec<Self> {
        let mut bodies = Vec::new();
        match item {
            Some(Item::Fn(value)) => bodies.push(Self::of(
                key.to_string(),
                value.sig.ident.to_string(),
                &value,
                &value.block,
                &value.attrs,
            )),
            Some(Item::Impl(value)) => {
                for item in &value.items {
                    let syn::ImplItem::Fn(method) = item else {
                        continue;
                    };
                    let mut body_key = format!("{key}::{}", method.sig.ident);
                    let mut ordinal = 2;
                    while bodies.iter().any(|body| body.key == body_key) {
                        body_key = format!("{key}::{}#{ordinal}", method.sig.ident);
                        ordinal += 1;
                    }
                    bodies.push(Self::of(
                        body_key,
                        method.sig.ident.to_string(),
                        method,
                        &method.block,
                        &method.attrs,
                    ));
                }
            }
            Some(Item::Trait(value)) => {
                for item in &value.items {
                    let syn::TraitItem::Fn(method) = item else {
                        continue;
                    };
                    let Some(block) = &method.default else {
                        continue;
                    };
                    let mut body_key = format!("{key}::{}", method.sig.ident);
                    let mut ordinal = 2;
                    while bodies.iter().any(|body| body.key == body_key) {
                        body_key = format!("{key}::{}#{ordinal}", method.sig.ident);
                        ordinal += 1;
                    }
                    bodies.push(Self::of(
                        body_key,
                        method.sig.ident.to_string(),
                        method,
                        block,
                        &method.attrs,
                    ));
                }
            }
            _ => {}
        }
        bodies
    }

    pub(super) fn registration(block: &syn::Block, argument: &str) -> bool {
        let mut footprint = Footprint::default();
        footprint.visit_block(block);
        !footprint.closure
            && block.stmts.iter().all(|statement| match statement {
                syn::Stmt::Expr(expression, _) => {
                    Self::installation(expression, argument)
                        || Self::is_io_task_pool_init(expression)
                        || Self::is_plugin_added_assert_expr(expression, argument)
                }
                syn::Stmt::Macro(mac) => Self::is_plugin_added_assert(&mac.mac, argument),
                syn::Stmt::Local(local) => local.init.as_ref().is_some_and(|init| {
                    init.diverge.is_none() && Self::is_system_set_of_call(&init.expr)
                }),
                _ => false,
            })
    }

    pub(super) fn is_plugin_added_assert_expr(expression: &syn::Expr, argument: &str) -> bool {
        matches!(expression, syn::Expr::Macro(mac) if Self::is_plugin_added_assert(&mac.mac, argument))
    }

    pub(super) fn is_plugin_added_assert(mac: &syn::Macro, argument: &str) -> bool {
        if !mac.path.is_ident("assert") {
            return false;
        }
        let Ok(args) = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated
            .parse2(mac.tokens.clone())
        else {
            return false;
        };
        let Some(first) = args.first() else {
            return false;
        };
        Self::condition(first, argument)
            && args.iter().skip(1).all(|arg| {
                matches!(
                    arg,
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(_),
                        ..
                    })
                )
            })
    }

    pub(super) fn is_unique_bool(name: &str, block: &syn::Block) -> bool {
        if name != "is_unique" || block.stmts.len() != 1 {
            return false;
        }
        matches!(
            &block.stmts[0],
            syn::Stmt::Expr(
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Bool(_),
                    ..
                }),
                None
            )
        )
    }

    pub(super) fn block_has_message_registration(block: &syn::Block) -> bool {
        struct HasMessage(bool);
        impl<'ast> Visit<'ast> for HasMessage {
            fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
                if matches!(
                    call.method.to_string().as_str(),
                    "add_message"
                        | "add_event"
                        | "init_state"
                        | "insert_state"
                        | "add_sub_state"
                        | "add_computed_state"
                        | "add_service_message"
                        | "add_agent_message"
                        | "add_agent_request"
                        | "add_tool_query"
                        | "add_tool_command"
                        | "register_type"
                        | "register_types"
                        | "register_stored"
                        | "register_required_components"
                        | "configure_sets"
                ) {
                    self.0 = true;
                }
                visit::visit_expr_method_call(self, call);
            }
        }
        let mut finder = HasMessage(false);
        finder.visit_block(block);
        finder.0
    }

    pub(super) fn is_system_set_of_call(expression: &syn::Expr) -> bool {
        matches!(
            expression,
            syn::Expr::Call(call)
                if call.args.is_empty()
                    && matches!(
                        call.func.as_ref(),
                        syn::Expr::Path(path)
                            if path.qself.is_none()
                                && path.path.segments.len() >= 2
                                && path.path.segments.last().is_some_and(|s| s.ident == "of")
                    )
        )
    }

    pub(super) fn is_io_task_pool_init(expression: &syn::Expr) -> bool {
        matches!(
            expression,
            syn::Expr::Call(call)
                if call.args.len() == 1
                    && matches!(
                        call.func.as_ref(),
                        syn::Expr::Path(path)
                            if path.qself.is_none()
                                && path.path.segments.len() >= 2
                                && path.path.segments.last().is_some_and(|s| s.ident == "get_or_init")
                                && path.path.segments[path.path.segments.len() - 2].ident == "IoTaskPool"
                    )
        )
    }

    pub(super) fn installation(expression: &syn::Expr, argument: &str) -> bool {
        match expression {
            syn::Expr::Block(value) => Self::registration(&value.block, argument),
            syn::Expr::If(value) => {
                Self::condition(&value.cond, argument)
                    && Self::registration(&value.then_branch, argument)
                    && value
                        .else_branch
                        .as_ref()
                        .is_none_or(|(_, branch)| Self::installation(branch, argument))
            }
            syn::Expr::MethodCall(value) => {
                let method = value.method.to_string();
                let zero_arg_ext = matches!(
                    method.as_str(),
                    "register_stored"
                        | "track_store"
                        | "add_agent_request"
                        | "add_agent_message"
                        | "add_service_message"
                        | "add_tool_query"
                        | "add_tool_command"
                        | "register_types"
                );
                if zero_arg_ext && !value.args.is_empty() {
                    return false;
                }
                if !zero_arg_ext
                    && !matches!(
                        method.as_str(),
                        "add_plugins"
                            | "add_systems"
                            | "add_observer"
                            | "add_message"
                            | "add_event"
                            | "add_schedule"
                            | "init_schedule"
                            | "configure_schedules"
                            | "init_resource"
                            | "init_non_send"
                            | "insert_non_send"
                            | "insert_resource"
                            | "init_state"
                            | "insert_state"
                            | "add_sub_state"
                            | "add_computed_state"
                            | "register_type"
                            | "configure_sets"
                            | "register_required_components"
                            | "set_runner"
                    )
                {
                    return false;
                }
                value.args.iter().all(Self::installation_argument)
                    && match value.receiver.as_ref() {
                        syn::Expr::Path(path) => path.path.is_ident(argument),
                        other => Self::installation(other, argument),
                    }
            }
            _ => false,
        }
    }

    pub(super) fn installation_argument(expression: &syn::Expr) -> bool {
        match expression {
            syn::Expr::Path(_) | syn::Expr::Lit(_) => true,
            syn::Expr::Reference(value) => Self::installation_argument(&value.expr),
            syn::Expr::Field(value) => Self::installation_argument(&value.base),
            syn::Expr::Paren(value) => Self::installation_argument(&value.expr),
            syn::Expr::Group(value) => Self::installation_argument(&value.expr),
            syn::Expr::Tuple(value) => value.elems.iter().all(Self::installation_argument),
            syn::Expr::Array(value) => value.elems.iter().all(Self::installation_argument),
            syn::Expr::Struct(value) => {
                value
                    .fields
                    .iter()
                    .all(|field| Self::installation_argument(&field.expr))
                    && value
                        .rest
                        .as_ref()
                        .is_none_or(|rest| Self::installation_argument(rest))
            }
            syn::Expr::Call(value) => {
                Self::installation_argument(&value.func)
                    && value.args.iter().all(Self::installation_argument)
            }
            syn::Expr::MethodCall(value) => {
                Self::installation_argument(&value.receiver)
                    && value.args.iter().all(Self::installation_argument)
            }
            _ => false,
        }
    }

    pub(super) fn condition(expression: &syn::Expr, argument: &str) -> bool {
        match expression {
            syn::Expr::Lit(_) | syn::Expr::Path(_) | syn::Expr::Field(_) => true,
            syn::Expr::Unary(value) => Self::condition(&value.expr, argument),
            syn::Expr::Binary(value) => {
                Self::condition(&value.left, argument) && Self::condition(&value.right, argument)
            }
            syn::Expr::Paren(value) => Self::condition(&value.expr, argument),
            syn::Expr::Macro(value) => value.mac.path.is_ident("cfg"),
            syn::Expr::MethodCall(value) => {
                value.method == "is_plugin_added"
                    && matches!(value.receiver.as_ref(), syn::Expr::Path(path) if path.path.is_ident(argument))
            }
            _ => false,
        }
    }

    pub(super) fn app(signature: &syn::Signature) -> Option<String> {
        if !matches!(
            signature.ident.to_string().as_str(),
            "build" | "configure" | "finish"
        ) || signature.inputs.len() != 2
        {
            return None;
        }
        let syn::FnArg::Typed(argument) = signature.inputs.iter().nth(1)? else {
            return None;
        };
        let Type::Reference(reference) = argument.ty.as_ref() else {
            return None;
        };
        let Type::Path(path) = reference.elem.as_ref() else {
            return None;
        };
        if reference.mutability.is_none() || path.qself.is_some() {
            return None;
        }
        Some(References::path(&path.path))
    }

    pub(super) fn of(
        key: String,
        name: String,
        item: &impl ToTokens,
        block: &syn::Block,
        attributes: &[Attribute],
    ) -> Self {
        let mut footprint = Footprint::default();
        footprint.visit_block(block);
        footprint.tokens(block.to_token_stream());
        let tokens = item.to_token_stream();
        let method = syn::parse2::<syn::ImplItemFn>(tokens.clone()).ok();
        let argument = method.as_ref().and_then(|method| {
            method.sig.inputs.iter().find_map(|input| {
                let syn::FnArg::Typed(input) = input else {
                    return None;
                };
                let syn::Pat::Ident(pattern) = input.pat.as_ref() else {
                    return None;
                };
                Some(pattern.ident.to_string())
            })
        });
        let composition = argument.is_some_and(|argument| Self::registration(block, &argument));
        let mut calls = Footprint::default();
        if composition {
            calls.visit_block(block);
        }
        let is_unique_bool = Self::is_unique_bool(&name, block);
        let has_message_registration = composition && Self::block_has_message_registration(block);
        Self {
            key,
            name,
            composition,
            is_unique_bool,
            has_message_registration,
            bootstrap_defaults: (composition && !calls.unsupported).then_some(calls.defaults),
            bootstrap_factories: (composition && !calls.unsupported).then_some(calls.factories),
            bootstrap_app: method.as_ref().and_then(|method| Self::app(&method.sig)),
            identity_constructor: method.as_ref().and_then(Self::identity_constructor),
            returns_self: method.as_ref().is_some_and(|method| {
                matches!(&method.sig.output, syn::ReturnType::Type(_, output)
                    if matches!(output.as_ref(), Type::Path(path)
                        if path.qself.is_none() && path.path.is_ident("Self")))
            }),
            default_markers: method
                .as_ref()
                .filter(|method| method.sig.ident == "default" && method.sig.inputs.is_empty())
                .and_then(|_| Self::default_markers(block)),
            fingerprint: Declaration::fingerprint(&tokens.to_string()),
            lines: footprint.lines.len(),
            production: !Usage::test_only(attributes)
                && !Declarations::metadata(attributes, false)
                    .iter()
                    .any(Declarations::is_test_attribute),
        }
    }

    pub(super) fn identity_constructor(method: &syn::ImplItemFn) -> Option<(String, usize)> {
        if !method.sig.inputs.is_empty() || method.sig.generics.params.is_empty() {
            return None;
        }
        let mut parameters = Vec::with_capacity(method.sig.generics.params.len());
        for param in &method.sig.generics.params {
            let syn::GenericParam::Type(parameter) = param else {
                return None;
            };
            parameters.push(parameter.ident.to_string());
        }
        if !matches!(&method.sig.output, syn::ReturnType::Type(_, output)
            if matches!(output.as_ref(), Type::Path(path) if path.qself.is_none() && path.path.is_ident("Self")))
            || method.block.stmts.len() != 1
        {
            return None;
        }
        let syn::Stmt::Expr(expression, semicolon) = &method.block.stmts[0] else {
            return None;
        };
        let mut expression = expression;
        let mut returned = false;
        loop {
            expression = match expression {
                syn::Expr::Return(value) => {
                    returned = true;
                    value.expr.as_deref()?
                }
                syn::Expr::Paren(value) => &value.expr,
                syn::Expr::Group(value) => &value.expr,
                _ => break,
            };
        }
        if semicolon.is_some() && !returned {
            return None;
        }
        let syn::Expr::Call(constructor) = expression else {
            return None;
        };
        if !matches!(constructor.func.as_ref(), syn::Expr::Path(value)
            if value.qself.is_none() && value.path.is_ident("Self"))
            || constructor.args.is_empty()
        {
            return None;
        }
        if constructor.args.len() == 1 {
            let (path, ty) = Self::type_id_call(&constructor.args[0])?;
            let matches_parameters = match (ty, parameters.as_slice()) {
                (Type::Path(value), [parameter]) => {
                    value.qself.is_none() && value.path.is_ident(parameter)
                }
                (Type::Tuple(tuple), params)
                    if params.len() >= 2 && tuple.elems.len() == params.len() =>
                {
                    tuple.elems.iter().zip(params).all(|(elem, parameter)| {
                        matches!(
                            elem,
                            Type::Path(value) if value.qself.is_none() && value.path.is_ident(parameter)
                        )
                    })
                }
                _ => false,
            };
            return matches_parameters.then_some((path, parameters.len()));
        }
        if constructor.args.len() != parameters.len() {
            return None;
        }
        let mut expected_path = None;
        for (arg, parameter) in constructor.args.iter().zip(&parameters) {
            let (path, ty) = Self::type_id_call(arg)?;
            if !matches!(ty, Type::Path(value) if value.qself.is_none() && value.path.is_ident(parameter))
            {
                return None;
            }
            if let Some(prev) = &expected_path {
                if *prev != path {
                    return None;
                }
            } else {
                expected_path = Some(path);
            }
        }
        expected_path.map(|path| (path, parameters.len()))
    }

    pub(super) fn type_id_call(arg: &syn::Expr) -> Option<(String, &Type)> {
        let syn::Expr::Call(identity) = arg else {
            return None;
        };
        let syn::Expr::Path(value) = identity.func.as_ref() else {
            return None;
        };
        if value.qself.is_some() || !identity.args.is_empty() || value.path.segments.len() < 2 {
            return None;
        }
        let method = value.path.segments.last()?;
        let syn::PathArguments::AngleBracketed(arguments) = &method.arguments else {
            return None;
        };
        if method.ident != "of" || arguments.args.len() != 1 {
            return None;
        }
        let syn::GenericArgument::Type(ty) = &arguments.args[0] else {
            return None;
        };
        let mut path = value.path.clone();
        path.segments.pop();
        if path
            .segments
            .iter()
            .any(|segment| !matches!(segment.arguments, syn::PathArguments::None))
        {
            return None;
        }
        Some((References::path(&path), ty))
    }

    pub(super) fn default_markers(block: &syn::Block) -> Option<Vec<String>> {
        if block.stmts.len() != 1 {
            return None;
        }
        let syn::Stmt::Expr(expression, None) = &block.stmts[0] else {
            return None;
        };
        let mut markers = Vec::new();
        match expression {
            syn::Expr::Path(value) if value.qself.is_none() && value.path.is_ident("Self") => {}
            syn::Expr::Call(value) if matches!(value.func.as_ref(), syn::Expr::Path(path) if path.qself.is_none() && path.path.is_ident("Self")) => {
                for argument in &value.args {
                    let syn::Expr::Path(value) = argument else {
                        return None;
                    };
                    if value.qself.is_some() {
                        return None;
                    }
                    markers.push(References::path(&value.path));
                }
            }
            syn::Expr::Struct(value)
                if value.qself.is_none() && value.path.is_ident("Self") && value.rest.is_none() =>
            {
                for field in &value.fields {
                    let syn::Expr::Path(value) = &field.expr else {
                        return None;
                    };
                    if value.qself.is_some() {
                        return None;
                    }
                    markers.push(References::path(&value.path));
                }
            }
            _ => return None,
        }
        Some(markers)
    }
}
