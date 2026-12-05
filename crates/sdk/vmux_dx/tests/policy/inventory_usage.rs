use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use syn::Type;
use syn::ext::IdentExt;
use syn::visit::Visit;

impl Inventory {
    pub(super) fn resolve_usage(&mut self) {
        self.root_namespaces.get_mut().clear();
        self.root_modules.get_mut().clear();
        self.exported_binding_cache.get_mut().clear();
        self.root_declarations.get_mut().clear();
        if self.usage.iter().any(|(path, usage)| {
            path.ends_with(".rs") && usage.namespace != self.namespace(path, &[]).0
        }) {
            let sources = std::mem::take(&mut self.sources);
            let mut bindings = std::mem::take(&mut self.module_namespaces);
            for _ in 0..=sources.len() {
                let mut inventory = Self {
                    parsed: std::mem::take(&mut self.parsed),
                    resolved_namespaces: bindings.clone(),
                    ..Default::default()
                };
                for (path, source) in &sources {
                    inventory.source(path, source);
                }
                let stable = inventory.module_namespaces == bindings;
                bindings = inventory.module_namespaces.clone();
                *self = inventory;
                if stable {
                    break;
                }
            }
        }
        self.lookup_ready = true;
        self.local_bindings.get_mut().clear();
        self.owner_reference_cache.get_mut().clear();
        self.boundary_reference_cache.get_mut().clear();
        self.framework_handle_cache.get_mut().clear();
        self.function_reference_cache.get_mut().clear();
        *self.states_by_function.get_mut() = None;
        *self.constructors_by_owner.get_mut() = None;
        *self.shadowed_roots.get_mut() = None;
        *self.automatic_boundary_keys.get_mut() = None;
        *self.renderer_graph.get_mut() = None;
        *self.job_adapters.get_mut() = None;
        *self.compiler_helpers.get_mut() = None;
        *self.ecs_commands.get_mut() = None;
        *self.serde_dtos.get_mut() = None;
        *self.error_types.get_mut() = None;
        *self.stateless_adapters.get_mut() = None;
        *self.value_handles.get_mut() = None;
        *self.drop_guards.get_mut() = None;
        *self.cef_ffi.get_mut() = None;
        *self.parser_visitors.get_mut() = None;
        *self.static_traits.get_mut() = None;
        *self.native_io_adapters.get_mut() = None;
        *self.adapter_helpers.get_mut() = None;
        *self.ui_transport_projections.get_mut() = None;
        *self.enum_owner_candidates.get_mut() = None;
        *self.owned_values.get_mut() = None;
        *self.test_fixtures.get_mut() = None;
        *self.implementation_index.get_mut() = None;
        self.resolve_components();
        self.generate_queries();
        let mut keys = BTreeSet::new();
        let mut registered = BTreeSet::new();
        for usage in self.usage.values() {
            for symbol in &usage.systems {
                if let Some(entry) = self.resolve_function(symbol, &mut BTreeSet::new()) {
                    if !entry.production {
                        continue;
                    }
                    registered.insert(entry.key.clone());
                    for parameter in &entry.field_paths {
                        if let Some(value) =
                            self.resolve(&entry.namespace, parameter, &mut BTreeSet::new())
                        {
                            keys.insert(value.key.clone());
                        }
                    }
                }
            }
            for (namespace, reference) in &usage.references {
                let mut path = reference.as_str();
                loop {
                    if let Some(entry) = self.resolve(namespace, path, &mut BTreeSet::new()) {
                        keys.insert(entry.key.clone());
                        break;
                    }
                    let Some((prefix, _)) = path.rsplit_once("::") else {
                        break;
                    };
                    path = prefix;
                }
            }
        }
        let mut verified_plugin_owners = BTreeSet::new();
        let mut verified_configure_owners = BTreeSet::new();
        for entry in self.entries.values() {
            if !entry.production || !matches!(entry.kind, Kind::Struct) {
                continue;
            }
            let Some((_, _, configure)) = self.plugin_macro_spec(entry) else {
                continue;
            };
            verified_plugin_owners.insert((entry.namespace.clone(), entry.name.clone()));
            match configure {
                Some(PluginConfigure::Method) => {
                    verified_configure_owners.insert((entry.namespace.clone(), entry.name.clone()));
                }
                Some(PluginConfigure::Function(path)) => {
                    if let Some(target) =
                        self.function_reference(&entry.namespace, &path, &mut BTreeSet::new())
                        && target.production
                    {
                        verified_configure_owners
                            .insert((target.namespace.clone(), format!("fn:{}", target.name)));
                    }
                }
                None => {}
            }
        }
        for usage in self.usage.values() {
            for (owner_key, references) in &usage.plugin_attr_references {
                if !verified_plugin_owners.contains(owner_key) {
                    continue;
                }
                for (namespace, reference) in references {
                    let mut path = reference.as_str();
                    loop {
                        if let Some(entry) = self.resolve(namespace, path, &mut BTreeSet::new()) {
                            keys.insert(entry.key.clone());
                            break;
                        }
                        let Some((prefix, _)) = path.rsplit_once("::") else {
                            break;
                        };
                        path = prefix;
                    }
                }
            }
            for (owner_key, symbols) in &usage.configure_systems {
                if !verified_configure_owners.contains(owner_key) {
                    continue;
                }
                for symbol in symbols {
                    if let Some(entry) = self.resolve_function(symbol, &mut BTreeSet::new()) {
                        if !entry.production {
                            continue;
                        }
                        registered.insert(entry.key.clone());
                        for parameter in &entry.field_paths {
                            if let Some(value) =
                                self.resolve(&entry.namespace, parameter, &mut BTreeSet::new())
                            {
                                keys.insert(value.key.clone());
                            }
                        }
                    }
                }
            }
            for (owner_key, references) in &usage.configure_references {
                if !verified_configure_owners.contains(owner_key) {
                    continue;
                }
                for (namespace, reference) in references {
                    let mut path = reference.as_str();
                    loop {
                        if let Some(entry) = self.resolve(namespace, path, &mut BTreeSet::new()) {
                            keys.insert(entry.key.clone());
                            break;
                        }
                        let Some((prefix, _)) = path.rsplit_once("::") else {
                            break;
                        };
                        path = prefix;
                    }
                }
            }
        }
        for usage in self.usage.values() {
            for (function, namespace, state, reference) in &usage.states {
                if self
                    .resolve_function(function, &mut BTreeSet::new())
                    .is_some_and(|entry| registered.contains(&entry.key))
                    && self.system_state(namespace, state, &mut BTreeSet::new())
                    && let Some(entry) = self.resolve(namespace, reference, &mut BTreeSet::new())
                {
                    keys.insert(entry.key.clone());
                }
            }
        }
        let mut pending: Vec<_> = keys.iter().cloned().collect();
        while let Some(key) = pending.pop() {
            let entry = &self.entries[&key];
            if let Some((parent, _, _)) = &entry.generated_query
                && keys.insert(parent.clone())
            {
                pending.push(parent.clone());
            }
            if !entry.parameter && !matches!(entry.kind, Kind::Alias) {
                continue;
            }
            for path in &entry.field_paths {
                if let Some(field) = self.resolve(&entry.namespace, path, &mut BTreeSet::new())
                    && keys.insert(field.key.clone())
                {
                    pending.push(field.key.clone());
                }
            }
        }
        for entry in self.entries.values_mut() {
            entry.contract = false;
            entry.projection = false;
        }
        let mut contracts = Vec::new();
        for entry in self.entries.values() {
            for path in &entry.contract_paths {
                if let Some(kind) = self.contract_kind(&entry.namespace, path, &mut BTreeSet::new())
                {
                    contracts.push((entry.key.clone(), kind));
                }
            }
        }
        for (key, kind) in contracts {
            let entry = self.entries.get_mut(&key).unwrap();
            if kind == "app_plugin" {
                entry.plugin = true;
                entry.plugin_children.extend(entry.field_paths.clone());
            } else if kind == "service_message" {
                entry.ecs = true;
            } else {
                entry.contract = true;
                entry.projection |= matches!(kind.as_str(), "ui_state" | "ui_state_patch");
            }
        }
        let mut emitted_components = Vec::new();
        for entry in self.entries.values() {
            for attribute in &entry.component_attributes {
                let Some(attribute) =
                    self.function_reference(&entry.namespace, attribute, &mut BTreeSet::new())
                else {
                    continue;
                };
                if attribute.key == "crates/sdk/vmux_macro/src/lib.rs||fn:command"
                    && attribute.reference_paths.contains("proc_macro_attribute")
                {
                    emitted_components.push(entry.key.clone());
                }
            }
        }
        for key in emitted_components {
            self.entries.get_mut(&key).unwrap().ecs = true;
        }
        self.used_keys = keys.clone();
        self.registered_keys = registered.clone();
        self.generic_usage = self.generic_system_usage();
        self.instantiated_systems = self.generic_usage.callbacks();
        for (system, endpoints) in &self.instantiated_systems {
            registered.insert(system.clone());
            keys.extend(endpoints.iter().cloned());
        }
        for source in self.entries.values() {
            if !source.ecs || !keys.contains(&source.key) {
                continue;
            }
            let Some(path) = &source.relation_target else {
                continue;
            };
            let Some(target) = self.resolve(&source.namespace, path, &mut BTreeSet::new()) else {
                continue;
            };
            let Some(inverse) = &target.relation_source else {
                continue;
            };
            if target.ecs
                && self
                    .resolve(&target.namespace, inverse, &mut BTreeSet::new())
                    .is_some_and(|inverse| inverse.key == source.key)
            {
                keys.insert(target.key.clone());
            }
        }
        for owner in self.entries.values() {
            if !owner.ecs
                || !keys.contains(&owner.key)
                || !owner.component_path.as_deref().is_some_and(|path| {
                    self.framework_handle(&owner.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        == Some("Component")
                })
            {
                continue;
            }
            for path in &owner.required_components {
                let Some(target) = self.resolve(&owner.namespace, path, &mut BTreeSet::new())
                else {
                    continue;
                };
                if !target.ecs {
                    continue;
                }
                let Some(inverse) = &target.relation_source else {
                    continue;
                };
                let Some(source) = self.resolve(&target.namespace, inverse, &mut BTreeSet::new())
                else {
                    continue;
                };
                if source.ecs
                    && source.relation_target.as_deref().is_some_and(|forward| {
                        self.resolve(&source.namespace, forward, &mut BTreeSet::new())
                            .is_some_and(|resolved| resolved.key == target.key)
                    })
                {
                    keys.insert(target.key.clone());
                }
            }
        }
        for component in self.entries.values() {
            if !component.ecs || !keys.contains(&component.key) {
                continue;
            }
            for path in &component.component_hooks {
                if let Some(hook) =
                    self.function_reference(&component.namespace, path, &mut BTreeSet::new())
                    && hook.production
                {
                    registered.insert(hook.key.clone());
                }
            }
        }
        for key in &registered {
            let Some(function) = self.entries.get(key) else {
                continue;
            };
            if !function.generic_parameters.is_empty() {
                continue;
            }
            for parameter in &function.field_types {
                keys.extend(self.job_output_components(&function.namespace, parameter));
            }
        }
        self.used_keys = keys;
        self.registered_keys = registered;
        self.resolve_fixture_usage();
        self.resolve_query_usage();
        self.resolve_bundle_usage();
        self.resolve_event_usage();
        self.register_event_callbacks();
        self.resolve_event_query_usage();
    }

    pub(super) fn resolve_fixture_usage(&mut self) {
        let mut registered = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for implementation in self.entries.values() {
            if implementation.production
                || !matches!(implementation.kind, Kind::Impl)
                || implementation
                    .plugin_path
                    .as_deref()
                    .and_then(|path| {
                        self.framework_handle(&implementation.namespace, path, &mut BTreeSet::new())
                    })
                    .as_deref()
                    != Some("Plugin")
            {
                continue;
            }
            for (app, callback) in &implementation.registered_systems {
                if self
                    .framework_handle(&implementation.namespace, app, &mut BTreeSet::new())
                    .as_deref()
                    != Some("App")
                {
                    continue;
                }
                let Some(function) = self.function_reference(
                    &implementation.namespace,
                    callback,
                    &mut BTreeSet::new(),
                ) else {
                    continue;
                };
                if function.production
                    || !function.private
                    || !function.generic_parameters.is_empty()
                {
                    continue;
                }
                registered.insert(function.key.clone());
                for path in &function.field_paths {
                    if let Some(field) =
                        self.resolve(&function.namespace, path, &mut BTreeSet::new())
                    {
                        keys.insert(field.key.clone());
                    }
                }
                for field in &function.field_types {
                    keys.extend(self.job_output_components(&function.namespace, field));
                }
            }
        }
        let mut pending: Vec<_> = keys.iter().cloned().collect();
        while let Some(key) = pending.pop() {
            let entry = &self.entries[&key];
            if entry.production || !entry.parameter && !matches!(entry.kind, Kind::Alias) {
                continue;
            }
            for path in &entry.field_paths {
                if let Some(field) = self.resolve(&entry.namespace, path, &mut BTreeSet::new())
                    && keys.insert(field.key.clone())
                {
                    pending.push(field.key.clone());
                }
            }
        }
        self.fixture_registered_keys = registered;
        self.fixture_used_keys = keys;
    }

    pub(super) fn actual_plugin(&self, implementation: &Declaration) -> bool {
        implementation.production
            && implementation.plugin
            && implementation
                .plugin_path
                .as_deref()
                .and_then(|path| {
                    self.framework_handle(&implementation.namespace, path, &mut BTreeSet::new())
                })
                .as_deref()
                == Some("Plugin")
    }

    pub(super) fn type_bindings(
        &self,
        namespace: &str,
        patterns: &[String],
        variables: &BTreeSet<String>,
        arguments: &[String],
        inherited: &BTreeMap<String, syn::GenericArgument>,
    ) -> Option<BTreeMap<String, syn::GenericArgument>> {
        if patterns.len() != arguments.len() {
            return None;
        }
        let mut bindings = BTreeMap::new();
        for (pattern, argument) in patterns.iter().zip(arguments) {
            let pattern = syn::parse_str::<syn::GenericArgument>(pattern).ok()?;
            let argument = syn::parse_str::<syn::GenericArgument>(argument).ok()?;
            let argument = Bindings::argument(self, namespace, inherited, &argument);
            if !self.bind_argument(namespace, &pattern, &argument, variables, &mut bindings) {
                return None;
            }
        }
        Some(bindings)
    }

    pub(super) fn bind_argument(
        &self,
        namespace: &str,
        pattern: &syn::GenericArgument,
        argument: &syn::GenericArgument,
        variables: &BTreeSet<String>,
        bindings: &mut BTreeMap<String, syn::GenericArgument>,
    ) -> bool {
        let variable = match pattern {
            syn::GenericArgument::Type(Type::Path(value)) if value.qself.is_none() => {
                value.path.get_ident()
            }
            syn::GenericArgument::Const(syn::Expr::Path(value)) if value.qself.is_none() => {
                value.path.get_ident()
            }
            _ => None,
        };
        if let Some(variable) = variable
            && variables.contains(&variable.unraw().to_string())
        {
            let key = variable.unraw().to_string();
            if let Some(previous) = bindings.get(&key) {
                return previous.to_token_stream().to_string()
                    == argument.to_token_stream().to_string();
            }
            bindings.insert(key, argument.clone());
            return true;
        }
        match (pattern, argument) {
            (syn::GenericArgument::Type(pattern), syn::GenericArgument::Type(argument)) => {
                self.bind_type(namespace, pattern, argument, variables, bindings)
            }
            (syn::GenericArgument::Const(pattern), syn::GenericArgument::Const(argument)) => {
                pattern.to_token_stream().to_string() == argument.to_token_stream().to_string()
            }
            _ => false,
        }
    }

    pub(super) fn bind_type(
        &self,
        namespace: &str,
        pattern: &Type,
        argument: &Type,
        variables: &BTreeSet<String>,
        bindings: &mut BTreeMap<String, syn::GenericArgument>,
    ) -> bool {
        match (pattern, argument) {
            (Type::Path(pattern), Type::Path(argument))
                if pattern.qself.is_none() && argument.qself.is_none() =>
            {
                let mut expected = pattern.clone();
                let mut actual = argument.clone();
                for segment in &mut expected.path.segments {
                    segment.arguments = syn::PathArguments::None;
                }
                for segment in &mut actual.path.segments {
                    segment.arguments = syn::PathArguments::None;
                }
                let expected =
                    Bindings::apply(self, namespace, &BTreeMap::new(), &Type::Path(expected));
                let actual =
                    Bindings::apply(self, namespace, &BTreeMap::new(), &Type::Path(actual));
                if expected.to_token_stream().to_string() != actual.to_token_stream().to_string() {
                    return false;
                }
                let patterns = References::arguments(&pattern.path);
                let arguments = References::arguments(&argument.path);
                if patterns.len() != arguments.len() {
                    return false;
                }
                for (pattern, argument) in patterns.iter().zip(arguments) {
                    let (Ok(pattern), Ok(argument)) =
                        (syn::parse_str(pattern), syn::parse_str(&argument))
                    else {
                        return false;
                    };
                    if !self.bind_argument(namespace, &pattern, &argument, variables, bindings) {
                        return false;
                    }
                }
                true
            }
            (Type::Reference(pattern), Type::Reference(argument))
                if pattern.mutability == argument.mutability =>
            {
                self.bind_argument(
                    namespace,
                    &syn::GenericArgument::Type((*pattern.elem).clone()),
                    &syn::GenericArgument::Type((*argument.elem).clone()),
                    variables,
                    bindings,
                )
            }
            (Type::Tuple(pattern), Type::Tuple(argument))
                if pattern.elems.len() == argument.elems.len() =>
            {
                for (pattern, argument) in pattern.elems.iter().zip(&argument.elems) {
                    if !self.bind_argument(
                        namespace,
                        &syn::GenericArgument::Type(pattern.clone()),
                        &syn::GenericArgument::Type(argument.clone()),
                        variables,
                        bindings,
                    ) {
                        return false;
                    }
                }
                true
            }
            _ => pattern.to_token_stream().to_string() == argument.to_token_stream().to_string(),
        }
    }

    pub(super) fn generic_system_endpoints(
        &self,
        implementation: &Declaration,
        bindings: &BTreeMap<String, syn::GenericArgument>,
    ) -> BTreeMap<String, BTreeSet<String>> {
        let mut systems: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (app, callback, arguments) in &implementation.system_arguments {
            if self
                .framework_handle(&implementation.namespace, app, &mut BTreeSet::new())
                .as_deref()
                != Some("App")
            {
                continue;
            }
            let Some(function) =
                self.function_reference(&implementation.namespace, callback, &mut BTreeSet::new())
            else {
                continue;
            };
            if !function.production || !function.private || function.generic_parameters.is_empty() {
                continue;
            }
            let Some(values) = self.type_bindings(
                &implementation.namespace,
                &function.generic_parameters,
                &function.generic_bindings,
                arguments,
                bindings,
            ) else {
                continue;
            };
            let mut references = References::default();
            for value in values.values() {
                references.visit_generic_argument(value);
            }
            let mut endpoints = self.parameter_endpoints(function);
            for path in references.paths {
                let Some(endpoint) =
                    self.resolve(&implementation.namespace, &path, &mut BTreeSet::new())
                else {
                    continue;
                };
                if !endpoint.ecs {
                    continue;
                }
                endpoints.insert(endpoint.key.clone());
            }
            for parameter in &function.field_types {
                let parameter = Bindings::apply(self, &function.namespace, &values, parameter);
                let outputs = self.job_output_components(&function.namespace, &parameter);
                if !outputs.is_empty() {
                    systems
                        .entry(function.key.clone())
                        .or_default()
                        .extend(outputs);
                }
            }
            for endpoint in endpoints {
                let endpoint = &self.entries[&endpoint];
                for parameter in &function.field_types {
                    let parameter = Bindings::apply(self, &function.namespace, &values, parameter);
                    if self.borrowed_type(
                        &function.namespace,
                        &parameter,
                        endpoint,
                        false,
                        false,
                        &mut BTreeSet::new(),
                    ) {
                        systems
                            .entry(function.key.clone())
                            .or_default()
                            .insert(endpoint.key.clone());
                        break;
                    }
                }
            }
        }
        systems
    }

    pub(super) fn resolve_components(&mut self) {
        let mut components = Vec::new();
        for entry in self.entries.values() {
            if !matches!(entry.kind, Kind::Struct | Kind::Enum) {
                continue;
            }
            let mut component = None;
            let mut macro_system_set = false;
            let mut macro_relation_target = None;
            for path in &entry.derive_paths {
                if self
                    .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("Component")
                {
                    component = Some(path.clone());
                    break;
                }
            }
            if component.is_none() {
                component = entry
                    .derive_paths
                    .iter()
                    .find(|path| path.rsplit("::").next() == Some("Component"))
                    .cloned();
            }
            if component.is_none() && self.vmux_macro_attr(entry, "component") {
                component = Some("bevy_ecs::component::Component".into());
            }
            if component.is_none() && self.vmux_macro_attr(entry, "relation") {
                component = Some("bevy_ecs::component::Component".into());
                macro_relation_target = self.relation_target_attr(entry);
            }
            if self.vmux_macro_attr(entry, "system_set") {
                macro_system_set = true;
            }
            components.push((
                entry.key.clone(),
                component,
                macro_system_set,
                macro_relation_target,
            ));
        }
        for (key, path, macro_system_set, macro_relation_target) in components {
            let entry = self.entries.get_mut(&key).unwrap();
            entry.ecs = entry.syntax_ecs || path.is_some() || macro_system_set;
            if macro_system_set {
                entry
                    .derive_paths
                    .insert("bevy_ecs::schedule::SystemSet".into());
            }
            if entry.relation_target.is_none() {
                entry.relation_target = macro_relation_target;
            }
            entry.component_path = path;
            entry.component_hooks = if entry.component_path.is_some() {
                entry.declared_hooks.clone()
            } else {
                BTreeSet::new()
            };
        }
    }

    pub(super) fn job_output_components(
        &self,
        namespace: &str,
        parameter: &Type,
    ) -> BTreeSet<String> {
        let Some(result) = self
            .entries
            .get("crates/sdk/vmux_job/src/lib.rs||struct:JobResult")
            .or_else(|| {
                self.entries
                    .get("crates/sdk/vmux_ecs/src/jobs.rs||struct:JobResult")
            })
        else {
            return BTreeSet::new();
        };
        if !result.ecs
            || !self.borrowed_type(
                namespace,
                parameter,
                result,
                false,
                false,
                &mut BTreeSet::new(),
            )
        {
            return BTreeSet::new();
        }
        let mut jobs = JobOutputs {
            inventory: self,
            namespace,
            jobs: BTreeSet::new(),
            visited: BTreeSet::new(),
            inside: false,
            direct: false,
        };
        jobs.visit_type(parameter);
        let mut outputs = BTreeSet::new();
        for (_, concrete) in jobs.jobs {
            let Ok(concrete) = syn::parse_str::<Type>(&concrete) else {
                continue;
            };
            if let Some((implementation, output)) = self.job_output(namespace, &concrete) {
                outputs.extend(self.job_output_values(
                    implementation,
                    &output,
                    &mut BTreeSet::new(),
                ));
            }
        }
        outputs
    }

    pub(super) fn job_output<'a>(
        &'a self,
        namespace: &str,
        value: &Type,
    ) -> Option<(&'a Declaration, Type)> {
        let (key, concrete) = self.concrete_job(namespace, value, &mut BTreeSet::new())?;
        let job = &self.entries[&key];
        let mut matched = None;
        for implementation in self.implementations(job) {
            if !implementation.production
                || !implementation
                    .implemented_trait
                    .as_ref()
                    .is_some_and(|interface| {
                        self.resolve(&implementation.namespace, interface, &mut BTreeSet::new())
                            .is_some_and(|interface| {
                                matches!(
                                    interface.key.as_str(),
                                    "crates/sdk/vmux_job/src/lib.rs||trait:Job"
                                        | "crates/sdk/vmux_ecs/src/jobs.rs||trait:Job"
                                )
                            })
                    })
            {
                continue;
            }
            let Some(pattern) = &implementation.implemented_type else {
                continue;
            };
            let mut bindings = BTreeMap::new();
            if !self.bind_type(
                &implementation.namespace,
                pattern,
                &concrete,
                &implementation.generic_bindings,
                &mut bindings,
            ) {
                continue;
            }
            if matched.is_some() {
                return None;
            }
            matched = Some((implementation, bindings));
        }
        let (implementation, mut bindings) = matched?;
        bindings.insert("Self".into(), syn::GenericArgument::Type(concrete));
        let output = implementation.associated_types.get("Output")?;
        let output = Bindings::apply(self, &implementation.namespace, &bindings, output);
        Some((implementation, output))
    }

