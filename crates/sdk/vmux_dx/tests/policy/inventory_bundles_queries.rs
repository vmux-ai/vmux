use super::*;
use std::collections::{BTreeMap, BTreeSet};
use syn::visit::Visit;
use syn::{Item, Type};

impl Inventory {
    pub(super) fn resolve_bundle_interfaces(&mut self) {
        let mut paths = Vec::new();
        for entry in self.entries.values() {
            if !matches!(entry.kind, Kind::Struct) || entry.generated_query.is_some() {
                continue;
            }
            let path = entry.derive_paths.iter().find(|path| {
                self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("Bundle")
            });
            paths.push((entry.key.clone(), path.cloned()));
        }
        for (key, path) in paths {
            self.entries.get_mut(&key).unwrap().bundle_derive = path;
        }
    }

    pub(super) fn bundle_fields(
        &self,
        caller: &Declaration,
        value: &Type,
        take: bool,
        visited: &mut BTreeSet<String>,
    ) -> Option<BTreeSet<String>> {
        if let Type::Tuple(tuple) = value {
            let mut fields = BTreeSet::new();
            for field in &tuple.elems {
                fields.extend(self.bundle_fields(caller, field, take, visited)?);
            }
            return Some(fields);
        }
        if let Type::Paren(value) = value {
            return self.bundle_fields(caller, &value.elem, take, visited);
        }
        let Type::Path(path) = value else {
            return None;
        };
        if path.qself.is_some() {
            return None;
        }
        let name = References::path(&path.path);
        let owner = self
            .resolve(&caller.namespace, &name, &mut BTreeSet::new())
            .or_else(|| self.resolve_direct_import_symbol(&caller.namespace, &name));
        if let Some(owner) = owner
            && matches!(owner.kind, Kind::Alias)
        {
            if !visited.insert(owner.key.clone()) {
                return None;
            }
            let value = self.query_alias(caller, path, owner)?;
            let mut result = self.bundle_fields(owner, &value, take, visited)?;
            result.insert(owner.key.clone());
            visited.remove(&owner.key);
            return Some(result);
        }
        if self.query_component(caller, value)
            || owner.is_some_and(|value| {
                value.ecs && value.component_path.is_some() && !value.local && !value.opaque
            })
        {
            return Some(owner.into_iter().map(|value| value.key.clone()).collect());
        }
        let owner = owner?;
        if !visited.insert(owner.key.clone()) {
            return None;
        }
        if owner.bundle_derive.is_none()
            || owner.bundle_options.is_none()
            || take && owner.bundle_options == Some(false)
        {
            return None;
        }
        let bindings = self.type_bindings(
            &caller.namespace,
            &owner.generic_parameters,
            &owner.generic_bindings,
            &References::arguments(&path.path),
            &BTreeMap::new(),
        )?;
        let mut fields = BTreeSet::from([owner.key.clone()]);
        for field in &owner.field_types {
            let field = Bindings::apply(self, &owner.namespace, &bindings, field);
            fields.extend(self.bundle_fields(owner, &field, take, visited)?);
        }
        visited.remove(&owner.key);
        Some(fields)
    }

