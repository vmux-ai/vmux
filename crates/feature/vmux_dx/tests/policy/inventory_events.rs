use super::*;
use std::collections::{BTreeMap, BTreeSet};
use syn::parse::Parser;
use syn::visit::Visit;
use syn::{Item, Type};

impl Inventory {
    pub(super) fn concrete_interface_fields(
        &self,
        caller: &Declaration,
        value: &Type,
        production: bool,
        records: &mut BTreeMap<String, Vec<(bool, Vec<Type>)>>,
        visited: &mut BTreeSet<String>,
    ) {
        let Type::Path(path) = value else {
            if let Type::Tuple(value) = value {
                for field in &value.elems {
                    self.concrete_interface_fields(caller, field, production, records, visited);
                }
            }
            return;
        };
        let Some(owner) = self.resolve(
            &caller.namespace,
            &References::path(&path.path),
            &mut BTreeSet::new(),
        ) else {
            for argument in References::arguments(&path.path) {
                if let Ok(field) = syn::parse_str::<Type>(&argument) {
                    self.concrete_interface_fields(caller, &field, production, records, visited);
                }
            }
            return;
        };
        if !visited.insert(owner.key.clone()) {
            return;
        }
        if matches!(owner.kind, Kind::Alias) {
            if let Some(value) = self.query_alias(caller, path, owner) {
                self.concrete_interface_fields(owner, &value, production, records, visited);
            }
            visited.remove(&owner.key);
            return;
        }
        if owner.bundle_derive.is_none()
            && self.event_interface(owner).is_none()
            && !self.query_component(caller, value)
        {
            visited.remove(&owner.key);
            return;
        }
        let Some(bindings) = self.type_bindings(
            &caller.namespace,
            &owner.generic_parameters,
            &owner.generic_bindings,
            &References::arguments(&path.path),
            &BTreeMap::new(),
        ) else {
            return;
        };
        let mut fields = Vec::new();
        for field in &owner.field_types {
            let field = Bindings::apply(self, &owner.namespace, &bindings, field);
            self.concrete_interface_fields(owner, &field, production, records, visited);
            fields.push(field);
        }
        records
            .entry(owner.key.clone())
            .or_default()
            .push((production, fields));
        visited.remove(&owner.key);
    }

    pub(super) fn canonical_interface_fields(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visited: &mut BTreeSet<String>,
    ) -> bool {
        let Some(instances) = self.interface_fields.get(&entry.key) else {
            return false;
        };
        let mut matched = false;
        for (production, fields) in instances {
            if *production != entry.production {
                continue;
            }
            matched = true;
            let mut references = References::default();
            for field in fields {
                if !self.phantom_marker_type(&entry.namespace, field, &mut BTreeSet::new()) {
                    references.visit_type(field);
                }
            }
            if references.local || references.dynamic || references.opaque {
                return false;
            }
            for path in references.paths {
                if entry
                    .generic_bindings
                    .contains(path.split("::").next().unwrap())
                {
                    return false;
                }
                if let Some(owner) = self
                    .resolve(&entry.namespace, &path, &mut BTreeSet::new())
                    .or_else(|| self.resolve_direct_import_symbol(&entry.namespace, &path))
                {
                    if entry.production && !owner.production
                        || !self.canonical(owner, policy, &mut visited.clone())
                    {
                        return false;
                    }
                    if !owner.generic_bindings.is_empty()
                        && owner.component_path.is_some()
                        && !self.canonical_interface_fields(owner, policy, &mut visited.clone())
                    {
                        return false;
                    }
                } else if self.names.contains_key(path.rsplit("::").next().unwrap())
                    && !self.standard_result(entry, &path)
                    && !self.external_type(entry, &path)
                {
                    return false;
                }
            }
        }
        matched
    }

