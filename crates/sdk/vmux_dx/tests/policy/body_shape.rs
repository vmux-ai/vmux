use proc_macro2::{Span, TokenStream, TokenTree};
use quote::ToTokens;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Block, Expr, ExprClosure, FnArg, ImplItem, ImplItemFn, Item, Lit, Local, Macro,
    Pat, Stmt, Token, TraitItem,
};

use super::{BodyShape, Declaration, Declarations, Footprint, Usage};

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
                    let ImplItem::Fn(method) = item else {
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
                    let TraitItem::Fn(method) = item else {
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

    fn registration(block: &Block, argument: &str) -> bool {
        let mut footprint = Footprint::default();
        footprint.visit_block(block);
        !footprint.closure
            && block.stmts.iter().all(|statement| match statement {
                Stmt::Expr(expression, _) => {
                    Self::installation(expression, argument)
                        || Self::is_io_task_pool_init(expression)
                        || Self::is_plugin_added_assert_expr(expression, argument)
                }
                Stmt::Macro(mac) => Self::is_plugin_added_assert(&mac.mac, argument),
                Stmt::Local(local) => local.init.as_ref().is_some_and(|init| {
                    init.diverge.is_none() && Self::is_system_set_of_call(&init.expr)
                }),
                _ => false,
            })
    }

    fn is_plugin_added_assert_expr(expression: &Expr, argument: &str) -> bool {
        matches!(expression, Expr::Macro(mac) if Self::is_plugin_added_assert(&mac.mac, argument))
    }

    fn is_plugin_added_assert(mac: &Macro, argument: &str) -> bool {
        if !mac.path.is_ident("assert") {
            return false;
        }
        let Ok(args) = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(mac.tokens.clone())
        else {
            return false;
        };
        let Some(first) = args.first() else {
            return false;
        };
        Self::condition(first, argument)
            && args
                .iter()
                .skip(1)
                .all(|arg| matches!(arg, Expr::Lit(lit) if matches!(lit.lit, Lit::Str(_))))
    }

    fn is_system_set_of_call(expression: &Expr) -> bool {
        matches!(
            expression,
            Expr::Call(call)
                if call.args.is_empty()
                    && matches!(
                        call.func.as_ref(),
                        Expr::Path(path)
                            if path.qself.is_none()
                                && path.path.segments.len() >= 2
                                && path.path.segments.last().is_some_and(|s| s.ident == "of")
                    )
        )
    }

    fn is_io_task_pool_init(expression: &Expr) -> bool {
        matches!(
            expression,
            Expr::Call(call)
                if call.args.len() == 1
                    && matches!(
                        call.func.as_ref(),
                        Expr::Path(path)
                            if path.qself.is_none()
                                && path.path.segments.len() >= 2
                                && path.path.segments.last().is_some_and(|s| s.ident == "get_or_init")
                                && path.path.segments[path.path.segments.len() - 2].ident == "IoTaskPool"
                    )
        )
    }

    fn installation(expression: &Expr, argument: &str) -> bool {
        match expression {
            Expr::Block(value) => Self::registration(&value.block, argument),
            Expr::If(value) => {
                Self::condition(&value.cond, argument)
                    && Self::registration(&value.then_branch, argument)
                    && value
                        .else_branch
                        .as_ref()
                        .is_none_or(|(_, branch)| Self::installation(branch, argument))
            }
            Expr::MethodCall(value) => {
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
                        Expr::Path(path) => path.path.is_ident(argument),
                        other => Self::installation(other, argument),
                    }
            }
            _ => false,
        }
    }

    fn installation_argument(expression: &Expr) -> bool {
        match expression {
            Expr::Path(_) | Expr::Lit(_) => true,
            Expr::Reference(value) => Self::installation_argument(&value.expr),
            Expr::Field(value) => Self::installation_argument(&value.base),
            Expr::Paren(value) => Self::installation_argument(&value.expr),
            Expr::Group(value) => Self::installation_argument(&value.expr),
            Expr::Tuple(value) => value.elems.iter().all(Self::installation_argument),
            Expr::Array(value) => value.elems.iter().all(Self::installation_argument),
            Expr::Struct(value) => {
                value
                    .fields
                    .iter()
                    .all(|field| Self::installation_argument(&field.expr))
                    && value
                        .rest
                        .as_ref()
                        .is_none_or(|rest| Self::installation_argument(rest))
            }
            Expr::Call(value) => {
                Self::installation_argument(&value.func)
                    && value.args.iter().all(Self::installation_argument)
            }
            Expr::MethodCall(value) => {
                Self::installation_argument(&value.receiver)
                    && value.args.iter().all(Self::installation_argument)
            }
            _ => false,
        }
    }

    fn condition(expression: &Expr, argument: &str) -> bool {
        match expression {
            Expr::Lit(_) | Expr::Path(_) | Expr::Field(_) => true,
            Expr::Unary(value) => Self::condition(&value.expr, argument),
            Expr::Binary(value) => {
                Self::condition(&value.left, argument) && Self::condition(&value.right, argument)
            }
            Expr::Paren(value) => Self::condition(&value.expr, argument),
            Expr::Macro(value) => value.mac.path.is_ident("cfg"),
            Expr::MethodCall(value) => {
                value.method == "is_plugin_added"
                    && matches!(value.receiver.as_ref(), Expr::Path(path) if path.path.is_ident(argument))
            }
            _ => false,
        }
    }

    fn of(
        key: String,
        name: String,
        item: &impl ToTokens,
        block: &Block,
        attributes: &[Attribute],
    ) -> Self {
        let mut footprint = Footprint::default();
        footprint.visit_block(block);
        footprint.tokens(block.to_token_stream());
        let tokens = item.to_token_stream();
        let method = syn::parse2::<ImplItemFn>(tokens.clone()).ok();
        let argument = method.as_ref().and_then(|method| {
            method.sig.inputs.iter().find_map(|input| {
                let FnArg::Typed(input) = input else {
                    return None;
                };
                let Pat::Ident(pattern) = input.pat.as_ref() else {
                    return None;
                };
                Some(pattern.ident.to_string())
            })
        });
        let composition = argument.is_some_and(|argument| Self::registration(block, &argument));
        Self {
            key,
            name,
            composition,
            fingerprint: Declaration::fingerprint(&tokens.to_string()),
            lines: footprint.lines.len(),
            production: !Usage::test_only(attributes)
                && !Declarations::metadata(attributes, false)
                    .iter()
                    .any(Declarations::is_test_attribute),
        }
    }
}

