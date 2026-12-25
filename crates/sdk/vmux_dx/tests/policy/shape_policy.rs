use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use syn::Item;
use syn::parse::Parser;
use syn::visit::{self, Visit};

impl ShapePolicy {
    pub(super) fn audit(&self, inventory: &Inventory, policy: &Policy) -> Vec<String> {
        if self.revision.is_empty() {
            return Vec::new();
        }
        let mut errors = Vec::new();
        let mut covered = BTreeSet::new();
        for debt in &self.debt {
            let kind_matches = match debt.finding.as_str() {
                "AU-13" => inventory
                    .entries
                    .get(&debt.key)
                    .is_some_and(|entry| entry.enum_shape.is_some()),
                "AU-14" => inventory.body_owner(&debt.key).is_some(),
                _ => false,
            };
            if !kind_matches
                || !covered.insert(debt.key.clone())
                || debt.issue != "VMX-253"
                || !matches!(debt.finding.as_str(), "AU-13" | "AU-14")
                || !inventory.shape_matches(&debt.key, &debt.fingerprint)
            {
                errors.push(format!("remove stale/invalid shape debt {}", debt.key));
            }
        }
        for purpose in &self.enums {
            let valid = inventory.entries.get(&purpose.key).is_some_and(|entry| {
                entry.fingerprint == purpose.fingerprint && purpose.valid(entry, inventory, policy)
            });
            if !covered.insert(purpose.key.clone()) || !valid {
                errors.push(format!("invalid enum purpose {}", purpose.key));
            }
        }
        for exception in &self.bodies {
            let valid = inventory.shape_matches(&exception.key, &exception.fingerprint)
                && !exception.reason.trim().is_empty()
                && (inventory
                    .entries
                    .get(&exception.boundary)
                    .is_some_and(|owner| {
                        inventory.automatic_boundary(owner)
                            && inventory.body_owner(&exception.key).is_some_and(|entry| {
                                entry.key == owner.key || inventory.owner_references(owner, entry)
                            })
                    })
                    || policy.boundaries.iter().any(|boundary| {
                        boundary.key == exception.boundary
                            && boundary.valid()
                            && inventory.matches(&boundary.key, &boundary.fingerprint)
                            && boundary.references_from(inventory, policy, &mut BTreeSet::new())
                            && inventory.body_owner(&exception.key).is_some_and(|entry| {
                                entry.key == boundary.key
                                    || inventory.entries.get(&boundary.key).is_some_and(|owner| {
                                        inventory.owner_references(owner, entry)
                                    })
                            })
                    }));
            if !covered.insert(exception.key.clone()) || !valid {
                errors.push(format!(
                    "invalid mechanical body exception {}",
                    exception.key
                ));
            }
        }
        for entry in inventory.entries.values() {
            if !entry.shape_source()
                || policy
                    .upstream
                    .iter()
                    .any(|upstream| upstream.entries.get(&entry.key) == Some(&entry.fingerprint))
            {
                continue;
            }
            if let Some(shape) = &entry.enum_shape
                && !covered.contains(&entry.key)
                && !inventory.automatic_enum_purpose(entry, policy)
            {
                errors.push(format!(
                    "{}: declare its enum purpose ({} variants) [fingerprint: {}]",
                    entry.key, shape.variants, entry.fingerprint
                ));
            }
            if entry.renderer
                && !inventory.registered_keys.contains(&entry.key)
                && entry.contract_paths.iter().any(|path| {
                    inventory
                        .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        == Some("component")
                })
            {
                continue;
            }
            for body in &entry.bodies {
                if !body.production
                    || body.lines <= 100
                    || covered.contains(&body.key)
                    || body.composition
                        && body.name == "build"
                        && entry.plugin_path.as_deref().is_some_and(|path| {
                            inventory
                                .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                                .as_deref()
                                == Some("Plugin")
                        })
                {
                    continue;
                }
                errors.push(format!(
                    "{}: body has {} production token lines; maximum is 100 [fingerprint: {}]",
                    body.key, body.lines, body.fingerprint
                ));
            }
        }
        errors
    }