    pub(super) fn event_interface(&self, entry: &Declaration) -> Option<bool> {
        let Some(Item::Struct(value)) = &entry.syntax else {
            return None;
        };
        let mut entity = None;
        for path in &entry.derive_paths {
            match self
                .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                .as_deref()
            {
                Some("EntityEvent") => entity = Some(true),
                Some("Event") if entity.is_none() => entity = Some(false),
                _ => {}
            }
        }
        let entity = entity?;
        for attribute in Declarations::metadata(&value.attrs, false) {
            if !matches!(
                attribute
                    .path()
                    .get_ident()
                    .map(|value| value.to_string())
                    .as_deref(),
                Some("event" | "entity_event")
            ) {
                continue;
            }
            let syn::Meta::List(list) = attribute else {
                return None;
            };
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            for option in parser.parse2(list.tokens).ok()? {
                match option {
                    syn::Meta::Path(path)
                        if entity
                            && matches!(
                                path.get_ident().map(|value| value.to_string()).as_deref(),
                                Some("propagate" | "auto_propagate")
                            ) => {}
                    _ => return None,
                }
            }
        }
        if !entity {
            return Some(false);
        }
        let field = match &value.fields {
            syn::Fields::Named(fields) => fields.named.iter().find(|field| {
                field.ident.as_ref().is_some_and(|name| name == "entity")
                    || field
                        .attrs
                        .iter()
                        .any(|attribute| attribute.path().is_ident("event_target"))
            }),
            syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => fields.unnamed.first(),
            syn::Fields::Unnamed(fields) => fields.unnamed.iter().find(|field| {
                field
                    .attrs
                    .iter()
                    .any(|attribute| attribute.path().is_ident("event_target"))
            }),
            _ => None,
        }?;
        let Type::Path(value) = &field.ty else {
            return None;
        };
        (self
            .framework_handle(
                &entry.namespace,
                &References::path(&value.path),
                &mut BTreeSet::new(),
            )
            .as_deref()
            == Some("Entity"))
        .then_some(true)
    }

    pub(super) fn event_trait_interface(
        &self,
        entry: &Declaration,
        visited: &mut BTreeSet<String>,
    ) -> Option<bool> {
        if !visited.insert(entry.key.clone()) {
            return None;
        }
        let Some(Item::Trait(value)) = &entry.syntax else {
            return None;
        };
        let mut result = None;
        for bound in &value.supertraits {
            let syn::TypeParamBound::Trait(bound) = bound else {
                continue;
            };
            let path = References::path(&bound.path);
            let kind = match self
                .framework_handle(&entry.namespace, &path, &mut BTreeSet::new())
                .as_deref()
            {
                Some("EntityEvent") => Some(true),
                Some("Event") => Some(false),
                _ => self
                    .resolve(&entry.namespace, &path, &mut BTreeSet::new())
                    .and_then(|entry| self.event_trait_interface(entry, visited)),
            };
            if kind == Some(true) || result.is_none() {
                result = kind;
            }
        }
        visited.remove(&entry.key);
        result
    }

    pub(super) fn event_fields(
        &self,
        caller: &Declaration,
        value: &Type,
        visited: &mut BTreeSet<String>,
    ) -> Option<BTreeSet<String>> {
        if let Type::Tuple(value) = value {
            let mut fields = BTreeSet::new();
            for value in &value.elems {
                fields.extend(
                    self.event_fields(caller, value, visited)
                        .unwrap_or_default(),
                );
            }
            return Some(fields);
        }
        let Type::Path(value) = value else {
            return None;
        };
        if value.qself.is_some() {
            return None;
        }
        if self
            .framework_handle(
                &caller.namespace,
                &References::path(&value.path),
                &mut BTreeSet::new(),
            )
            .as_deref()
            == Some("Option")
        {
            let arguments = References::arguments(&value.path);
            return self.event_fields(
                caller,
                &syn::parse_str::<Type>(arguments.first()?).ok()?,
                visited,
            );
        }
        let owner = self.resolve(
            &caller.namespace,
            &References::path(&value.path),
            &mut BTreeSet::new(),
        )?;
        if !visited.insert(owner.key.clone()) {
            return None;
        }
        if matches!(owner.kind, Kind::Alias) {
            let value = self.query_alias(caller, value, owner)?;
            let mut fields = self.event_fields(owner, &value, visited)?;
            fields.insert(owner.key.clone());
            visited.remove(&owner.key);
            return Some(fields);
        }
        self.event_interface(owner)?;
        let bindings = self.type_bindings(
            &caller.namespace,
            &owner.generic_parameters,
            &owner.generic_bindings,
            &References::arguments(&value.path),
            &BTreeMap::new(),
        )?;
        let mut fields = BTreeSet::from([owner.key.clone()]);
        for field in &owner.field_types {
            let field = Bindings::apply(self, &owner.namespace, &bindings, field);
            if let Some(nested) = self.event_fields(owner, &field, visited) {
                fields.extend(nested);
            }
        }
        visited.remove(&owner.key);
        Some(fields)
    }

