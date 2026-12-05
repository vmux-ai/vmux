use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use syn::{Item, Type};

impl Inventory {
    pub(super) fn external_path(
        &self,
        namespace: &str,
        path: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<String> {
        if !visiting.insert(format!("{namespace}|{path}"))
            || self
                .resolve(namespace, path, &mut BTreeSet::new())
                .is_some()
        {
            return None;
        }
        let (root, suffix) = path.split_once("::").unwrap_or((path, ""));
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if let Some(imports) = self.imports.get(current) {
                if imports.ambiguous.contains(root)
                    || imports.modules.contains(root)
                    || imports.opaque_modules.contains(root)
                {
                    return None;
                }
                if let Some(target) = imports.aliases.get(root)
                    && target != root
                {
                    let target = if suffix.is_empty() {
                        target.clone()
                    } else {
                        format!("{target}::{suffix}")
                    };
                    return self.external_path(current, &target, visiting);
                }
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        if !path.contains("::") || !self.external_root(namespace, root) {
            return None;
        }
        Some(path.into())
    }

    pub(super) fn fixture_lock(&self, adapter: &Declaration) -> bool {
        !adapter.production
            && matches!(adapter.kind, Kind::Static)
            && adapter.unit_mutex
            && adapter.fields == BTreeSet::from(["Mutex".into()])
            && adapter.field_paths == BTreeSet::from(["std::sync::Mutex".into()])
            && !self.local_binding(&adapter.namespace, "std")
    }

    pub(super) fn manifest_source(&self, adapter: &Declaration) -> bool {
        if !matches!(adapter.kind, Kind::Struct | Kind::Impl)
            || adapter.local
            || adapter.dynamic
            || adapter.projection
        {
            return false;
        }
        let source = match &adapter.owner {
            Some(path) => self.resolve(&adapter.namespace, path, &mut BTreeSet::new()),
            None => Some(adapter),
        };
        let Some(source) = source else {
            return false;
        };
        if !matches!(source.kind, Kind::Struct) || source.has_fields {
            return false;
        }
        if matches!(adapter.kind, Kind::Struct)
            && source.generic_parameters.is_empty()
            && self
                .vmux_macro_meta(source, "feature_manifest")
                .iter()
                .any(|meta| matches!(meta, syn::Meta::Path(_) | syn::Meta::List(_)))
        {
            return true;
        }
        for implementation in self.implementations(source) {
            if implementation.production != source.production || !implementation.bodies.is_empty() {
                continue;
            }
            if matches!(adapter.kind, Kind::Impl) && implementation.key != adapter.key {
                continue;
            }
            let Some((interface, _)) = implementation.name.split_once(" for ") else {
                continue;
            };
            if self
                .resolve(
                    &implementation.namespace,
                    &interface.replace(' ', ""),
                    &mut BTreeSet::new(),
                )
                .is_some_and(|interface| {
                    interface.key
                        == "crates/sdk/vmux_feature/src/manifest.rs||trait:FeatureManifestSource"
                })
            {
                return true;
            }
        }
        false
    }

    pub(super) fn value_root(
        &self,
        owner: &Declaration,
        policy: &Policy,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !visiting.insert(owner.key.clone()) {
            return false;
        }
        if owner.local || owner.dynamic || owner.opaque {
            return false;
        }
        if owner.ecs {
            return self.used(owner);
        }
        let Some(value) = policy.values.iter().find(|value| value.key == owner.key) else {
            return false;
        };
        let Some(parent) = self.entries.get(&value.owner) else {
            return false;
        };
        self.owner_references(parent, owner) && self.value_root(parent, policy, visiting)
    }

    pub(super) fn helper_owner(
        &self,
        entry: &Declaration,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !entry.private || !visiting.insert(entry.key.clone()) {
            return false;
        }
        let mut names = BTreeSet::from([entry.name.clone()]);
        loop {
            let before = names.len();
            for imports in self.imports.values() {
                for (alias, target) in &imports.aliases {
                    if names.contains(target.rsplit("::").next().unwrap()) {
                        names.insert(alias.clone());
                    }
                }
            }
            if before == names.len() {
                break;
            }
        }
        let mut owner = None;
        for caller in self.entries.values() {
            if !caller.production {
                continue;
            }
            let mut referenced = false;
            for path in &caller.reference_paths {
                if !names.contains(path.rsplit("::").next().unwrap()) {
                    continue;
                }
                if self
                    .function_reference(&caller.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|target| target.key == entry.key)
                {
                    referenced = true;
                    break;
                }
            }
            if !referenced {
                continue;
            }
            if owner.is_some() || !matches!(caller.kind, Kind::Function) {
                return false;
            }
            owner = Some(caller);
        }
        let Some(owner) = owner else {
            return false;
        };
        self.registered_keys.contains(&owner.key) || self.helper_owner(owner, visiting)
    }

    pub(super) fn function_reference(
        &self,
        namespace: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<&Declaration> {
        if !visiting.is_empty() {
            return self.function_reference_uncached(namespace, reference, visiting);
        }
        let key = (namespace.to_string(), reference.to_string());
        if let Some(cached) = self.function_reference_cache.borrow().get(&key) {
            return cached.as_ref().and_then(|entry| self.entries.get(entry));
        }
        let resolved = self.function_reference_uncached(namespace, reference, visiting);
        self.function_reference_cache
            .borrow_mut()
            .insert(key, resolved.map(|entry| entry.key.clone()));
        resolved
    }

    pub(super) fn function_reference_uncached(
        &self,
        namespace: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<&Declaration> {
        if let Some(reference) = reference.strip_prefix("::") {
            let (root, reference) = reference.split_once("::")?;
            if !self.roots.contains(root) && !self.imports.contains_key(root) {
                return None;
            }
            return self.function_reference_uncached(root, reference, visiting);
        }
        if visiting.len() > 128 || !visiting.insert(format!("function:{namespace}|{reference}")) {
            return None;
        }
        if let Some((prefix, name)) = reference.rsplit_once("::") {
            let module = self.glob_namespace(namespace, prefix, &mut BTreeSet::new())?;
            return self.function_reference(&module, name, visiting);
        }
        let symbol = format!("{namespace}::{reference}");
        if let Some(keys) = self.functions.get(&symbol) {
            if keys.len() == 1 {
                return self.entries.get(&keys[0]);
            }
            return None;
        }
        let imports = self.imports.get(namespace)?;
        if imports.ambiguous.contains(reference) {
            return None;
        }
        if let Some(target) = imports.aliases.get(reference) {
            return self.function_reference(namespace, target, visiting);
        }
        let mut found: Option<&Declaration> = None;
        for prefix in &imports.globs {
            let Some(module) = self.glob_namespace(namespace, prefix, &mut BTreeSet::new()) else {
                continue;
            };
            if let Some(target) = self.function_reference(&module, reference, visiting) {
                if found.is_some_and(|previous| previous.key != target.key) {
                    return None;
                }
                found = Some(target);
            }
        }
        found
    }

    pub(super) fn used(&self, entry: &Declaration) -> bool {
        self.used_keys.contains(&entry.key)
            || !entry.production && self.fixture_used_keys.contains(&entry.key)
    }

    pub(super) fn registered(&self, entry: &Declaration) -> bool {
        if entry.production {
            return self.registered_keys.contains(&entry.key);
        }
        self.fixture_registered_keys.contains(&entry.key)
    }

    pub(super) fn required_component(&self, owner: &Declaration, value: &Declaration) -> bool {
        if !self.used(owner) || !self.used(value) {
            return false;
        }
        for component in [owner, value] {
            let Some(path) = &component.component_path else {
                return false;
            };
            if self
                .framework_handle(&component.namespace, path, &mut BTreeSet::new())
                .as_deref()
                != Some("Component")
            {
                return false;
            }
        }
        for path in &owner.required_components {
            if self
                .resolve(&owner.namespace, path, &mut BTreeSet::new())
                .is_some_and(|required| required.key == value.key)
            {
                return true;
            }
        }
        false
    }

    pub(super) fn owner_references(&self, owner: &Declaration, value: &Declaration) -> bool {
        let key = (owner.key.clone(), value.key.clone());
        if let Some(referenced) = self.owner_reference_cache.borrow().get(&key) {
            return *referenced;
        }
        let referenced = self.references_of(owner, value);
        self.owner_reference_cache
            .borrow_mut()
            .insert(key, referenced);
        referenced
    }

    pub(super) fn references_of(&self, owner: &Declaration, value: &Declaration) -> bool {
        let mut candidates = vec![owner];
        for implementation in self.implementations(owner) {
            if owner.production && !implementation.production {
                continue;
            }
            candidates.push(implementation);
        }
        for candidate in candidates {
            if self.inventory_value(candidate, value) || self.native_class_value(candidate, value) {
                return true;
            }
            for (attribute, input) in &candidate.page_inputs {
                let Some(attribute) =
                    self.function_reference(&candidate.namespace, attribute, &mut BTreeSet::new())
                else {
                    continue;
                };
                if attribute.key == "crates/sdk/vmux_macro/src/lib.rs||fn:page"
                    && attribute.reference_paths.contains("proc_macro_attribute")
                    && self
                        .resolve(&candidate.namespace, input, &mut BTreeSet::new())
                        .is_some_and(|input| input.key == value.key)
                {
                    return true;
                }
            }
            if matches!(value.kind, Kind::Script) {
                if candidate.included_sources.is_empty() {
                    continue;
                }
                let shadowed = self.local_binding(&candidate.namespace, "include_str")
                    || self.entries.values().any(|declaration| {
                        matches!(declaration.kind, Kind::Macro)
                            && declaration.name == "include_str"
                            && (candidate.namespace == declaration.namespace
                                || candidate
                                    .namespace
                                    .strip_prefix(&declaration.namespace)
                                    .is_some_and(|suffix| suffix.starts_with("::")))
                    });
                if shadowed {
                    continue;
                }
                for source in &candidate.included_sources {
                    if Path::new(source).is_absolute() {
                        continue;
                    }
                    let mut path = PathBuf::new();
                    let mut valid = true;
                    let included = Path::new(&candidate.path).parent().unwrap().join(source);
                    for part in included.components() {
                        match part {
                            std::path::Component::Normal(part) => path.push(part),
                            std::path::Component::ParentDir => {
                                if !path.pop() {
                                    valid = false;
                                    break;
                                }
                            }
                            std::path::Component::CurDir => {}
                            _ => {
                                valid = false;
                                break;
                            }
                        }
                    }
                    if valid && path == Path::new(&value.path) {
                        return true;
                    }
                }
                continue;
            }
            if value.renderer {
                for path in &candidate.rendered {
                    if self
                        .resolve(&candidate.namespace, path, &mut BTreeSet::new())
                        .is_some_and(|resolved| resolved.key == value.key)
                    {
                        return true;
                    }
                }
                continue;
            }
            for path in &candidate.reference_paths {
                let mut path = path.as_str();
                loop {
                    if let Some(resolved) = self
                        .resolve(&candidate.namespace, path, &mut BTreeSet::new())
                        .or_else(|| {
                            self.function_reference(
                                &candidate.namespace,
                                path,
                                &mut BTreeSet::new(),
                            )
                        })
                    {
                        if resolved.key == value.key {
                            return true;
                        }
                        break;
                    }
                    let Some((prefix, _)) = path.rsplit_once("::") else {
                        break;
                    };
                    path = prefix;
                }
            }
        }
        false
    }

    pub(super) fn has_constructor(&self, owner_key: &str, method: &str) -> bool {
        if let Some(index) = self.constructors_by_owner.borrow().as_ref() {
            return index
                .get(owner_key)
                .is_some_and(|methods| methods.contains(method));
        }
        let mut index: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for implementation in self.entries.values() {
            let Some(Item::Impl(syntax)) = &implementation.syntax else {
                continue;
            };
            let Type::Path(value) = syntax.self_ty.as_ref() else {
                continue;
            };
            let Some(resolved) = self.resolve(
                &implementation.namespace,
                &References::path(&value.path),
                &mut BTreeSet::new(),
            ) else {
                continue;
            };
            let mut methods = Vec::new();
            for item in &syntax.items {
                let syn::ImplItem::Fn(value) = item else {
                    continue;
                };
                let syn::ReturnType::Type(_, output) = &value.sig.output else {
                    continue;
                };
                if matches!(output.as_ref(), Type::Path(value) if value.path.is_ident("Self")) {
                    methods.push(value.sig.ident.to_string());
                }
            }
            if !methods.is_empty() {
                index
                    .entry(resolved.key.clone())
                    .or_default()
                    .extend(methods);
            }
        }
        let result = index
            .get(owner_key)
            .is_some_and(|methods| methods.contains(method));
        *self.constructors_by_owner.borrow_mut() = Some(index);
        result
    }

    pub(super) fn implementations(&self, owner: &Declaration) -> Vec<&Declaration> {
        if self.implementation_index.borrow().is_none() {
            let mut index: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for implementation in self.entries.values() {
                let Some(path) = &implementation.owner else {
                    continue;
                };
                let Some(resolved) =
                    self.resolve(&implementation.namespace, path, &mut BTreeSet::new())
                else {
                    continue;
                };
                index
                    .entry(resolved.key.clone())
                    .or_default()
                    .push(implementation.key.clone());
            }
            *self.implementation_index.borrow_mut() = Some(index);
        }
        let index = self.implementation_index.borrow();
        let mut implementations = Vec::new();
        if let Some(keys) = index.as_ref().unwrap().get(&owner.key) {
            for key in keys {
                implementations.push(&self.entries[key]);
            }
        }
        implementations
    }

    pub(super) fn inventory_value(&self, adapter: &Declaration, value: &Declaration) -> bool {
        for (interface, input) in &adapter.inventory_inputs {
            let Some(interface) =
                self.external_path(&adapter.namespace, interface, &mut BTreeSet::new())
            else {
                continue;
            };
            if !matches!(
                interface.as_str(),
                "inventory::collect" | "inventory::submit"
            ) {
                continue;
            }
            if self
                .resolve(&adapter.namespace, input, &mut BTreeSet::new())
                .is_some_and(|input| input.key == value.key)
            {
                return true;
            }
        }
        false
    }

    pub(super) fn native_class_value(&self, adapter: &Declaration, value: &Declaration) -> bool {
        let Some((interface, ivars)) = &adapter.native_class else {
            return false;
        };
        if self
            .external_path(&adapter.namespace, interface, &mut BTreeSet::new())
            .as_deref()
            != Some("objc2::define_class")
        {
            return false;
        }
        let mut pending = vec![ivars.clone()];
        while let Some(field) = pending.pop() {
            match field {
                Type::Tuple(tuple) => pending.extend(tuple.elems),
                Type::Paren(field) => pending.push(*field.elem),
                Type::Group(field) => pending.push(*field.elem),
                Type::Path(field) if field.qself.is_none() => {
                    let path = References::path(&field.path);
                    let target = self.resolve(&adapter.namespace, &path, &mut BTreeSet::new());
                    if target.is_none_or(|target| {
                        target.key != "crates/sdk/vmux_ecs/src/component.rs||struct:EntityTarget"
                    }) {
                        continue;
                    }
                    let arguments = References::arguments(&field.path);
                    if arguments.len() != 1 {
                        continue;
                    }
                    let Ok(Type::Path(endpoint)) = syn::parse_str::<Type>(&arguments[0]) else {
                        continue;
                    };
                    if endpoint.qself.is_none()
                        && self
                            .resolve(
                                &adapter.namespace,
                                &References::path(&endpoint.path),
                                &mut BTreeSet::new(),
                            )
                            .is_some_and(|endpoint| endpoint.key == value.key)
                    {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    pub(super) fn boundary_references(
        &self,
        adapter: &Declaration,
        endpoint: &Declaration,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let top_level = visiting.is_empty();
        let cache_key = if top_level {
            let key = (adapter.key.clone(), endpoint.key.clone());
            if let Some(referenced) = self.boundary_reference_cache.borrow().get(&key) {
                return *referenced;
            }
            Some(key)
        } else {
            None
        };
        let referenced = self.boundary_references_walk(adapter, endpoint, visiting);
        if let Some(key) = cache_key {
            self.boundary_reference_cache
                .borrow_mut()
                .insert(key, referenced);
        }
        referenced
    }

    pub(super) fn boundary_references_walk(
        &self,
        adapter: &Declaration,
        endpoint: &Declaration,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let owner = match &adapter.owner {
            Some(path)
                if matches!(adapter.kind, Kind::Impl)
                    && self
                        .framework_handle(&adapter.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        == Some("App") =>
            {
                Some(adapter)
            }
            Some(path) => self.resolve(&adapter.namespace, path, &mut BTreeSet::new()),
            None => Some(adapter),
        };
        let Some(owner) = owner else {
            return false;
        };
        if !visiting.insert(owner.key.clone()) {
            return false;
        }
        if self.owner_references(owner, endpoint) {
            return true;
        }
        if self.generic_usage.references(&owner.key, &endpoint.key) {
            return true;
        }
        if (owner.parameter || matches!(owner.kind, Kind::Function) && self.registered(owner))
            && self.borrowed_endpoint(owner, endpoint)
        {
            return true;
        }
        for child in &owner.plugin_children {
            if let Some(child) = self.resolve(&owner.namespace, child, &mut BTreeSet::new())
                && !self.typed_child(owner, child)
                && self.boundary_references_walk(child, endpoint, visiting)
            {
                return true;
            }
        }
        for implementation in self.implementations(owner) {
            if !implementation.plugin || owner.production && !implementation.production {
                continue;
            }
            let actual_plugin = implementation
                .plugin_path
                .as_deref()
                .and_then(|path| {
                    self.framework_handle(&implementation.namespace, path, &mut BTreeSet::new())
                })
                .as_deref()
                == Some("Plugin");
            if actual_plugin {
                for (app_type, callback) in &implementation.registered_systems {
                    if self
                        .framework_handle(&implementation.namespace, app_type, &mut BTreeSet::new())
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
                    if (function.production || !owner.production)
                        && function.private
                        && self.registered(function)
                        && (self.owner_references(function, endpoint)
                            || self.direct_endpoint(function, endpoint))
                    {
                        return true;
                    }
                }
            }
            for child in &implementation.plugin_children {
                let mut path = child.as_str();
                loop {
                    if let Some(child) =
                        self.resolve(&implementation.namespace, path, &mut BTreeSet::new())
                    {
                        if !self.typed_child(implementation, child)
                            && self.boundary_references_walk(child, endpoint, visiting)
                        {
                            return true;
                        }
                        break;
                    }
                    let Some((prefix, _)) = path.rsplit_once("::") else {
                        break;
                    };
                    path = prefix;
                }
            }
        }
        false
    }

    pub(super) fn typed_child(&self, parent: &Declaration, child: &Declaration) -> bool {
        parent.plugin_arguments.iter().any(|(path, _)| {
            self.resolve(&parent.namespace, path, &mut BTreeSet::new())
                .is_some_and(|value| value.key == child.key)
        })
    }
}