    pub(super) fn job_output_values(
        &self,
        source: &Declaration,
        value: &Type,
        visiting: &mut BTreeSet<String>,
    ) -> BTreeSet<String> {
        let mut outputs = BTreeSet::new();
        let Type::Path(path) = value else {
            return outputs;
        };
        if path.qself.is_some() {
            return outputs;
        }
        let name = References::path(&path.path);
        if let Some(owner) = self.resolve(&source.namespace, &name, &mut BTreeSet::new()) {
            if !owner.production || owner.projection {
                return outputs;
            }
            if owner.component_path.as_deref().is_some_and(|path| {
                self.framework_handle(&owner.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("Component")
            }) {
                outputs.insert(owner.key.clone());
            } else if matches!(owner.kind, Kind::Alias)
                && visiting.insert(owner.key.clone())
                && owner.field_types.len() == 1
            {
                let arguments = References::arguments(&path.path);
                if let Some(bindings) = self.type_bindings(
                    &source.namespace,
                    &owner.generic_parameters,
                    &owner.generic_bindings,
                    &arguments,
                    &BTreeMap::new(),
                ) {
                    let value =
                        Bindings::apply(self, &owner.namespace, &bindings, &owner.field_types[0]);
                    outputs.extend(self.job_output_values(owner, &value, visiting));
                }
            }
            return outputs;
        }
        let option = self
            .framework_handle(&source.namespace, &name, &mut BTreeSet::new())
            .as_deref()
            == Some("Option");
        if !option && !self.standard_result(source, &name) {
            return outputs;
        }
        if let Some(segment) = path.path.segments.last()
            && let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments
        {
            for argument in &arguments.args {
                if let syn::GenericArgument::Type(value) = argument {
                    outputs.extend(self.job_output_values(source, value, &mut visiting.clone()));
                }
            }
        }
        outputs
    }

    pub(super) fn concrete_job(
        &self,
        namespace: &str,
        value: &Type,
        visiting: &mut BTreeSet<String>,
    ) -> Option<(String, Type)> {
        let value = Bindings::apply(self, namespace, &BTreeMap::new(), value);
        let Type::Path(path) = &value else {
            return None;
        };
        if path.qself.is_some() {
            return None;
        }
        let owner = self.resolve(
            namespace,
            &References::path(&path.path),
            &mut BTreeSet::new(),
        )?;
        if !owner.production {
            return None;
        }
        if !matches!(owner.kind, Kind::Alias) {
            return Some((owner.key.clone(), value));
        }
        if !visiting.insert(owner.key.clone()) || owner.field_types.len() != 1 {
            return None;
        }
        let arguments = References::arguments(&path.path);
        let bindings = self.type_bindings(
            namespace,
            &owner.generic_parameters,
            &owner.generic_bindings,
            &arguments,
            &BTreeMap::new(),
        )?;
        let value = Bindings::apply(self, &owner.namespace, &bindings, &owner.field_types[0]);
        self.concrete_job(&owner.namespace, &value, visiting)
    }

    pub(super) fn parameter_endpoints(&self, function: &Declaration) -> BTreeSet<String> {
        let mut endpoints = BTreeSet::new();
        let mut pending = Vec::new();
        for path in &function.field_paths {
            if !function
                .generic_bindings
                .contains(path.split("::").next().unwrap())
            {
                pending.push((function.namespace.clone(), path.clone()));
            }
        }
        let mut visited = BTreeSet::new();
        while let Some((namespace, path)) = pending.pop() {
            let Some(entry) = self.resolve(&namespace, &path, &mut BTreeSet::new()) else {
                continue;
            };
            if entry.ecs {
                endpoints.insert(entry.key.clone());
            }
            if (entry.parameter || matches!(entry.kind, Kind::Alias))
                && visited.insert(entry.key.clone())
            {
                for path in &entry.field_paths {
                    if !entry
                        .generic_bindings
                        .contains(path.split("::").next().unwrap())
                    {
                        pending.push((entry.namespace.clone(), path.clone()));
                    }
                }
            }
        }
        endpoints
    }
}
