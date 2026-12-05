use super::*;
use quote::ToTokens;
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{Attribute, Item, Type};

impl<'ast> Visit<'ast> for References<'_> {
    fn visit_type(&mut self, value: &'ast Type) {
        if self.parameter_inventory.is_some()
            && let Type::Reference(reference) = value
        {
            let previous = self.parameter_read;
            self.parameter_read = self.parameter_inside;
            self.visit_type(&reference.elem);
            self.parameter_read = previous;
            return;
        }
        visit::visit_type(self, value);
    }

    fn visit_expr_call(&mut self, expression: &'ast syn::ExprCall) {
        if let syn::Expr::Path(function) = expression.func.as_ref()
            && let Some(last) = function.path.segments.last()
            && matches!(last.ident.to_string().as_str(), "new" | "new_with_props")
            && let Some(syn::Expr::Path(component)) = expression.args.first()
        {
            let mut parts = Vec::new();
            for segment in &function.path.segments {
                parts.push(segment.ident.unraw().to_string());
            }
            parts.pop();
            let component = component
                .path
                .to_token_stream()
                .to_string()
                .replace(' ', "");
            self.dom_mounts.insert((parts.join("::"), component));
        }
        visit::visit_expr_call(self, expression);
    }

    fn visit_attribute(&mut self, attribute: &'ast Attribute) {
        if attribute
            .path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "page")
            && let syn::Meta::List(arguments) = &attribute.meta
        {
            let name = attribute
                .path()
                .to_token_stream()
                .to_string()
                .replace(' ', "");
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            match parser.parse2(arguments.tokens.clone()) {
                Ok(arguments) => {
                    for argument in arguments {
                        let syn::Meta::NameValue(argument) = argument else {
                            continue;
                        };
                        if argument.path.is_ident("states") || argument.path.is_ident("events") {
                            let syn::Expr::Array(inputs) = argument.value else {
                                self.page_input_errors.insert(name.clone());
                                continue;
                            };
                            for input in inputs.elems {
                                match input {
                                    syn::Expr::Path(input) => {
                                        self.page_inputs.insert((
                                            name.clone(),
                                            input
                                                .path
                                                .to_token_stream()
                                                .to_string()
                                                .replace(' ', ""),
                                        ));
                                    }
                                    _ => {
                                        self.page_input_errors.insert(name.clone());
                                    }
                                }
                            }
                        } else if argument.path.is_ident("takes") {
                            match argument.value {
                                syn::Expr::Path(input) => {
                                    self.page_inputs.insert((
                                        name.clone(),
                                        input.path.to_token_stream().to_string().replace(' ', ""),
                                    ));
                                }
                                _ => {
                                    self.page_input_errors.insert(name.clone());
                                }
                            }
                        } else if argument.path.is_ident("component") {
                            match argument.value {
                                syn::Expr::Path(component) => {
                                    self.page_components.insert((
                                        name.clone(),
                                        component
                                            .path
                                            .to_token_stream()
                                            .to_string()
                                            .replace(' ', ""),
                                    ));
                                }
                                _ => {
                                    self.page_input_errors.insert(name.clone());
                                }
                            }
                        }
                    }
                }
                Err(_) => {
                    self.page_input_errors.insert(name);
                }
            }
        }
        if attribute.path().is_ident("story")
            && let syn::Meta::List(arguments) = &attribute.meta
        {
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            if let Ok(arguments) = parser.parse2(arguments.tokens.clone()) {
                for argument in arguments {
                    let syn::Meta::NameValue(argument) = argument else {
                        continue;
                    };
                    if argument.path.is_ident("component")
                        && let syn::Expr::Path(component) = argument.value
                    {
                        self.story_components.insert(Self::path(&component.path));
                    }
                }
            }
        }
        if attribute.path().is_ident("layout")
            && let syn::Meta::List(arguments) = &attribute.meta
            && let Ok(layout) = syn::parse2::<syn::Path>(arguments.tokens.clone())
        {
            self.routable_components.insert(Self::path(&layout));
        }
        visit::visit_attribute(self, attribute);
    }

    fn visit_fn_arg(&mut self, argument: &'ast syn::FnArg) {
        let attributes = match argument {
            syn::FnArg::Receiver(argument) => &argument.attrs,
            syn::FnArg::Typed(argument) => &argument.attrs,
        };
        if self.include_tests || !Usage::test_only(attributes) {
            visit::visit_fn_arg(self, argument);
        }
    }

    fn visit_macro(&mut self, value: &'ast syn::Macro) {
        let interface = value.path.to_token_stream().to_string().replace(' ', "");
        if value
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "collect")
        {
            if let Ok(input) = syn::parse2::<syn::TypePath>(value.tokens.clone()) {
                self.inventory_inputs.insert((
                    interface,
                    input.path.to_token_stream().to_string().replace(' ', ""),
                ));
            }
        } else if value
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "submit")
        {
            let input = match syn::parse2::<syn::Expr>(value.tokens.clone()) {
                Ok(syn::Expr::Call(call)) => match *call.func {
                    syn::Expr::Path(mut constructor) if constructor.path.segments.len() > 1 => {
                        constructor.path.segments.pop();
                        constructor.path.segments.pop_punct();
                        Some(constructor.path)
                    }
                    _ => None,
                },
                Ok(syn::Expr::Struct(value)) => Some(value.path),
                _ => None,
            };
            if let Some(input) = input {
                self.inventory_inputs.insert((
                    interface,
                    input.to_token_stream().to_string().replace(' ', ""),
                ));
            }
        }
        if value.path.is_ident("include_str")
            && let Ok(path) = syn::parse2::<syn::LitStr>(value.tokens.clone())
        {
            self.included_sources.insert(path.value());
        }
        if value.path.is_ident("rsx") {
            self.renderer_tokens(value.tokens.clone());
        } else if value.path.get_ident().is_some_and(|ident| {
            matches!(
                ident.to_string().as_str(),
                "assert"
                    | "assert_eq"
                    | "assert_ne"
                    | "debug_assert"
                    | "debug_assert_eq"
                    | "debug_assert_ne"
            )
        }) && let Ok(args) = Parser::parse2(
            syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
            value.tokens.clone(),
        ) {
            for expr in &args {
                self.visit_expr(expr);
            }
        }
        visit::visit_macro(self, value);
    }

    fn visit_type_path(&mut self, value: &'ast syn::TypePath) {
        if self.parameter_inventory.is_some() {
            self.parameter_type_path(value);
            return;
        }
        self.local |= value
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "Local");
        visit::visit_type_path(self, value);
    }

    fn visit_type_bare_fn(&mut self, value: &'ast syn::TypeBareFn) {
        if self.parameter_inventory.is_some() && self.payload {
            self.dynamic = true;
        }
        visit::visit_type_bare_fn(self, value);
    }

    fn visit_block(&mut self, value: &'ast syn::Block) {
        let app = self.build_app.clone();
        visit::visit_block(self, value);
        if self.scoped_registration {
            self.build_app = app;
        }
    }

    fn visit_expr_assign(&mut self, value: &'ast syn::ExprAssign) {
        visit::visit_expr_assign(self, value);
        if self.scoped_registration
            && self.inside_build
            && let Some((name, _)) = &self.build_app
            && matches!(value.left.as_ref(),syn::Expr::Path(path) if path.path.is_ident(name))
        {
            self.build_app = None;
        }
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if self.scoped_registration {
            let production = self.registration_production;
            let Some(scope) = Registration::scope(&local.attrs, production) else {
                return;
            };
            self.registration_production = scope;
            visit::visit_local(self, local);
            self.registration_production = production;
            if self.inside_build
                && let Some((name, _)) = &self.build_app
                && Registration::binds(&local.pat, name)
                && local
                    .init
                    .as_ref()
                    .is_none_or(|value| !self.app_receiver(&value.expr))
            {
                self.build_app = None;
            }
        } else if self.include_tests || !Usage::test_only(&local.attrs) {
            visit::visit_local(self, local);
        }
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if self.scoped_registration {
            let production = self.registration_production;
            let Some(scope) = Registration::scope(&arm.attrs, production) else {
                return;
            };
            self.registration_production = scope;
            visit::visit_arm(self, arm);
            self.registration_production = production;
        } else if self.include_tests || !Usage::test_only(&arm.attrs) {
            visit::visit_arm(self, arm);
        }
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        let attributes: &[Attribute] = match item {
            syn::ImplItem::Const(value) => &value.attrs,
            syn::ImplItem::Fn(value) => &value.attrs,
            syn::ImplItem::Type(value) => &value.attrs,
            syn::ImplItem::Macro(value) => &value.attrs,
            _ => &[],
        };
        if self.scoped_registration {
            let production = self.registration_production;
            let Some(scope) = Registration::scope(attributes, production) else {
                return;
            };
            self.registration_production = scope;
            visit::visit_impl_item(self, item);
            self.registration_production = production;
        } else if self.include_tests || !Usage::test_only(attributes) {
            visit::visit_impl_item(self, item);
        }
    }
    fn visit_item(&mut self, item: &'ast Item) {
        if self.include_tests || !Usage::test_only(Usage::item_attributes(item)) {
            visit::visit_item(self, item);
        }
    }

    fn visit_expr(&mut self, expression: &'ast syn::Expr) {
        if self.scoped_registration {
            let production = self.registration_production;
            let Some(scope) =
                Registration::scope(Usage::expression_attributes(expression), production)
            else {
                return;
            };
            self.registration_production = scope;
            visit::visit_expr(self, expression);
            self.registration_production = production;
        } else if self.include_tests || !Usage::test_only(Usage::expression_attributes(expression))
        {
            visit::visit_expr(self, expression);
        }
    }

    fn visit_item_impl(&mut self, implementation: &'ast syn::ItemImpl) {
        if self.include_tests || !Usage::test_only(&implementation.attrs) {
            visit::visit_item_impl(self, implementation);
        }
    }

    fn visit_field(&mut self, field: &'ast syn::Field) {
        if self.include_tests || !Usage::test_only(&field.attrs) {
            visit::visit_field(self, field);
        }
    }
    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        if self.include_tests || !Usage::test_only(&function.attrs) {
            let previous = self.inside_build;
            let previous_app = self.build_app.clone();
            self.inside_build = matches!(
                function.sig.ident.to_string().as_str(),
                "build" | "configure"
            );
            self.build_app = None;
            if self.inside_build {
                for argument in &function.sig.inputs {
                    let syn::FnArg::Typed(argument) = argument else {
                        continue;
                    };
                    let syn::Pat::Ident(name) = argument.pat.as_ref() else {
                        continue;
                    };
                    let Type::Reference(reference) = argument.ty.as_ref() else {
                        continue;
                    };
                    let Type::Path(value) = reference.elem.as_ref() else {
                        continue;
                    };
                    if reference.mutability.is_some()
                        && (self.scoped_registration
                            || value
                                .path
                                .segments
                                .last()
                                .is_some_and(|segment| segment.ident == "App"))
                    {
                        self.build_app = Some((
                            name.ident.unraw().to_string(),
                            value
                                .path
                                .segments
                                .iter()
                                .map(|segment| segment.ident.unraw().to_string())
                                .collect::<Vec<_>>()
                                .join("::"),
                        ));
                    }
                }
            }
            visit::visit_impl_item_fn(self, function);
            self.inside_build = previous;
            self.build_app = previous_app;
        }
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        let previous = self.inside_build;
        self.inside_build = false;
        visit::visit_item_fn(self, function);
        self.inside_build = previous;
    }

    fn visit_expr_if(&mut self, expression: &'ast syn::ExprIf) {
        if self.inside_build
            && let syn::Expr::Lit(value) = expression.cond.as_ref()
            && let syn::Lit::Bool(value) = &value.lit
        {
            if value.value {
                self.visit_block(&expression.then_branch);
            } else if let Some((_, branch)) = &expression.else_branch {
                self.visit_expr(branch);
            }
            return;
        }
        visit::visit_expr_if(self, expression);
    }

    fn visit_expr_async(&mut self, block: &'ast syn::ExprAsync) {
        let previous = self.inside_build;
        self.inside_build = false;
        visit::visit_expr_async(self, block);
        self.inside_build = previous;
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        let previous = self.inside_build;
        self.inside_build = false;
        visit::visit_expr_closure(self, closure);
        self.inside_build = previous;
    }

    fn visit_expr_block(&mut self, block: &'ast syn::ExprBlock) {
        if self.include_tests || !Usage::test_only(&block.attrs) {
            visit::visit_expr_block(self, block);
        }
    }

    fn visit_expr_method_call(&mut self, value: &'ast syn::ExprMethodCall) {
        if value.method == "launch"
            && value.args.len() == 1
            && let Some(syn::Expr::Path(component)) = value.args.first()
        {
            self.launch_components.insert(Self::path(&component.path));
        }
        if value.method == "add_plugins" {
            for argument in &value.args {
                self.plugin_values(argument);
            }
        }
        if self.inside_build && self.app_receiver(&value.receiver) {
            if value.method == "add_plugins" {
                for argument in &value.args {
                    self.typed_plugins(argument);
                }
            }
            let argument = match value.method.to_string().as_str() {
                "add_systems" => value.args.iter().nth(1),
                "add_observer" | "observe" => value.args.first(),
                _ => None,
            };
            if let Some(argument) = argument {
                let observer = self.registration_observer;
                self.registration_observer = value.method == "add_observer"
                    || !self.scoped_registration && value.method == "observe";
                self.system_values(argument);
                self.registration_observer = observer;
            }
        }
        visit::visit_expr_method_call(self, value);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let mut parts = Vec::new();
        for part in &path.segments {
            parts.push(part.ident.to_string());
        }
        self.paths.insert(parts.join("::"));
        if let Some(last) = path.segments.last() {
            let name = last.ident.to_string();
            self.names.insert(name);
        }
        visit::visit_path(self, path);
    }

    fn visit_type_trait_object(&mut self, node: &'ast syn::TypeTraitObject) {
        self.dynamic = true;
        visit::visit_type_trait_object(self, node);
    }

    fn visit_lit_str(&mut self, value: &'ast syn::LitStr) {
        if value.value().contains('\n') && value.value().len() > 200 {
            self.opaque = true;
        }
        visit::visit_lit_str(self, value);
    }
}
