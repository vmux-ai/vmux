use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use syn::ext::IdentExt;
use syn::visit::{self, Visit};
use syn::{Item, Type};

impl References<'_> {
    pub(super) fn native_class_ivars(tokens: proc_macro2::TokenStream) -> Option<Type> {
        let mut input = tokens.into_iter().peekable();
        let mut cleaned = proc_macro2::TokenStream::new();
        let mut ivars = None;
        while let Some(token) = input.next() {
            if matches!(&token, proc_macro2::TokenTree::Punct(value) if value.as_char() == '#')
                && matches!(input.peek(), Some(proc_macro2::TokenTree::Group(value)) if value.delimiter() == proc_macro2::Delimiter::Bracket)
            {
                let Some(proc_macro2::TokenTree::Group(attribute)) = input.next() else {
                    return None;
                };
                let parts: Vec<_> = attribute.stream().into_iter().collect();
                if matches!(parts.first(), Some(proc_macro2::TokenTree::Ident(value)) if value == "ivars")
                {
                    if ivars.is_some()
                        || !matches!(parts.get(1), Some(proc_macro2::TokenTree::Punct(value)) if value.as_char() == '=')
                    {
                        return None;
                    }
                    ivars = Some(syn::parse2::<Type>(parts.into_iter().skip(2).collect()).ok()?);
                    cleaned.extend(quote::quote!(#[ivars = ()]));
                    continue;
                }
                cleaned.extend([token, proc_macro2::TokenTree::Group(attribute)]);
            } else {
                cleaned.extend([token]);
            }
        }
        let file = syn::parse2::<syn::File>(cleaned).ok()?;
        let mut class = None;
        for item in &file.items {
            let Item::Struct(value) = item else {
                continue;
            };
            if class.is_some()
                || !matches!(value.fields, syn::Fields::Unit)
                || !value.generics.params.is_empty()
                || !value
                    .attrs
                    .iter()
                    .any(|attribute| attribute.path().is_ident("ivars"))
            {
                return None;
            }
            let mut superclass = false;
            for attribute in &value.attrs {
                if attribute.path().is_ident("unsafe")
                    && let Ok(syn::Meta::List(value)) = attribute.parse_args::<syn::Meta>()
                    && value.path.is_ident("super")
                    && syn::parse2::<Type>(value.tokens).is_ok()
                {
                    superclass = true;
                }
            }
            if !superclass {
                return None;
            }
            class = Some(value.ident.clone());
        }
        let class = class?;
        for item in &file.items {
            if let Item::Impl(value) = item
                && value.trait_.is_some()
                && let Type::Path(owner) = &*value.self_ty
                && owner.qself.is_none()
                && owner.path.is_ident(&class)
            {
                return ivars;
            }
        }
        None
    }

    pub(super) fn parameter_type_path(&mut self, value: &syn::TypePath) {
        let inventory = self.parameter_inventory.unwrap();
        let namespace = self.parameter_namespace;
        let name = References::path(&value.path);
        if self.payload && self.unresolved_projection(value) {
            self.valid = false;
            return;
        }
        let Some(owner) = inventory.resolve(namespace, &name, &mut BTreeSet::new()) else {
            if self.parameter_handle(value) {
                return;
            }
            let previous = (self.parameter_inside, self.parameter_read);
            self.parameter_inside = false;
            self.parameter_read = false;
            visit::visit_type_path(self, value);
            (self.parameter_inside, self.parameter_read) = previous;
            return;
        };
        if self.parameter_inside && !self.parameter_read {
            if let Some((parent, _, item)) = &owner.generated_query {
                if *item {
                    self.valid = false;
                    self.invalid_query = true;
                    return;
                }
                self.query_owners.insert(parent.clone());
            } else if owner.query_derive.is_some() {
                self.query_owners.insert(owner.key.clone());
            }
        }
        if self.inside {
            self.indexed.insert(owner.key.clone());
            visit::visit_type_path(self, value);
            return;
        }
        if !self.payload || !matches!(owner.kind, Kind::Alias) {
            self.retained.insert(owner.key.clone());
        }
        if self.parameter_read
            && inventory.indexed_result(owner)
            && value.qself.is_none()
            && let Some(segment) = value.path.segments.last()
            && let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments
            && arguments.args.len() == 1
            && let Some(syn::GenericArgument::Type(input)) = arguments.args.first()
            && let Some((implementation, output)) = inventory.job_output(namespace, input)
        {
            let identity = format!("{}|{}", implementation.key, input.to_token_stream());
            if self.visiting.len() >= 64 || !self.visiting.insert(identity.clone()) {
                self.valid = false;
                return;
            }
            let mut payload = References {
                parameter_inventory: Some(inventory),
                parameter_namespace: &implementation.namespace,
                parameter_inside: true,
                parameter_read: true,
                parameter_unbound: implementation.generic_bindings.clone(),
                visiting: self.visiting.clone(),
                payload: true,
                valid: true,
                ..Default::default()
            };
            payload.visit_type(&output);
            payload.valid &= !payload.dynamic && !payload.local;
            self.valid &= payload.valid;
            self.invalid_query |= payload.invalid_query;
            if payload.valid {
                self.inside = true;
                self.visit_type(input);
                self.inside = false;
                self.outputs.extend(payload.retained);
                self.outputs.extend(payload.outputs);
            } else {
                visit::visit_type_path(self, value);
            }
            self.visiting.remove(&identity);
            return;
        }
        if (matches!(owner.kind, Kind::Alias)
            || owner.parameter
                && owner.parameter_path.as_deref().is_some_and(|path| {
                    inventory
                        .framework_handle(&owner.namespace, path, &mut BTreeSet::new())
                        .is_some_and(|kind| {
                            matches!(kind.as_str(), "SystemParam" | "QueryData" | "QueryFilter")
                        })
                }))
        {
            if self.visiting.len() >= 64 || !self.visiting.insert(owner.key.clone()) {
                self.valid = false;
                return;
            }
            let arguments = References::arguments(&value.path);
            if let Some(bindings) = inventory.type_bindings(
                namespace,
                &owner.generic_parameters,
                &owner.generic_bindings,
                &arguments,
                &BTreeMap::new(),
            ) {
                let fields: Vec<_> = owner
                    .field_types
                    .iter()
                    .map(|field| Bindings::apply(inventory, &owner.namespace, &bindings, field))
                    .collect();
                let mut nested = References {
                    parameter_inventory: Some(inventory),
                    parameter_namespace: &owner.namespace,
                    parameter_inside: self.parameter_inside,
                    parameter_read: self.parameter_read,
                    parameter_unbound: self.parameter_unbound.clone(),
                    visiting: self.visiting.clone(),
                    payload: self.payload,
                    valid: true,
                    ..Default::default()
                };
                for field in &fields {
                    nested.visit_type(field);
                }
                self.valid &= nested.valid;
                self.invalid_query |= nested.invalid_query;
                self.dynamic |= nested.dynamic;
                self.local |= nested.local;
                self.indexed.extend(nested.indexed);
                self.retained.extend(nested.retained);
                self.outputs.extend(nested.outputs);
                self.query_owners.extend(nested.query_owners);
                self.visiting.remove(&owner.key);
                return;
            }
            self.valid = false;
            self.visiting.remove(&owner.key);
        }
        visit::visit_type_path(self, value);
    }

    pub(super) fn parameter_handle(&mut self, value: &syn::TypePath) -> bool {
        let inventory = self.parameter_inventory.unwrap();
        let name = Self::path(&value.path);
        let Some(handle) =
            inventory.framework_handle(self.parameter_namespace, &name, &mut BTreeSet::new())
        else {
            return false;
        };
        let previous = (self.parameter_inside, self.parameter_read);
        match handle.as_str() {
            "Query" | "Single" => {
                self.parameter_inside = true;
                self.parameter_read = false;
            }
            "ParamSet" => {
                self.parameter_inside = false;
                self.parameter_read = false;
            }
            "Res" | "ResMut" | "NonSend" | "NonSendMut" => {
                self.parameter_inside = true;
                self.parameter_read = true;
            }
            "Option" => {}
            "Ref" | "Mut" => {
                self.parameter_read = self.parameter_inside;
            }
            _ => return false,
        }
        if let Some(segment) = value.path.segments.last()
            && let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments
        {
            for argument in &arguments.args {
                if let syn::GenericArgument::Type(value) = argument {
                    self.visit_type(value);
                    if matches!(handle.as_str(), "Query" | "Single") {
                        break;
                    }
                }
            }
        }
        (self.parameter_inside, self.parameter_read) = previous;
        true
    }

    pub(super) fn unresolved_projection(&self, value: &syn::TypePath) -> bool {
        if value.qself.is_some() {
            return true;
        }
        if value.path.segments.first().is_some_and(|segment| {
            self.parameter_unbound
                .contains(&segment.ident.unraw().to_string())
        }) {
            return true;
        }
        let name = Self::path(&value.path);
        let Some((owner, _)) = name.rsplit_once("::") else {
            return false;
        };
        self.parameter_inventory
            .unwrap()
            .resolve(self.parameter_namespace, owner, &mut BTreeSet::new())
            .is_some()
    }

    pub(super) fn app_receiver(&self, value: &syn::Expr) -> bool {
        match value {
            syn::Expr::Path(value) if value.qself.is_none() && value.path.segments.len() == 1 => {
                self.build_app
                    .as_ref()
                    .is_some_and(|(name, _)| value.path.segments[0].ident == name.as_str())
            }
            syn::Expr::Paren(value) => self.app_receiver(&value.expr),
            syn::Expr::Group(value) => self.app_receiver(&value.expr),
            syn::Expr::MethodCall(value)
                if matches!(
                    value.method.to_string().as_str(),
                    "add_systems"
                        | "add_observer"
                        | "add_plugins"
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
                        | "register_types"
                        | "register_stored"
                        | "track_store"
                        | "add_agent_request"
                        | "add_agent_message"
                        | "add_service_message"
                        | "add_tool_query"
                        | "add_tool_command"
                        | "configure_sets"
                        | "register_required_components"
                        | "set_runner"
                ) =>
            {
                self.app_receiver(&value.receiver)
            }
            _ => false,
        }
    }

    pub(super) fn system_values(&mut self, value: &syn::Expr) {
        if self.scoped_registration {
            let production = self.registration_production;
            let Some(scope) = Registration::scope(Usage::expression_attributes(value), production)
            else {
                return;
            };
            self.registration_production = scope;
            self.registered_system_values(value);
            self.registration_production = production;
        } else {
            self.registered_system_values(value);
        }
    }

    pub(super) fn registered_system_values(&mut self, value: &syn::Expr) {
        if !self.include_tests && Usage::test_only(Usage::expression_attributes(value)) {
            return;
        }
        match value {
            syn::Expr::Path(value) if value.qself.is_none() => {
                let path = value
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.unraw().to_string())
                    .collect::<Vec<_>>()
                    .join("::");
                if let Some((_, app_type)) = &self.build_app {
                    if self.scoped_registration {
                        self.registrations.insert(Registration {
                            app: app_type.clone(),
                            callback: path.clone(),
                            arguments: Self::arguments(&value.path),
                            production: self.registration_production,
                            observer: self.registration_observer,
                        });
                    }
                    self.registered_systems
                        .insert((app_type.clone(), path.clone()));
                    self.system_arguments.insert((
                        app_type.clone(),
                        path,
                        Self::arguments(&value.path),
                    ));
                }
            }
            syn::Expr::Tuple(value) => {
                for value in &value.elems {
                    self.system_values(value);
                }
            }
            syn::Expr::Paren(value) => self.system_values(&value.expr),
            syn::Expr::Group(value) => self.system_values(&value.expr),
            syn::Expr::MethodCall(value)
                if matches!(
                    value.method.to_string().as_str(),
                    "chain"
                        | "chain_ignore_deferred"
                        | "after"
                        | "before"
                        | "after_ignore_deferred"
                        | "before_ignore_deferred"
                        | "in_set"
                        | "run_if"
                        | "distributive_run_if"
                        | "ambiguous_with"
                        | "ambiguous_with_all"
                ) =>
            {
                self.system_values(&value.receiver)
            }
            _ => {}
        }
    }

    pub(super) fn path(path: &syn::Path) -> String {
        let mut parts = Vec::with_capacity(path.segments.len());
        for segment in &path.segments {
            parts.push(segment.ident.unraw().to_string());
        }
        parts.join("::")
    }

    pub(super) fn renderer_tokens(&mut self, tokens: proc_macro2::TokenStream) {
        let body = syn::parse2::<dioxus_rsx::CallBody>(tokens).expect("valid Dioxus RSX source");
        self.renderer_nodes(&body.body.roots);
    }

    pub(super) fn renderer_nodes(&mut self, nodes: &[dioxus_rsx::BodyNode]) {
        for node in nodes {
            match node {
                dioxus_rsx::BodyNode::Component(component) => {
                    if component.brace.is_some() {
                        self.rendered.insert(Self::path(&component.name));
                    }
                    if let Some(generics) = &component.generics {
                        self.visit_angle_bracketed_generic_arguments(generics);
                    }
                    for field in &component.fields {
                        self.renderer_attribute(&field.value);
                    }
                    for spread in &component.spreads {
                        self.visit_expr(&spread.expr);
                    }
                    self.renderer_nodes(&component.children.roots);
                }
                dioxus_rsx::BodyNode::Element(element) => {
                    for attribute in &element.raw_attributes {
                        self.renderer_attribute(&attribute.value);
                    }
                    for spread in &element.spreads {
                        self.visit_expr(&spread.expr);
                    }
                    self.renderer_nodes(&element.children);
                }
                dioxus_rsx::BodyNode::Text(text) => {
                    self.renderer_format(&text.input.formatted_input);
                }
                dioxus_rsx::BodyNode::RawExpr(value) => {
                    self.visit_expr(&value.expr.as_expr().expect("valid RSX Rust expression"));
                }
                dioxus_rsx::BodyNode::ForLoop(value) => {
                    self.visit_pat(&value.pat);
                    self.visit_expr(&value.expr);
                    self.renderer_nodes(&value.body.roots);
                }
                dioxus_rsx::BodyNode::IfChain(value) => self.renderer_condition(value),
            }
        }
    }

    pub(super) fn renderer_attribute(&mut self, value: &dioxus_rsx::AttributeValue) {
        match value {
            dioxus_rsx::AttributeValue::Shorthand(name) => {
                self.visit_path(&syn::parse2(name.to_token_stream()).expect("RSX shorthand path"));
            }
            dioxus_rsx::AttributeValue::AttrExpr(value) => {
                self.visit_expr(&value.as_expr().expect("valid RSX property expression"));
            }
            dioxus_rsx::AttributeValue::EventTokens(value) => {
                self.visit_expr(
                    &syn::parse2(value.to_token_stream()).expect("valid RSX event closure"),
                );
            }
            dioxus_rsx::AttributeValue::IfExpr(value) => {
                self.visit_expr(&value.condition);
                self.renderer_attribute(&value.then_value);
                if let Some(value) = &value.else_value {
                    self.renderer_attribute(value);
                }
            }
            dioxus_rsx::AttributeValue::AttrLiteral(dioxus_rsx::HotLiteral::Fmted(value)) => {
                self.renderer_format(&value.formatted_input);
            }
            dioxus_rsx::AttributeValue::AttrLiteral(_) => {}
        }
    }

    pub(super) fn renderer_condition(&mut self, value: &dioxus_rsx::IfChain) {
        self.visit_expr(&value.cond);
        self.renderer_nodes(&value.then_branch.roots);
        if let Some(value) = &value.else_if_branch {
            self.renderer_condition(value);
        }
        if let Some(value) = &value.else_branch {
            self.renderer_nodes(&value.roots);
        }
    }

    pub(super) fn renderer_format(&mut self, value: &dioxus_rsx::IfmtInput) {
        for segment in &value.segments {
            let dioxus_rsx::Segment::Formatted(segment) = segment else {
                continue;
            };
            match &segment.segment {
                dioxus_rsx::FormattedSegmentType::Expr(value) => self.visit_expr(value),
                dioxus_rsx::FormattedSegmentType::Ident(value) => {
                    self.visit_path(
                        &syn::parse2(value.to_token_stream()).expect("RSX formatted identifier"),
                    );
                }
            }
        }
    }

    pub(super) fn arguments(path: &syn::Path) -> Vec<String> {
        let mut values = Vec::new();
        for segment in &path.segments {
            if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
                for argument in &arguments.args {
                    if !matches!(argument, syn::GenericArgument::Lifetime(_)) {
                        values.push(argument.to_token_stream().to_string());
                    }
                }
            }
        }
        values
    }

    pub(super) fn typed_plugins(&mut self, value: &syn::Expr) {
        if !self.include_tests && Usage::test_only(Usage::expression_attributes(value)) {
            return;
        }
        match value {
            syn::Expr::Path(value) if value.qself.is_none() => {
                let mut path = Vec::new();
                for segment in &value.path.segments {
                    path.push(segment.ident.unraw().to_string());
                    if !matches!(segment.arguments, syn::PathArguments::None) {
                        let arguments = Self::arguments(&value.path);
                        self.plugin_arguments.insert((path.join("::"), arguments));
                        break;
                    }
                }
            }
            syn::Expr::Struct(value) => {
                let arguments = Self::arguments(&value.path);
                if !arguments.is_empty() {
                    self.plugin_arguments
                        .insert((Self::path(&value.path), arguments));
                }
            }
            syn::Expr::Tuple(value) => {
                for child in &value.elems {
                    self.typed_plugins(child);
                }
            }
            syn::Expr::Call(value) => self.typed_plugins(&value.func),
            syn::Expr::Paren(value) => self.typed_plugins(&value.expr),
            syn::Expr::Group(value) => self.typed_plugins(&value.expr),
            _ => {}
        }
    }

    pub(super) fn plugin_values(&mut self, value: &syn::Expr) {
        if !self.include_tests && Usage::test_only(Usage::expression_attributes(value)) {
            return;
        }
        match value {
            syn::Expr::Path(value) if value.qself.is_none() => {
                let mut parts = Vec::new();
                for segment in &value.path.segments {
                    parts.push(segment.ident.unraw().to_string());
                }
                self.plugins.insert(parts.join("::"));
            }
            syn::Expr::Tuple(value) => {
                for value in &value.elems {
                    self.plugin_values(value);
                }
            }
            syn::Expr::Struct(value) => {
                let mut parts = Vec::new();
                for segment in &value.path.segments {
                    parts.push(segment.ident.unraw().to_string());
                }
                self.plugins.insert(parts.join("::"));
            }
            syn::Expr::Call(value) => self.plugin_values(&value.func),
            syn::Expr::MethodCall(value) => self.plugin_values(&value.receiver),
            syn::Expr::Paren(value) => self.plugin_values(&value.expr),
            syn::Expr::Group(value) => self.plugin_values(&value.expr),
            _ => {}
        }
    }
}