    pub(super) fn event_parameter(
        &self,
        caller: &Declaration,
        value: &Type,
        visited: &mut BTreeSet<String>,
    ) -> Option<BTreeSet<String>> {
        match value {
            Type::Tuple(value) => {
                let mut fields = BTreeSet::new();
                for field in &value.elems {
                    fields.extend(
                        self.event_parameter(caller, field, visited)
                            .unwrap_or_default(),
                    );
                }
                Some(fields)
            }
            Type::Path(value) if value.qself.is_none() => {
                let name = References::path(&value.path);
                let handle = self.framework_handle(&caller.namespace, &name, &mut BTreeSet::new());
                if handle.as_deref() == Some("On") {
                    let arguments = References::arguments(&value.path);
                    let event = syn::parse_str::<Type>(arguments.first()?).ok()?;
                    return self.event_fields(caller, &event, &mut BTreeSet::new());
                }
                if handle.as_deref() == Some("Option") {
                    let arguments = References::arguments(&value.path);
                    return self.event_parameter(
                        caller,
                        &syn::parse_str::<Type>(arguments.first()?).ok()?,
                        visited,
                    );
                }
                let owner = self.resolve(&caller.namespace, &name, &mut BTreeSet::new())?;
                if !visited.insert(owner.key.clone()) {
                    return None;
                }
                if matches!(owner.kind, Kind::Alias) {
                    let field = self.query_alias(caller, value, owner)?;
                    let fields = self.event_parameter(owner, &field, visited);
                    visited.remove(&owner.key);
                    return fields;
                }
                None
            }
            _ => None,
        }
    }

    pub(super) fn event_parameter_fields(
        &self,
        caller: &Declaration,
        value: &Type,
        production: bool,
        records: &mut BTreeMap<String, Vec<(bool, Vec<Type>)>>,
    ) {
        let Type::Path(value) = value else {
            if let Type::Tuple(value) = value {
                for field in &value.elems {
                    self.event_parameter_fields(caller, field, production, records);
                }
            }
            return;
        };
        let name = References::path(&value.path);
        let handle = self.framework_handle(&caller.namespace, &name, &mut BTreeSet::new());
        if matches!(handle.as_deref(), Some("On" | "Option")) {
            let arguments = References::arguments(&value.path);
            let Some(field) = arguments
                .first()
                .and_then(|value| syn::parse_str::<Type>(value).ok())
            else {
                return;
            };
            if handle.as_deref() == Some("On") {
                self.concrete_interface_fields(
                    caller,
                    &field,
                    production,
                    records,
                    &mut BTreeSet::new(),
                );
            } else {
                self.event_parameter_fields(caller, &field, production, records);
            }
        } else if let Some(owner) = self.resolve(&caller.namespace, &name, &mut BTreeSet::new())
            && matches!(owner.kind, Kind::Alias)
            && let Some(field) = self.query_alias(caller, value, owner)
        {
            self.event_parameter_fields(owner, &field, production, records);
        }
    }