    pub(super) fn monotonic_from(&self, main: &Self) -> bool {
        if main.revision.is_empty() {
            return true;
        }
        let allowed: BTreeMap<_, _> = main
            .debt
            .iter()
            .map(|debt| (&debt.key, &debt.fingerprint))
            .collect();
        self.debt.iter().all(|debt| {
            allowed
                .get(&debt.key)
                .is_some_and(|fingerprint| *fingerprint == &debt.fingerprint)
        })
    }

    pub(super) fn prove(&self, root: &Path) {
        if self.revision.is_empty() && self.debt.is_empty() {
            assert!(
                Policy::fetched(root).shape.debt.is_empty(),
                "cannot remove root policy while shape debt remains on origin/main"
            );
            return;
        }
        assert_eq!(
            self.revision, FROZEN_SHAPE_REVISION,
            "shape debt revision is immutable"
        );
        let main = Policy::fetched(root);
        assert!(
            self.monotonic_from(&main.shape),
            "retired shape debt cannot be restored or refreshed"
        );
        let mut paths = BTreeSet::new();
        for debt in &self.debt {
            paths.insert(debt.key.split('|').next().unwrap());
        }
        let mut historical = Inventory::default();
        for path in paths {
            let output = Command::new("git")
                .args(["show", &format!("{}:{path}", self.revision)])
                .current_dir(root)
                .output()
                .expect("frozen shape source must be available");
            assert!(
                output.status.success(),
                "missing frozen shape source {path}"
            );
            historical.source(
                path,
                &String::from_utf8(output.stdout).expect("UTF-8 shape source"),
            );
        }
        for debt in &self.debt {
            assert!(
                historical.shape_matches(&debt.key, &debt.fingerprint),
                "shape debt cannot grow or be refreshed: {}",
                debt.key
            );
        }
    }
}