    pub(super) fn resolve_bundle_usage(&mut self) {
        self.resolve_bundle_interfaces();
        let registered = self.real_query_registrations();
        let mut production = BTreeSet::new();
        let mut fixtures = BTreeSet::new();
        let mut records = BTreeMap::new();
        for entry in self.entries.values() {
            let Some(syntax) = &entry.syntax else {
                continue;
            };
            let mut access = EcsAccess::new(self, entry);
            match syntax {
                Item::Fn(function) if registered.contains(&entry.key) || entry.test => {
                    access.production = entry.production && !entry.test;
                    access.parameters(&function.sig);
                    access.visit_block(&function.block);
                }
                Item::Impl(implementation)
                    if entry.plugin
                        && entry
                            .plugin_path
                            .as_deref()
                            .and_then(|path| {
                                self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                            })
                            .as_deref()
                            == Some("Plugin") =>
                {
                    for item in &implementation.items {
                        let syn::ImplItem::Fn(function) = item else {
                            continue;
                        };
                        if function.sig.ident != "build" {
                            continue;
                        }
                        access.parameters(&function.sig);
                        access.visit_block(&function.block);
                    }
                }
                Item::Impl(implementation)
                    if entry
                        .owner
                        .as_deref()
                        .and_then(|path| self.resolve(&entry.namespace, path, &mut BTreeSet::new()))
                        .is_some_and(|owner| {
                            owner.parameter
                                && self.used(owner)
                                && owner
                                    .parameter_path
                                    .as_deref()
                                    .and_then(|path| {
                                        self.framework_handle(
                                            &owner.namespace,
                                            path,
                                            &mut BTreeSet::new(),
                                        )
                                    })
                                    .as_deref()
                                    == Some("SystemParam")
                        }) =>
                {
                    for item in &implementation.items {
                        let syn::ImplItem::Fn(function) = item else {
                            continue;
                        };
                        access.parameters(&function.sig);
                        access.visit_block(&function.block);
                    }
                }
                _ => continue,
            }
            for (value, take, active) in access.bundles {
                let Some(fields) = self.bundle_fields(entry, &value, take, &mut BTreeSet::new())
                else {
                    continue;
                };
                self.concrete_interface_fields(
                    entry,
                    &value,
                    active,
                    &mut records,
                    &mut BTreeSet::new(),
                );
                if active {
                    production.extend(fields);
                } else {
                    fixtures.extend(fields);
                }
            }
        }
        self.interface_fields = records;
        self.bundle_used_keys = production;
        self.fixture_bundle_used_keys = fixtures;
        self.used_keys.extend(self.bundle_used_keys.iter().cloned());
        self.fixture_used_keys
            .extend(self.fixture_bundle_used_keys.iter().cloned());
    }

    pub(super) fn canonical_bundle(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visited: &mut BTreeSet<String>,
    ) -> bool {
        if entry.bundle_derive.is_none()
            || entry.bundle_options.is_none()
            || !self.bundle_used_keys.contains(&entry.key)
                && (entry.production || !self.fixture_bundle_used_keys.contains(&entry.key))
        {
            return false;
        }
        self.canonical_interface_fields(entry, policy, visited)
    }

    pub(super) fn clear_generated_queries(&mut self) {
        if !self.generated_ready {
            return;
        }
        self.entries
            .retain(|_, entry| entry.generated_query.is_none());
        for entries in self.names.values_mut() {
            entries.retain(|key| self.entries.contains_key(key));
        }
        for entries in self.symbols.values_mut() {
            entries.retain(|key| self.entries.contains_key(key));
        }
        self.names.retain(|_, entries| !entries.is_empty());
        self.symbols.retain(|_, entries| !entries.is_empty());
        self.generated_collisions.clear();
        self.query_used_keys.clear();
        self.fixture_query_used_keys.clear();
        self.generated_ready = false;
    }