    pub(super) fn event_callback_query(
        &self,
        function: &Declaration,
        bindings: &BTreeMap<String, syn::GenericArgument>,
    ) -> bool {
        let mut references = References {
            parameter_inventory: Some(self),
            parameter_namespace: &function.namespace,
            valid: true,
            ..Default::default()
        };
        for field in &function.field_types {
            let value = Bindings::apply(self, &function.namespace, bindings, field);
            references.visit_type(&value);
        }
        !references.invalid_query
    }

    pub(super) fn resolve_event_usage(&mut self) {
        let mut production = BTreeSet::new();
        let mut fixtures = BTreeSet::new();
        let mut instances = Vec::new();
        let mut records = BTreeMap::new();
        for implementation in self.entries.values() {
            if !implementation.plugin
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
            for registration in &implementation.registrations {
                if !registration.observer
                    || self
                        .framework_handle(
                            &implementation.namespace,
                            &registration.app,
                            &mut BTreeSet::new(),
                        )
                        .as_deref()
                        != Some("App")
                {
                    continue;
                }
                let Some(function) = self.function_reference(
                    &implementation.namespace,
                    &registration.callback,
                    &mut BTreeSet::new(),
                ) else {
                    continue;
                };
                if !function.private || registration.production && !function.production {
                    continue;
                }
                let Some(bindings) = self.observer_bindings(implementation, function, registration)
                else {
                    continue;
                };
                if !self.event_bounds(function, &bindings, registration.production)
                    || !self.event_callback_query(function, &bindings)
                {
                    continue;
                }
                let mut fields = BTreeSet::new();
                let mut concrete = BTreeMap::new();
                if !self.event_callback_fields(
                    function,
                    &bindings,
                    registration.production,
                    &mut fields,
                    &mut concrete,
                ) {
                    continue;
                }
                if registration.production && fields.iter().any(|key| !self.entries[key].production)
                {
                    continue;
                }
                if registration.production {
                    production.extend(fields);
                } else {
                    fixtures.extend(fields);
                }
                for (key, fields) in concrete {
                    records.entry(key).or_insert_with(Vec::new).extend(fields);
                }
                instances.push((function.key.clone(), registration.production, bindings));
            }
        }
        for key in production.iter().chain(&fixtures) {
            if self.event_interface(&self.entries[key]).is_some() {
                self.entries.get_mut(key).unwrap().ecs = true;
            }
        }
        self.event_used_keys = production;
        self.fixture_event_used_keys = fixtures;
        self.used_keys.extend(self.event_used_keys.iter().cloned());
        self.fixture_used_keys
            .extend(self.fixture_event_used_keys.iter().cloned());
        self.event_instantiations = instances;
        for (key, fields) in records {
            self.interface_fields.entry(key).or_default().extend(fields);
        }
    }

    pub(super) fn observer_bindings(
        &self,
        caller: &Declaration,
        function: &Declaration,
        registration: &Registration,
    ) -> Option<BTreeMap<String, syn::GenericArgument>> {
        for argument in &registration.arguments {
            let value = syn::parse_str::<syn::GenericArgument>(argument).ok()?;
            let mut references = References::default();
            references.visit_generic_argument(&value);
            if references.paths.iter().any(|path| {
                caller
                    .generic_bindings
                    .contains(path.split("::").next().unwrap())
            }) {
                return None;
            }
        }
        self.type_bindings(
            &caller.namespace,
            &function.generic_parameters,
            &function.generic_bindings,
            &registration.arguments,
            &BTreeMap::new(),
        )
    }

