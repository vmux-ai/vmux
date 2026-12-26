use super::*;
use std::collections::{BTreeMap, BTreeSet};
use syn::Type;
use syn::ext::IdentExt;

impl Inventory {
    pub(super) fn framework_handle(
        &self,
        namespace: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<String> {
        if !visiting.is_empty() {
            return self.framework_handle_uncached(namespace, reference, visiting);
        }
        let key = (namespace.to_string(), reference.to_string());
        if let Some(cached) = self.framework_handle_cache.borrow().get(&key) {
            return cached.clone();
        }
        let resolved = self.framework_handle_uncached(namespace, reference, visiting);
        self.framework_handle_cache
            .borrow_mut()
            .insert(key, resolved.clone());
        resolved
    }

    pub(super) fn framework_handle_uncached(
        &self,
        namespace: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<String> {
        if !visiting.insert(format!("handle:{namespace}|{reference}"))
            || self
                .resolve(namespace, reference, &mut BTreeSet::new())
                .is_some()
        {
            return None;
        }
        let parts = reference.split("::").collect::<Vec<_>>();
        if parts.len() > 1 {
            let root = self.root_binding(namespace, parts[0])?;
            if !self.external_root(namespace, parts[0]) {
                return None;
            }
            let suffix = parts[1..].join("::");
            let canonical = format!("{root}::{suffix}");
            let (prefix, name) = canonical.rsplit_once("::")?;
            let valid = match name {
                "component" => matches!(prefix, "dioxus" | "dioxus::prelude" | "dioxus_core_macro"),
                "Props" => matches!(
                    prefix,
                    "dioxus"
                        | "dioxus::prelude"
                        | "dioxus_core"
                        | "dioxus_core::prelude"
                        | "dioxus_core_macro"
                ),
                "server" => matches!(
                    prefix,
                    "dioxus"
                        | "dioxus::prelude"
                        | "dioxus::server"
                        | "dioxus_fullstack"
                        | "dioxus_fullstack::prelude"
                        | "dioxus_server"
                ),
                "Routable" => matches!(
                    prefix,
                    "dioxus" | "dioxus::prelude" | "dioxus_router" | "dioxus::router"
                ),
                "LaunchBuilder" => matches!(prefix, "dioxus" | "dioxus::prelude"),
                "App" | "Plugin" | "PluginGroup" => matches!(
                    prefix,
                    "bevy_app" | "bevy_app::prelude" | "bevy::app" | "bevy::prelude"
                ),
                "Query" | "Single" | "Populated" | "If" | "Res" | "ResMut" | "NonSend"
                | "NonSendMut" | "ParamSet" | "SystemParam" | "SystemState" | "Command" => {
                    matches!(
                        prefix,
                        "bevy_ecs::system"
                            | "bevy_ecs::prelude"
                            | "bevy::ecs::system"
                            | "bevy::ecs::prelude"
                            | "bevy::prelude"
                    )
                }
                "Component" => matches!(
                    prefix,
                    "bevy_ecs::component"
                        | "bevy_ecs::prelude"
                        | "bevy_ecs_macros"
                        | "bevy::ecs::component"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "Bundle" => matches!(
                    prefix,
                    "bevy_ecs::bundle"
                        | "bevy_ecs::prelude"
                        | "bevy_ecs_macros"
                        | "bevy::ecs::bundle"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "Event" | "EntityEvent" => matches!(
                    prefix,
                    "bevy_ecs::event"
                        | "bevy_ecs::prelude"
                        | "bevy_ecs_macros"
                        | "bevy::ecs::event"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "World" | "EntityWorldMut" => matches!(
                    prefix,
                    "bevy_ecs::world"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::world"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "Commands" | "EntityCommands" => matches!(
                    prefix,
                    "bevy_ecs::system"
                        | "bevy_ecs::system::commands"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::system"
                        | "bevy::ecs::system::commands"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "SystemSet" | "ScheduleLabel" | "Schedule" => matches!(
                    prefix,
                    "bevy_ecs::schedule"
                        | "bevy_ecs::prelude"
                        | "bevy_ecs_macros"
                        | "bevy::ecs::schedule"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "States"
                | "SubStates"
                | "ComputedStates"
                | "FreelyMutableState"
                | "State"
                | "NextState"
                | "PreviousState"
                | "OnEnter"
                | "OnExit"
                | "OnTransition"
                | "StateTransition"
                | "StateTransitionEvent"
                | "StateSet"
                | "in_state"
                | "state_changed"
                | "state_exists"
                | "DespawnOnExit"
                | "DespawnOnEnter"
                | "DespawnWhen"
                | "DisableOnExit"
                | "DisableOnEnter"
                | "DisableWhen"
                | "EnableOnExit"
                | "EnableOnEnter"
                | "EnableWhen"
                | "StatesPlugin" => matches!(
                    prefix,
                    "bevy_state::state"
                        | "bevy_state::condition"
                        | "bevy_state::state_scoped"
                        | "bevy_state::app"
                        | "bevy_state::prelude"
                        | "bevy_state_macros"
                        | "bevy::state::state"
                        | "bevy::state::condition"
                        | "bevy::state::state_scoped"
                        | "bevy::state::app"
                        | "bevy::state::prelude"
                        | "bevy::prelude"
                ),
                "ApplyDeferred" => matches!(
                    prefix,
                    "bevy_ecs::schedule"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::schedule"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "save_on" | "save_on_default_event" => {
                    matches!(prefix, "moonshine_save::prelude" | "moonshine_save::save")
                }
                "load_on" | "load_on_default_event" => {
                    matches!(prefix, "moonshine_save::prelude" | "moonshine_save::load")
                }
                "On" => matches!(
                    prefix,
                    "bevy_ecs::observer"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::observer"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "MessageReader" | "PopulatedMessageReader" | "MessageWriter" | "MessageMutator" => {
                    matches!(
                        prefix,
                        "bevy_ecs::message"
                            | "bevy_ecs::prelude"
                            | "bevy::ecs::message"
                            | "bevy::ecs::prelude"
                            | "bevy::prelude"
                    )
                }
                "With" | "Without" | "Added" | "Changed" | "Allow" | "Or" | "Has" | "QueryData"
                | "QueryFilter" => matches!(
                    prefix,
                    "bevy_ecs::query"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::query"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "Disabled" => matches!(
                    prefix,
                    "bevy_ecs::entity_disabling" | "bevy::ecs::entity_disabling"
                ),
                "Discard" => matches!(
                    prefix,
                    "bevy_ecs::lifecycle"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::lifecycle"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "Entity" => matches!(
                    prefix,
                    "bevy_ecs::entity"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::entity"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "ChildOf" | "Children" => matches!(
                    prefix,
                    "bevy_ecs::hierarchy"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::hierarchy"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "Name" | "NameOrEntity" => matches!(
                    prefix,
                    "bevy_ecs::name"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::name"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "Transform" => matches!(
                    prefix,
                    "bevy_transform::components"
                        | "bevy_transform::prelude"
                        | "bevy::transform::components"
                        | "bevy::transform::prelude"
                        | "bevy::prelude"
                ),
                "Reflect" => matches!(
                    prefix,
                    "bevy_reflect"
                        | "bevy_reflect::prelude"
                        | "bevy::reflect"
                        | "bevy::reflect::prelude"
                        | "bevy::prelude"
                ),
                "Ref" | "Mut" | "ContiguousRef" | "ContiguousMut" => matches!(
                    prefix,
                    "bevy_ecs::change_detection"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::change_detection"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
                ),
                "Option" => matches!(
                    prefix,
                    "std::option" | "core::option" | "std::prelude::v1" | "core::prelude::v1"
                ),
                _ => false,
            };
            return valid.then(|| name.to_string());
        }
        let mut found = None;
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if let Some(imports) = self.imports.get(current) {
                if imports.ambiguous.contains(reference)
                    || imports.modules.contains(reference)
                    || imports.opaque_modules.contains(reference)
                {
                    return None;
                }
                if let Some(target) = imports.aliases.get(reference) {
                    return self.framework_handle(current, target, visiting);
                }
                if Self::framework_handle_name(reference) {
                    for prefix in &imports.globs {
                        let target = format!("{prefix}::{reference}");
                        if let Some(kind) =
                            self.framework_handle(current, &target, &mut visiting.clone())
                        {
                            if found.as_ref().is_some_and(|existing| *existing != kind) {
                                return None;
                            }
                            found = Some(kind);
                        } else if !matches!(
                            prefix.as_str(),
                            "bevy::prelude"
                                | "bevy::ecs::prelude"
                                | "bevy::state::prelude"
                                | "bevy_ecs::prelude"
                                | "bevy_app::prelude"
                                | "bevy_state::prelude"
                                | "moonshine_save::prelude"
                                | "dioxus::prelude"
                        ) && !self.local_glob_free_of(
                            current,
                            prefix,
                            reference,
                            &mut BTreeSet::new(),
                        ) {
                            if reference == "Option"
                                && !self.local_binding(namespace, "Option")
                                && self
                                    .glob_namespace(current, prefix, &mut BTreeSet::new())
                                    .is_some()
                            {
                                continue;
                            }
                            return None;
                        }
                    }
                }
            }
            if found.is_some() {
                return found;
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        if found.is_none() && reference == "Option" && !self.local_binding(namespace, "Option") {
            return Some("Option".into());
        }
        found
    }

    pub(super) fn framework_handle_name(name: &str) -> bool {
        matches!(
            name,
            "component"
                | "Props"
                | "server"
                | "Routable"
                | "LaunchBuilder"
                | "App"
                | "Plugin"
                | "PluginGroup"
                | "Query"
                | "Single"
                | "Populated"
                | "If"
                | "Res"
                | "ResMut"
                | "NonSend"
                | "NonSendMut"
                | "ParamSet"
                | "SystemParam"
                | "SystemState"
                | "Component"
                | "Bundle"
                | "Event"
                | "EntityEvent"
                | "World"
                | "EntityWorldMut"
                | "Commands"
                | "Command"
                | "EntityCommands"
                | "SystemSet"
                | "ScheduleLabel"
                | "Schedule"
                | "States"
                | "SubStates"
                | "ComputedStates"
                | "FreelyMutableState"
                | "State"
                | "NextState"
                | "PreviousState"
                | "OnEnter"
                | "OnExit"
                | "OnTransition"
                | "StateTransition"
                | "StateTransitionEvent"
                | "StateSet"
                | "in_state"
                | "state_changed"
                | "state_exists"
                | "DespawnOnExit"
                | "DespawnOnEnter"
                | "DespawnWhen"
                | "DisableOnExit"
                | "DisableOnEnter"
                | "DisableWhen"
                | "EnableOnExit"
                | "EnableOnEnter"
                | "EnableWhen"
                | "StatesPlugin"
                | "ApplyDeferred"
                | "save_on"
                | "load_on"
                | "save_on_default_event"
                | "load_on_default_event"
                | "On"
                | "MessageReader"
                | "PopulatedMessageReader"
                | "MessageWriter"
                | "MessageMutator"
                | "With"
                | "Without"
                | "Added"
                | "Changed"
                | "Allow"
                | "Or"
                | "Has"
                | "QueryData"
                | "QueryFilter"
                | "Disabled"
                | "Discard"
                | "Entity"
                | "ChildOf"
                | "Children"
                | "Name"
                | "NameOrEntity"
                | "Transform"
                | "Reflect"
                | "ContiguousRef"
                | "ContiguousMut"
                | "Ref"
                | "Mut"
                | "Option"
        )
    }

    pub(super) fn resolve_glob_module(&self, namespace: &str, prefix: &str) -> Option<String> {
        if let Some(module) = self.glob_namespace(namespace, prefix, &mut BTreeSet::new()) {
            return Some(module);
        }
        let normalized = Self::normalize_relative_path(namespace, prefix);
        let mut parts = normalized.split("::");
        let first = parts.next()?;
        if !self.roots.contains(first) || self.is_root_shadowed(first) {
            return None;
        }
        let mut current = first.to_string();
        for part in parts {
            let imports = self.imports.get(&current)?;
            if imports.ambiguous.contains(part) || imports.opaque_modules.contains(part) {
                return None;
            }
            if imports.modules.contains(part) {
                current = format!("{current}::{part}");
            } else {
                let target = imports.pub_aliases.get(part)?;
                current = Self::normalize_relative_path(&current, target);
            }
        }
        Some(current)
    }

    pub(super) fn local_glob_free_of(
        &self,
        namespace: &str,
        prefix: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let Some(module) = self.resolve_glob_module(namespace, prefix) else {
            return false;
        };
        if !visiting.insert(module.clone()) {
            return false;
        }
        let symbol = format!("{module}::{reference}");
        if self.symbols.contains_key(&symbol) || self.functions.contains_key(&symbol) {
            return false;
        }
        let Some(imports) = self.imports.get(&module) else {
            return true;
        };
        if imports.ambiguous.contains(reference)
            || imports.modules.contains(reference)
            || imports.opaque_modules.contains(reference)
            || imports.pub_aliases.contains_key(reference)
        {
            return false;
        }
        for nested in &imports.pub_globs {
            if !self.local_glob_free_of(&module, nested, reference, visiting) {
                return false;
            }
        }
        true
    }

    pub(super) fn borrowed_type(
        &self,
        namespace: &str,
        value: &Type,
        endpoint: &Declaration,
        inside: bool,
        direct: bool,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        match value {
            Type::Reference(value) => {
                self.borrowed_type(namespace, &value.elem, endpoint, inside, inside, visiting)
            }
            Type::Paren(value) => {
                self.borrowed_type(namespace, &value.elem, endpoint, inside, direct, visiting)
            }
            Type::Group(value) => {
                self.borrowed_type(namespace, &value.elem, endpoint, inside, direct, visiting)
            }
            Type::Tuple(value) => value.elems.iter().any(|value| {
                self.borrowed_type(
                    namespace,
                    value,
                    endpoint,
                    inside,
                    direct,
                    &mut visiting.clone(),
                )
            }),
            Type::Path(value) if value.qself.is_none() => {
                let reference = value
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.unraw().to_string())
                    .collect::<Vec<_>>()
                    .join("::");
                if let Some(entry) = self.resolve(namespace, &reference, &mut BTreeSet::new()) {
                    if let Some((parent, _, item)) = &entry.generated_query
                        && (self.query_used_keys.contains(parent)
                            || !entry.production && self.fixture_query_used_keys.contains(parent))
                    {
                        let Some(fields) = self.generated_field_types(namespace, value, entry)
                        else {
                            return false;
                        };
                        return fields.iter().any(|field| {
                            self.borrowed_type(
                                &entry.namespace,
                                field,
                                endpoint,
                                inside || *item,
                                direct,
                                &mut visiting.clone(),
                            )
                        });
                    }
                    if inside && direct && entry.key == endpoint.key {
                        return true;
                    }
                    let parameter = entry.parameter
                        && entry
                            .parameter_path
                            .as_deref()
                            .and_then(|path| {
                                self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                            })
                            .is_some_and(|kind| {
                                matches!(kind.as_str(), "SystemParam" | "QueryData" | "QueryFilter")
                            });
                    if (parameter || matches!(entry.kind, Kind::Alias))
                        && self.used(entry)
                        && entry.production
                        && visiting.insert(entry.key.clone())
                    {
                        let arguments = References::arguments(&value.path);
                        let Some(bindings) = self.type_bindings(
                            namespace,
                            &entry.generic_parameters,
                            &entry.generic_bindings,
                            &arguments,
                            &BTreeMap::new(),
                        ) else {
                            return false;
                        };
                        return entry.field_types.iter().any(|value| {
                            let value = Bindings::apply(self, &entry.namespace, &bindings, value);
                            self.borrowed_type(
                                &entry.namespace,
                                &value,
                                endpoint,
                                inside,
                                direct,
                                &mut visiting.clone(),
                            )
                        });
                    }
                    return false;
                }
                let Some(handle) =
                    self.framework_handle(namespace, &reference, &mut BTreeSet::new())
                else {
                    return false;
                };
                let allowed = match handle.as_str() {
                    "Query" | "Single" | "Res" | "ResMut" | "NonSend" | "NonSendMut" | "On"
                    | "SystemState" | "MessageReader" | "MessageWriter" | "MessageMutator" => true,
                    "With" | "Without" | "Added" | "Changed" | "Or" | "Has" | "Ref" | "Mut" => {
                        inside
                    }
                    "Option" => inside,
                    "ParamSet" => false,
                    _ => return false,
                };
                if !allowed && handle != "ParamSet" {
                    return false;
                }
                let Some(segment) = value.path.segments.last() else {
                    return false;
                };
                let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
                    return false;
                };
                let component = if handle == "Option" {
                    direct
                } else {
                    !matches!(
                        handle.as_str(),
                        "Query" | "Single" | "ParamSet" | "SystemState"
                    )
                };
                for argument in &arguments.args {
                    let syn::GenericArgument::Type(value) = argument else {
                        continue;
                    };
                    if self.borrowed_type(
                        namespace,
                        value,
                        endpoint,
                        allowed,
                        component,
                        &mut visiting.clone(),
                    ) {
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn borrowed_endpoint(&self, source: &Declaration, endpoint: &Declaration) -> bool {
        if self
            .instantiated_systems
            .get(&source.key)
            .is_some_and(|values| values.contains(&endpoint.key))
        {
            return true;
        }
        self.direct_endpoint(source, endpoint)
    }

    pub(super) fn states_for_function(&self, function_key: &str) -> Vec<[String; 3]> {
        if let Some(index) = self.states_by_function.borrow().as_ref() {
            return index.get(function_key).cloned().unwrap_or_default();
        }
        let mut index: BTreeMap<String, Vec<[String; 3]>> = BTreeMap::new();
        for usage in self.usage.values() {
            for (function, namespace, state, reference) in &usage.states {
                if let Some(entry) = self.resolve_function(function, &mut BTreeSet::new()) {
                    index.entry(entry.key.clone()).or_default().push([
                        namespace.clone(),
                        state.clone(),
                        reference.clone(),
                    ]);
                }
            }
        }
        let result = index.get(function_key).cloned().unwrap_or_default();
        *self.states_by_function.borrow_mut() = Some(index);
        result
    }

    pub(super) fn direct_endpoint(&self, source: &Declaration, endpoint: &Declaration) -> bool {
        for value in &source.field_types {
            if self.borrowed_type(
                &source.namespace,
                value,
                endpoint,
                false,
                false,
                &mut BTreeSet::new(),
            ) {
                return true;
            }
        }
        if matches!(source.kind, Kind::Function) && self.registered_keys.contains(&source.key) {
            for [namespace, state, reference] in self.states_for_function(&source.key) {
                if !self.system_state(&namespace, &state, &mut BTreeSet::new()) {
                    continue;
                }
                let Some(parameter) = self.resolve(&namespace, &reference, &mut BTreeSet::new())
                else {
                    continue;
                };
                if !parameter.parameter
                    || !parameter.production
                    || !self.used(parameter)
                    || parameter
                        .parameter_path
                        .as_deref()
                        .and_then(|path| {
                            self.framework_handle(&parameter.namespace, path, &mut BTreeSet::new())
                        })
                        .as_deref()
                        != Some("SystemParam")
                {
                    continue;
                }
                for value in &parameter.field_types {
                    if self.borrowed_type(
                        &parameter.namespace,
                        value,
                        endpoint,
                        false,
                        false,
                        &mut BTreeSet::new(),
                    ) {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(super) fn system_state(
        &self,
        namespace: &str,
        path: &str,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !visiting.insert(format!("{namespace}|{path}"))
            || self
                .resolve(namespace, path, &mut BTreeSet::new())
                .is_some()
        {
            return false;
        }
        if matches!(
            path,
            "bevy_ecs::system::SystemState"
                | "bevy::ecs::system::SystemState"
                | "bevy::prelude::SystemState"
        ) {
            let root = path.split("::").next().unwrap();
            return self.root_binding(namespace, root).as_deref() == Some(root)
                && self.external_root(namespace, root);
        }
        if path.contains("::") {
            return false;
        }
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if let Some(imports) = self.imports.get(current) {
                if imports.ambiguous.contains(path) || imports.opaque_modules.contains(path) {
                    return false;
                }
                if let Some(target) = imports.aliases.get(path) {
                    return self.system_state(current, target, visiting);
                }
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        false
    }
}