impl Footprint {
    fn tokens(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Group(group) => {
                    if self.excluded(group.span()) {
                        continue;
                    }
                    self.record(group.span_open());
                    self.record(group.span_close());
                    self.tokens(group.stream());
                }
                other => self.record(other.span()),
            }
        }
    }

    fn excluded(&self, span: Span) -> bool {
        let start = span.start();
        let end = span.end();
        self.test_spans.iter().any(|(first, last)| {
            (start.line, start.column) >= *first && (end.line, end.column) <= *last
        })
    }

    fn record(&mut self, span: Span) {
        if !self.excluded(span) {
            self.lines.extend(span.start().line..=span.end().line);
        }
    }

    fn ignore(&mut self, value: &impl Spanned) {
        let span = value.span();
        let start = span.start();
        let end = span.end();
        self.test_spans
            .push(((start.line, start.column), (end.line, end.column)));
    }
}

impl<'ast> Visit<'ast> for Footprint {
    fn visit_expr_closure(&mut self, value: &'ast ExprClosure) {
        self.closure = true;
        visit::visit_expr_closure(self, value);
    }

    fn visit_item(&mut self, value: &'ast Item) {
        if Usage::test_only(Usage::item_attributes(value)) {
            self.ignore(value);
            return;
        }
        visit::visit_item(self, value);
    }

    fn visit_expr(&mut self, value: &'ast Expr) {
        if Usage::test_only(Usage::expression_attributes(value)) {
            self.ignore(value);
            return;
        }
        visit::visit_expr(self, value);
    }

    fn visit_local(&mut self, value: &'ast Local) {
        if Usage::test_only(&value.attrs) {
            self.ignore(value);
            return;
        }
        visit::visit_local(self, value);
    }

    fn visit_arm(&mut self, value: &'ast Arm) {
        if Usage::test_only(&value.attrs) {
            self.ignore(value);
            return;
        }
        visit::visit_arm(self, value);
    }
}