    pub(super) fn event_callback_fields(
        &self,
        function: &Declaration,
        bindings: &BTreeMap<String, syn::GenericArgument>,
        production: bool,
        fields: &mut BTreeSet<String>,
        records: &mut BTreeMap<String, Vec<(bool, Vec<Type>)>>,
    ) -> bool {
        for parameter in &function.field_types {
            let value = Bindings::apply(self, &function.namespace, bindings, parameter);
            fields.extend(
                self.event_parameter(function, &value, &mut BTreeSet::new())
                    .unwrap_or_default(),
            );
            self.event_parameter_fields(function, &value, production, records);
        }
        if fields.is_empty() {
            return false;
        }
        for (key, instances) in records {
            let owner = &self.entries[key];
            for (_, fields) in instances {
                for field in fields {
                    if self.phantom_marker_type(&owner.namespace, field, &mut BTreeSet::new()) {
                        continue;
                    }
                    let mut references = References::default();
                    references.visit_type(field);
                    if references.paths.iter().any(|path| {
                        owner
                            .generic_bindings
                            .contains(path.split("::").next().unwrap())
                    }) {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub(super) fn register_event_callbacks(&mut self) {
        for (key, production, _) in &self.event_instantiations {
            if *production {
                self.registered_keys.insert(key.clone());
            } else if !self.entries[key].production {
                self.fixture_registered_keys.insert(key.clone());
            }
        }
    }

    pub(super) fn resolve_event_query_usage(&mut self) {
        for (key, production, bindings) in &self.event_instantiations {
            let function = &self.entries[key];
            let mut references = References {
                parameter_inventory: Some(self),
                parameter_namespace: &function.namespace,
                valid: true,
                ..Default::default()
            };
            for parameter in &function.field_types {
                let value = Bindings::apply(self, &function.namespace, bindings, parameter);
                references.visit_type(&value);
            }
            if !references.valid || references.invalid_query || references.query_owners.is_empty() {
                continue;
            }
            let queries = references.query_owners;
            let mut components = BTreeSet::new();
            for key in references.retained {
                let owner = &self.entries[&key];
                if owner
                    .component_path
                    .as_deref()
                    .and_then(|path| {
                        self.framework_handle(&owner.namespace, path, &mut BTreeSet::new())
                    })
                    .as_deref()
                    == Some("Component")
                {
                    components.insert(key);
                }
            }
            if *production {
                self.query_used_keys.extend(queries);
                self.used_keys.extend(components);
            } else {
                self.fixture_query_used_keys.extend(queries);
                self.fixture_used_keys.extend(components);
            }
        }
    }

    pub(super) fn event_concrete(
        &self,
        caller: &Declaration,
        value: &Type,
        visited: &mut BTreeSet<String>,
    ) -> Option<Type> {
        let Type::Path(path) = value else {
            return None;
        };
        let owner = self.resolve(
            &caller.namespace,
            &References::path(&path.path),
            &mut BTreeSet::new(),
        )?;
        if !visited.insert(owner.key.clone()) {
            return None;
        }
        if matches!(owner.kind, Kind::Alias) {
            let value = self.query_alias(caller, path, owner)?;
            return self.event_concrete(owner, &value, visited);
        }
        self.event_interface(owner)?;
        Some(Bindings::apply(
            self,
            &caller.namespace,
            &BTreeMap::new(),
            value,
        ))
    }

    pub(super) fn event_implementation(
        &self,
        required: &Declaration,
        concrete: &Type,
        production: bool,
    ) -> Option<&Declaration> {
        let mut matched = None;
        for implementation in self.entries.values() {
            if production && !implementation.production
                || implementation
                    .implemented_trait
                    .as_deref()
                    .and_then(|path| {
                        self.resolve(&implementation.namespace, path, &mut BTreeSet::new())
                    })
                    .is_none_or(|owner| owner.key != required.key)
            {
                continue;
            }
            let Some(pattern) = &implementation.implemented_type else {
                continue;
            };
            if !self.bind_type(
                &implementation.namespace,
                pattern,
                concrete,
                &implementation.generic_bindings,
                &mut BTreeMap::new(),
            ) {
                continue;
            }
            if matched.is_some() {
                return None;
            }
            matched = Some(implementation);
        }
        matched
    }

    pub(super) fn event_trait_signature(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visited: &mut BTreeSet<String>,
    ) -> bool {
        let Some(Item::Trait(value)) = &entry.syntax else {
            return false;
        };
        if !value.generics.params.is_empty() {
            return false;
        }
        for item in &value.items {
            if matches!(item, syn::TraitItem::Type(_))
                || matches!(item,syn::TraitItem::Fn(value) if !value.sig.generics.params.is_empty())
            {
                return false;
            }
        }
        for path in &entry.reference_paths {
            if let Some(owner) = self.resolve(&entry.namespace, path, &mut BTreeSet::new()) {
                if owner.key != entry.key && !self.canonical(owner, policy, &mut visited.clone()) {
                    return false;
                }
            } else if let Some(function) =
                self.function_reference(&entry.namespace, path, &mut BTreeSet::new())
                && !self.canonical(function, policy, &mut visited.clone())
            {
                return false;
            }
        }
        true
    }

    pub(super) fn event_bounds(
        &self,
        function: &Declaration,
        bindings: &BTreeMap<String, syn::GenericArgument>,
        production: bool,
    ) -> bool {
        for (parameter, bounds) in &function.generic_traits {
            let Some(syn::GenericArgument::Type(value)) = bindings.get(parameter) else {
                continue;
            };
            for bound in bounds {
                let required = self.resolve(&function.namespace, bound, &mut BTreeSet::new());
                let kind = match self
                    .framework_handle(&function.namespace, bound, &mut BTreeSet::new())
                    .as_deref()
                {
                    Some("EntityEvent") => Some(true),
                    Some("Event") => Some(false),
                    _ => required
                        .and_then(|owner| self.event_trait_interface(owner, &mut BTreeSet::new())),
                };
                let Some(entity) = kind else {
                    continue;
                };
                let Some(concrete) = self.event_concrete(function, value, &mut BTreeSet::new())
                else {
                    return false;
                };
                let Type::Path(path) = &concrete else {
                    return false;
                };
                let owner = self
                    .resolve(
                        &function.namespace,
                        &References::path(&path.path),
                        &mut BTreeSet::new(),
                    )
                    .unwrap();
                if entity && self.event_interface(owner) != Some(true) {
                    return false;
                }
                if let Some(required) = required
                    && self
                        .event_implementation(required, &concrete, production)
                        .is_none()
                {
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn event_trait_owner(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visited: &mut BTreeSet<String>,
    ) -> bool {
        let Some(entity) = self.event_trait_interface(entry, &mut BTreeSet::new()) else {
            return false;
        };
        if !self.event_trait_signature(entry, policy, visited) {
            return false;
        }
        let mut owners = 0;
        for implementation in self.entries.values() {
            let Some(path) = &implementation.implemented_trait else {
                continue;
            };
            if self
                .resolve(&implementation.namespace, path, &mut BTreeSet::new())
                .is_none_or(|owner| owner.key != entry.key)
            {
                continue;
            }
            if entry.production && !implementation.production {
                continue;
            }
            let Some(owner) = implementation.owner.as_deref().and_then(|path| {
                self.resolve(&implementation.namespace, path, &mut BTreeSet::new())
            }) else {
                return false;
            };
            let Some(interface) = self.event_interface(owner) else {
                return false;
            };
            if entity && !interface || !self.canonical(owner, policy, &mut visited.clone()) {
                return false;
            }
            let mut used = false;
            for (callback, production, bindings) in &self.event_instantiations {
                if *production != entry.production {
                    continue;
                }
                let function = &self.entries[callback];
                for (parameter, bounds) in &function.generic_traits {
                    if !bounds.iter().any(|path| {
                        self.resolve(&function.namespace, path, &mut BTreeSet::new())
                            .is_some_and(|value| value.key == entry.key)
                    }) {
                        continue;
                    }
                    let Some(syn::GenericArgument::Type(Type::Path(value))) =
                        bindings.get(parameter)
                    else {
                        continue;
                    };
                    if self
                        .event_concrete(function, &Type::Path(value.clone()), &mut BTreeSet::new())
                        .and_then(|concrete| {
                            self.event_implementation(entry, &concrete, *production)
                        })
                        .is_some_and(|actual| actual.key == implementation.key)
                    {
                        used = true;
                    }
                }
            }
            if !used {
                return false;
            }
            owners += 1;
        }
        owners > 0
    }
}