    pub(super) fn generate_queries(&mut self) {
        self.clear_generated_queries();
        let mut parents = Vec::new();
        let mut filters = Vec::new();
        for entry in self.entries.values() {
            if !matches!(entry.kind, Kind::Struct) {
                continue;
            }
            for path in &entry.derive_paths {
                match self
                    .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                {
                    Some("QueryData") => {
                        parents.push((entry.key.clone(), path.clone()));
                        break;
                    }
                    Some("QueryFilter") => {
                        filters.push((entry.key.clone(), path.clone()));
                        break;
                    }
                    _ => {}
                }
            }
        }
        for (key, path) in &filters {
            let filter = self.entries.get_mut(key).unwrap();
            filter.parameter = true;
            filter.parameter_path = Some(path.clone());
            filter.ecs = true;
        }
        for (key, path) in &parents {
            let parent = self.entries.get_mut(key).unwrap();
            parent.query_derive = Some(path.clone());
            parent.parameter = true;
            parent.parameter_path = Some(path.clone());
            parent.ecs = true;
        }
        for (key, _) in &parents {
            let parent = self.entries[key].clone();
            let Some(mutable) = parent.query_options else {
                continue;
            };
            let mut variants = vec![(format!("{}Item", parent.name), false, true)];
            if mutable {
                variants.push((format!("{}ReadOnly", parent.name), true, false));
                variants.push((format!("{}ReadOnlyItem", parent.name), true, true));
            }
            for (name, readonly, item) in variants {
                let symbol = format!("{}::{name}", parent.namespace);
                if self
                    .symbols
                    .get(&symbol)
                    .is_some_and(|entries| !entries.is_empty())
                {
                    self.generated_collisions.insert(symbol);
                    continue;
                }
                let mut generated = parent.clone();
                generated.key = format!("{}|generated-query:{name}", parent.key);
                generated.name = name.clone();
                generated.generated_query = Some((key.clone(), readonly, item));
                generated.owner = None;
                generated.ecs = false;
                generated.syntax_ecs = false;
                generated.component_path = None;
                generated.derive_paths.clear();
                generated.component_hooks.clear();
                generated.required_components.clear();
                generated.bodies.clear();
                generated.parameter = !item;
                generated.parameter_path = (!item).then(|| "bevy_ecs::query::QueryData".into());
                generated.query_derive = None;
                generated.fingerprint =
                    Declaration::fingerprint(&format!("{}:{readonly}:{item}", parent.fingerprint));
                self.symbols.insert(symbol, vec![generated.key.clone()]);
                self.names
                    .entry(name)
                    .or_default()
                    .push(generated.key.clone());
                self.entries.insert(generated.key.clone(), generated);
            }
        }
        self.root_declarations.get_mut().clear();
        self.root_bindings.get_mut().clear();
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
        let keys: Vec<_> = self
            .entries
            .values()
            .filter(|entry| entry.generated_query.is_some())
            .map(|entry| entry.key.clone())
            .collect();
        for key in keys {
            let generated = &self.entries[&key];
            let (parent, readonly, item) = generated.generated_query.as_ref().unwrap();
            let parent = &self.entries[parent];
            let fields = self.query_fields(parent, *readonly, *item, &mut BTreeSet::new());
            let mut references = References::default();
            if let Some(fields) = &fields {
                for field in fields {
                    references.visit_type(field);
                }
            }
            let generated = self.entries.get_mut(&key).unwrap();
            generated.query_options = fields.as_ref().map(|_| false);
            generated.field_types = fields.unwrap_or_default();
            generated.field_paths = references.paths;
            generated.fields = references.names;
        }
        self.generated_ready = true;
    }

    pub(super) fn query_fields(
        &self,
        parent: &Declaration,
        readonly: bool,
        item: bool,
        visiting: &mut BTreeSet<String>,
    ) -> Option<Vec<Type>> {
        if parent.query_derive.is_none()
            || parent.query_options.is_none()
            || !visiting.insert(parent.key.clone())
        {
            return None;
        }
        let mut fields = Vec::new();
        for field in &parent.field_types {
            if parent.query_options == Some(false)
                && !self.query_readonly(parent, field, &mut BTreeSet::new())
            {
                return None;
            }
            fields.push(self.query_projection(parent, field, readonly, item, visiting)?);
        }
        visiting.remove(&parent.key);
        Some(fields)
    }