impl EnumPurpose {
    pub(super) fn valid(
        &self,
        entry: &Declaration,
        inventory: &Inventory,
        policy: &Policy,
    ) -> bool {
        let Some(shape) = &entry.enum_shape else {
            return false;
        };
        if self.fingerprint != entry.fingerprint
            || self.reason.trim().is_empty()
            || !entry.shape_source()
        {
            return false;
        }
        match self.role {
            EnumRole::UiEncoder => {
                entry.contract_paths.iter().any(|path| {
                    inventory
                        .contract_kind(&entry.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        == Some("ui_event_variants")
                }) && policy.boundaries.iter().any(|boundary| {
                    boundary.key == self.owner
                        && boundary.valid()
                        && inventory.matches(&boundary.key, &boundary.fingerprint)
                        && boundary.references_from(inventory, policy, &mut BTreeSet::new())
                        && inventory.entries.get(&boundary.key).is_some_and(|owner| {
                            owner.key == entry.key || inventory.owner_references(owner, entry)
                        })
                })
            }
            EnumRole::Boundary => {
                (!(shape.component || shape.signal || inventory.enum_job(entry))
                    || shape.fixed_format)
                    && (inventory.entries.get(&self.owner).is_some_and(|owner| {
                        (inventory.automatic_boundary(owner)
                            || inventory.automatic_owned_value(owner))
                            && (owner.key == entry.key || inventory.owner_references(owner, entry))
                    }) || policy.boundaries.iter().any(|boundary| {
                        boundary.key == self.owner
                            && boundary.valid()
                            && inventory.matches(&boundary.key, &boundary.fingerprint)
                            && boundary.references_from(inventory, policy, &mut BTreeSet::new())
                            && inventory.entries.get(&boundary.key).is_some_and(|owner| {
                                owner.key == entry.key || inventory.owner_references(owner, entry)
                            })
                    }))
            }
            EnumRole::Phase | EnumRole::Scalar | EnumRole::Projection => {
                if shape.signal || self.role != EnumRole::Projection && shape.payloads > 0 {
                    return false;
                }
                let Some(owner) = inventory.entries.get(&self.owner) else {
                    return false;
                };
                if !matches!(owner.kind, Kind::Struct)
                    || owner.key == entry.key
                    || !(inventory.owner_references(owner, entry)
                        || self.role == EnumRole::Phase
                            && inventory.required_component(owner, entry))
                    || !inventory.canonical(owner, policy, &mut BTreeSet::new())
                {
                    return false;
                }
                if self.role == EnumRole::Projection {
                    return owner.projection && !entry.ecs;
                }
                owner.ecs && inventory.used(owner)
            }
        }
    }
}

impl EnumShape {
    pub(super) fn of(value: &syn::ItemEnum) -> Self {
        let mut variants = 0;
        let mut payloads = 0;
        for variant in &value.variants {
            if Usage::test_only(&variant.attrs) {
                continue;
            }
            variants += 1;
            if !matches!(variant.fields, syn::Fields::Unit) {
                payloads += 1;
            }
        }
        let mut signal = false;
        let mut component = false;
        let mut fixed_format = false;
        for attribute in Declarations::metadata(&value.attrs, true) {
            if attribute.path().segments.last().is_some_and(|part| {
                matches!(
                    part.ident.to_string().as_str(),
                    "ui_event" | "service_message" | "agent"
                )
            }) {
                signal = true;
            }
            fixed_format |= attribute.path().is_ident("repr") || attribute.path().is_ident("serde");
            if !attribute.path().is_ident("derive") {
                continue;
            }
            let syn::Meta::List(list) = attribute else {
                continue;
            };
            let parser = syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated;
            let Ok(paths) = parser.parse2(list.tokens) else {
                continue;
            };
            for path in paths {
                component |= path
                    .segments
                    .last()
                    .is_some_and(|part| part.ident == "Component");
                fixed_format |= path.segments.last().is_some_and(|part| {
                    matches!(
                        part.ident.to_string().as_str(),
                        "Serialize" | "Deserialize" | "Archive"
                    )
                });
                signal |= path.segments.last().is_some_and(|part| {
                    matches!(
                        part.ident.to_string().as_str(),
                        "Message" | "Event" | "EntityEvent"
                    )
                });
            }
        }
        Self {
            variants,
            payloads,
            signal,
            component,
            fixed_format,
        }
    }
}

impl Footprint {
    pub(super) fn tokens(&mut self, tokens: proc_macro2::TokenStream) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Group(group) => {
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

    pub(super) fn excluded(&self, span: proc_macro2::Span) -> bool {
        let start = span.start();
        let end = span.end();
        self.test_spans.iter().any(|(first, last)| {
            (start.line, start.column) >= *first && (end.line, end.column) <= *last
        })
    }

    pub(super) fn record(&mut self, span: proc_macro2::Span) {
        if !self.excluded(span) {
            self.lines.extend(span.start().line..=span.end().line);
        }
    }

    pub(super) fn ignore(&mut self, value: &impl syn::spanned::Spanned) {
        let span = value.span();
        let start = span.start();
        let end = span.end();
        self.test_spans
            .push(((start.line, start.column), (end.line, end.column)));
    }

    pub(super) fn is_builder_chain(mut expr: &syn::Expr) -> bool {
        loop {
            match expr {
                syn::Expr::MethodCall(call) => {
                    let valid_args = call.args.is_empty()
                        || (call.args.len() == 1
                            && matches!(
                                &call.args[0],
                                syn::Expr::Lit(syn::ExprLit {
                                    lit: syn::Lit::Bool(_),
                                    ..
                                })
                            ));
                    if !valid_args {
                        return false;
                    }
                    expr = &call.receiver;
                }
                syn::Expr::Call(call) => {
                    let syn::Expr::Path(value) = call.func.as_ref() else {
                        return false;
                    };
                    return value.qself.is_none()
                        && call.args.is_empty()
                        && value.path.segments.len() >= 2
                        && value.path.segments.last().unwrap().ident == "builder";
                }
                _ => return false,
            }
        }
    }
}

impl<'ast> Visit<'ast> for Footprint {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if BodyShape::is_io_task_pool_init(&syn::Expr::Call(call.clone())) {
            self.factories.insert(call.to_token_stream().to_string());
            return;
        }
        if let syn::Expr::Path(path) = call.func.as_ref()
            && path.qself.is_none()
            && path.path.segments.last().is_some_and(|segment| {
                matches!(
                    segment.ident.to_string().as_str(),
                    "OnEnter" | "OnExit" | "in_state" | "state_changed" | "state_exists" | "not"
                )
            })
        {
            visit::visit_expr_call(self, call);
            return;
        }
        if let syn::Expr::Path(path) = call.func.as_ref()
            && path.qself.is_none()
            && path.path.segments.len() > 1
            && path
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "default")
            && call.args.is_empty()
        {
            let parts = path
                .path
                .segments
                .iter()
                .take(path.path.segments.len() - 1)
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>();
            self.defaults.insert(parts.join("::"));
        } else if matches!(call.func.as_ref(), syn::Expr::Path(path) if path.qself.is_none() && path.path.segments.len() > 1)
            && (call.args.is_empty()
                || call.args.len() == 1
                    && matches!(
                        call.args.first(),
                        Some(syn::Expr::Call(inner))
                            if inner.args.is_empty()
                                && matches!(
                                    inner.func.as_ref(),
                                    syn::Expr::Path(path)
                                        if path.qself.is_none()
                                            && path.path.segments.len() > 1
                                            && path
                                                .path
                                                .segments
                                                .last()
                                                .is_some_and(|segment| segment.ident == "manifest")
                                )
                    )
                || call.args.len() == 1
                    && matches!(
                        call.args.first(),
                        Some(syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Int(_),
                            ..
                        }))
                    )
                || call.args.len() == 1
                    && matches!(
                        call.args.first(),
                        Some(syn::Expr::Call(inner))
                            if inner.args.len() == 1
                                && matches!(
                                    inner.args.first(),
                                    Some(syn::Expr::Lit(syn::ExprLit {
                                        lit: syn::Lit::Int(_),
                                        ..
                                    }))
                                )
                    )
                || call.args.len() == 1
                    && matches!(
                        call.args.first(),
                        Some(syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(_),
                            ..
                        }))
                    )
                || call.args.len() == 1 && matches!(call.args.first(), Some(syn::Expr::Path(_)))
                || call.args.len() == 2
                    && matches!(
                        call.args.get(1),
                        Some(
                            syn::Expr::Lit(syn::ExprLit {
                                lit: syn::Lit::Str(_),
                                ..
                            }) | syn::Expr::Field(_)
                        )
                    ))
        {
            self.factories.insert(call.to_token_stream().to_string());
        } else {
            self.unsupported = true;
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if method == "build" && call.args.is_empty() && Self::is_builder_chain(&call.receiver) {
            self.factories.insert(call.to_token_stream().to_string());
            return;
        }
        if matches!(method.as_str(), "plugin" | "hosted" | "route" | "alias") {
            self.factories.insert(call.to_token_stream().to_string());
        } else if !matches!(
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
                | "init_state"
                | "insert_state"
                | "add_sub_state"
                | "add_computed_state"
                | "register_type"
                | "register_stored"
                | "track_store"
                | "add_agent_request"
                | "add_agent_message"
                | "add_service_message"
                | "add_tool_query"
                | "add_tool_command"
                | "register_types"
                | "configure_sets"
                | "register_required_components"
                | "set_runner"
                | "is_plugin_added"
                | "chain"
                | "chain_ignore_deferred"
                | "after"
                | "after_ignore_deferred"
                | "before"
                | "before_ignore_deferred"
                | "in_set"
                | "run_if"
                | "distributive_run_if"
                | "ambiguous_with"
                | "ambiguous_with_all"
        ) {
            self.unsupported = true;
        }
        visit::visit_expr_method_call(self, call);
    }
    fn visit_expr_closure(&mut self, value: &'ast syn::ExprClosure) {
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

    fn visit_expr(&mut self, value: &'ast syn::Expr) {
        if Usage::test_only(Usage::expression_attributes(value)) {
            self.ignore(value);
            return;
        }
        visit::visit_expr(self, value);
    }

    fn visit_local(&mut self, value: &'ast syn::Local) {
        if Usage::test_only(&value.attrs) {
            self.ignore(value);
            return;
        }
        visit::visit_local(self, value);
    }

    fn visit_arm(&mut self, value: &'ast syn::Arm) {
        if Usage::test_only(&value.attrs) {
            self.ignore(value);
            return;
        }
        visit::visit_arm(self, value);
    }
}