    pub(super) fn query_component(&self, parent: &Declaration, value: &Type) -> bool {
        let Type::Path(value) = value else {
            return false;
        };
        if value.qself.is_some() {
            return false;
        }
        let name = References::path(&value.path);
        if self
            .framework_handle(&parent.namespace, &name, &mut BTreeSet::new())
            .is_some_and(|kind| {
                matches!(kind.as_str(), "ChildOf" | "Children" | "Name" | "Transform")
            })
        {
            return value
                .path
                .segments
                .last()
                .is_some_and(|segment| matches!(segment.arguments, syn::PathArguments::None));
        }
        if let Some(bound) = parent.component_bindings.get(&name) {
            return self
                .framework_handle(&parent.namespace, bound, &mut BTreeSet::new())
                .as_deref()
                == Some("Component");
        }
        let Some(component) = self
            .resolve(&parent.namespace, &name, &mut BTreeSet::new())
            .and_then(|entry| self.nominal(entry))
        else {
            return false;
        };
        component.ecs
            && component.component_path.as_deref().is_some_and(|path| {
                self.framework_handle(&component.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("Component")
            })
    }

    pub(super) fn query_readonly(
        &self,
        parent: &Declaration,
        value: &Type,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        match value {
            Type::Reference(value) => value.mutability.is_none(),
            Type::Paren(value) => self.query_readonly(parent, &value.elem, visiting),
            Type::Group(value) => self.query_readonly(parent, &value.elem, visiting),
            Type::Tuple(value) => value
                .elems
                .iter()
                .all(|value| self.query_readonly(parent, value, visiting)),
            Type::Path(value) if value.qself.is_none() => {
                let name = References::path(&value.path);
                let kind = self.framework_handle(&parent.namespace, &name, &mut BTreeSet::new());
                if matches!(kind.as_deref(), Some("Entity" | "Has" | "Ref")) {
                    return true;
                }
                if kind.as_deref() == Some("Option") {
                    let arguments = References::arguments(&value.path);
                    return arguments.len() == 1
                        && syn::parse_str::<Type>(&arguments[0])
                            .is_ok_and(|value| self.query_readonly(parent, &value, visiting));
                }
                let Some(owner) = self.resolve(&parent.namespace, &name, &mut BTreeSet::new())
                else {
                    return false;
                };
                if let Some((_, readonly, item)) = &owner.generated_query {
                    return *readonly && !item;
                }
                if owner.query_derive.is_some() {
                    return owner.query_options == Some(false);
                }
                if matches!(owner.kind, Kind::Alias) && visiting.insert(owner.key.clone()) {
                    let result = self
                        .query_alias(parent, value, owner)
                        .is_some_and(|value| self.query_readonly(owner, &value, visiting));
                    visiting.remove(&owner.key);
                    return result;
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn query_alias(
        &self,
        caller: &Declaration,
        value: &syn::TypePath,
        alias: &Declaration,
    ) -> Option<Type> {
        let bindings = self.type_bindings(
            &caller.namespace,
            &alias.generic_parameters,
            &alias.generic_bindings,
            &References::arguments(&value.path),
            &BTreeMap::new(),
        )?;
        Some(Bindings::apply(
            self,
            &alias.namespace,
            &bindings,
            alias.field_types.first()?,
        ))
    }

    pub(super) fn query_projection(
        &self,
        parent: &Declaration,
        value: &Type,
        readonly: bool,
        item: bool,
        visiting: &mut BTreeSet<String>,
    ) -> Option<Type> {
        match value {
            Type::Reference(reference) => {
                if !self.query_component(parent, &reference.elem) {
                    return None;
                }
                let element =
                    Bindings::apply(self, &parent.namespace, &BTreeMap::new(), &reference.elem);
                if item && reference.mutability.is_some() && !readonly {
                    return Some(
                        syn::parse_quote!(bevy_ecs::change_detection::Mut<'__w, #element>),
                    );
                }
                let mut reference = reference.clone();
                reference.elem = Box::new(element);
                if readonly {
                    reference.mutability = None;
                }
                if item {
                    reference.lifetime = Some(syn::parse_quote!('__w));
                }
                Some(Type::Reference(reference))
            }
            Type::Paren(value) => {
                self.query_projection(parent, &value.elem, readonly, item, visiting)
            }
            Type::Group(value) => {
                self.query_projection(parent, &value.elem, readonly, item, visiting)
            }
            Type::Tuple(value) => {
                let mut tuple = value.clone();
                tuple.elems.clear();
                for value in &value.elems {
                    tuple
                        .elems
                        .push(self.query_projection(parent, value, readonly, item, visiting)?);
                }
                Some(Type::Tuple(tuple))
            }
            Type::Path(value) if value.qself.is_none() => {
                self.query_path_projection(parent, value, readonly, item, visiting)
            }
            _ => None,
        }
    }

    pub(super) fn query_path_projection(
        &self,
        parent: &Declaration,
        value: &syn::TypePath,
        readonly: bool,
        item: bool,
        visiting: &mut BTreeSet<String>,
    ) -> Option<Type> {
        let name = References::path(&value.path);
        let handle = self.framework_handle(&parent.namespace, &name, &mut BTreeSet::new());
        if handle.as_deref() == Some("Option") {
            let arguments = References::arguments(&value.path);
            if arguments.len() != 1 {
                return None;
            }
            let field = self.query_projection(
                parent,
                &syn::parse_str::<Type>(&arguments[0]).ok()?,
                readonly,
                item,
                visiting,
            )?;
            return Some(syn::parse_quote!(::core::option::Option<#field>));
        }
        if handle.as_deref() == Some("Entity") {
            return Some(Type::Path(value.clone()));
        }
        if matches!(handle.as_deref(), Some("Has" | "Ref" | "Mut")) {
            let arguments = References::arguments(&value.path);
            if arguments.len() != 1 {
                return None;
            }
            let field = syn::parse_str::<Type>(&arguments[0]).ok()?;
            if !self.query_component(parent, &field) {
                return None;
            }
            return match handle.as_deref() {
                Some("Has") if item => Some(syn::parse_quote!(bool)),
                Some("Mut") if readonly => Some(syn::parse_quote!(&'__w #field)),
                _ => Some(Type::Path(value.clone())),
            };
        }
        let owner = self.resolve(&parent.namespace, &name, &mut BTreeSet::new())?;
        if matches!(owner.kind, Kind::Alias) {
            if !visiting.insert(owner.key.clone()) {
                return None;
            }
            let value = self.query_alias(parent, value, owner)?;
            let result = self.query_projection(owner, &value, readonly, item, visiting);
            visiting.remove(&owner.key);
            return result;
        }
        let (owner, readonly) = match &owner.generated_query {
            Some((source, true, false)) => (&self.entries[source], true),
            Some(_) => return None,
            None => (owner, readonly),
        };
        self.query_fields(owner, readonly, false, visiting)?;
        let original = value.path.segments.last()?.arguments.clone();
        let suffix = match (readonly && owner.query_options == Some(true), item) {
            (true, true) => "ReadOnlyItem",
            (true, false) => "ReadOnly",
            (false, true) => "Item",
            (false, false) => "",
        };
        let mut path: syn::Path =
            syn::parse_str(&format!("{}::{}{suffix}", owner.namespace, owner.name)).ok()?;
        let segment = path.segments.last_mut()?;
        segment.arguments = original;
        if item {
            let mut arguments: syn::AngleBracketedGenericArguments = match &segment.arguments {
                syn::PathArguments::None => syn::parse_quote!(<>),
                syn::PathArguments::AngleBracketed(arguments) => arguments.clone(),
                _ => return None,
            };
            arguments.args.insert(0, syn::parse_quote!('__s));
            arguments.args.insert(0, syn::parse_quote!('__w));
            segment.arguments = syn::PathArguments::AngleBracketed(arguments);
        }
        Some(Type::Path(syn::TypePath { qself: None, path }))
    }

    pub(super) fn canonical_query_item(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let Some((parent, _, _)) = &entry.generated_query else {
            return false;
        };
        let Some(parent) = self.entries.get(parent) else {
            return false;
        };
        if entry.query_options.is_none()
            || parent.query_derive.is_none()
            || !self.query_used_keys.contains(&parent.key)
                && (entry.production || !self.fixture_query_used_keys.contains(&parent.key))
        {
            return false;
        }
        if self.generated_collisions.iter().any(|symbol| {
            [
                format!("{}::{}Item", parent.namespace, parent.name),
                format!("{}::{}ReadOnly", parent.namespace, parent.name),
                format!("{}::{}ReadOnlyItem", parent.namespace, parent.name),
            ]
            .contains(symbol)
        }) {
            return false;
        }
        self.canonical(parent, policy, visiting)
    }

    pub(super) fn canonical_query_data(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if entry.query_derive.as_deref().is_none_or(|path| {
            self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                .as_deref()
                != Some("QueryData")
        }) || !self.query_used_keys.contains(&entry.key)
            && (entry.production || !self.fixture_query_used_keys.contains(&entry.key))
        {
            return false;
        }
        let Some(fields) = self.query_fields(entry, false, true, &mut BTreeSet::new()) else {
            return false;
        };
        fields
            .iter()
            .all(|field| self.query_item_field(entry, field, policy, visiting))
    }

    pub(super) fn query_alias_owner(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        for parent in self.entries.values() {
            if parent.query_derive.is_none()
                || !self.query_used_keys.contains(&parent.key)
                    && (parent.production || !self.fixture_query_used_keys.contains(&parent.key))
            {
                continue;
            }
            let mut pending: Vec<_> = parent
                .field_paths
                .iter()
                .map(|path| (parent.namespace.clone(), path.clone()))
                .collect();
            let mut seen = BTreeSet::new();
            while let Some((namespace, path)) = pending.pop() {
                let Some(alias) = self.resolve(&namespace, &path, &mut BTreeSet::new()) else {
                    continue;
                };
                if !matches!(alias.kind, Kind::Alias) || !seen.insert(alias.key.clone()) {
                    continue;
                }
                if alias.key == entry.key
                    && self.canonical_query_data(parent, policy, &mut visiting.clone())
                {
                    return true;
                }
                for path in &alias.field_paths {
                    pending.push((alias.namespace.clone(), path.clone()));
                }
            }
        }
        false
    }

    pub(super) fn generated_field_types(
        &self,
        namespace: &str,
        value: &syn::TypePath,
        owner: &Declaration,
    ) -> Option<Vec<Type>> {
        owner.query_options?;
        let bindings = self.type_bindings(
            namespace,
            &owner.generic_parameters,
            &owner.generic_bindings,
            &References::arguments(&value.path),
            &BTreeMap::new(),
        )?;
        Some(
            owner
                .field_types
                .iter()
                .map(|field| Bindings::apply(self, &owner.namespace, &bindings, field))
                .collect(),
        )
    }

    pub(super) fn query_item_field(
        &self,
        caller: &Declaration,
        field: &Type,
        policy: &Policy,
        visited: &mut BTreeSet<String>,
    ) -> bool {
        match field {
            Type::Reference(field) => {
                self.query_item_component(caller, &field.elem, policy, visited)
            }
            Type::Tuple(fields) => fields
                .elems
                .iter()
                .all(|field| self.query_item_field(caller, field, policy, visited)),
            Type::Paren(field) => self.query_item_field(caller, &field.elem, policy, visited),
            Type::Group(field) => self.query_item_field(caller, &field.elem, policy, visited),
            Type::Path(field) if field.qself.is_none() => {
                if field.path.is_ident("bool") {
                    return true;
                }
                let name = References::path(&field.path);
                let handle = self.framework_handle(&caller.namespace, &name, &mut BTreeSet::new());
                if handle.as_deref() == Some("Entity") {
                    return true;
                }
                if matches!(handle.as_deref(), Some("Mut" | "Ref" | "Option")) {
                    let arguments = References::arguments(&field.path);
                    if arguments.len() != 1 {
                        return false;
                    }
                    let Ok(value) = syn::parse_str::<Type>(&arguments[0]) else {
                        return false;
                    };
                    return if handle.as_deref() == Some("Option") {
                        self.query_item_field(caller, &value, policy, visited)
                    } else {
                        self.query_item_component(caller, &value, policy, visited)
                    };
                }
                let Some(owner) = self.resolve(&caller.namespace, &name, &mut BTreeSet::new())
                else {
                    return false;
                };
                if owner
                    .generated_query
                    .as_ref()
                    .is_none_or(|(_, _, item)| !item)
                    || !visited.insert(owner.key.clone())
                {
                    return false;
                }
                let Some(fields) = self.generated_field_types(&caller.namespace, field, owner)
                else {
                    return false;
                };
                let result = fields
                    .iter()
                    .all(|field| self.query_item_field(caller, field, policy, visited));
                visited.remove(&owner.key);
                result
            }
            _ => false,
        }
    }

    pub(super) fn query_item_component(
        &self,
        caller: &Declaration,
        value: &Type,
        policy: &Policy,
        visited: &mut BTreeSet<String>,
    ) -> bool {
        if !self.query_component(caller, value) {
            return false;
        }
        let Type::Path(value) = value else {
            return false;
        };
        let name = References::path(&value.path);
        match self
            .resolve(&caller.namespace, &name, &mut BTreeSet::new())
            .and_then(|owner| self.nominal(owner))
        {
            Some(owner) => self.canonical(owner, policy, &mut visited.clone()),
            None => true,
        }
    }

    pub(super) fn resolve_query_usage(&mut self) {
        let mut production = BTreeSet::new();
        let mut fixtures = BTreeSet::new();
        let registered = self.real_query_registrations();
        for entry in self.entries.values() {
            if !matches!(entry.kind, Kind::Function) || !registered.contains(&entry.key) {
                continue;
            }
            let mut references = References {
                parameter_inventory: Some(self),
                parameter_namespace: &entry.namespace,
                valid: true,
                ..Default::default()
            };
            for field in &entry.field_types {
                references.visit_type(field);
            }
            if references.valid {
                if entry.production {
                    production.extend(references.query_owners);
                } else {
                    fixtures.extend(references.query_owners);
                }
            }
        }
        self.query_used_keys = production;
        self.fixture_query_used_keys = fixtures;
    }
}
