use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};

impl Inventory {
    pub(super) fn generic_system_usage(&self) -> Instantiations {
        let mut index: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut pending: Vec<(String, BTreeMap<String, syn::GenericArgument>)> = Vec::new();
        for implementation in self.entries.values() {
            if !self.actual_plugin(implementation) {
                continue;
            }
            let Some(owner) = implementation.owner.as_deref().and_then(|path| {
                self.resolve(&implementation.namespace, path, &mut BTreeSet::new())
            }) else {
                continue;
            };
            index
                .entry(owner.key.clone())
                .or_default()
                .push(implementation.key.clone());
            if implementation.generic_parameters.is_empty() {
                pending.push((implementation.key.clone(), BTreeMap::new()));
            }
        }
        let mut usage = Instantiations::default();
        while let Some((key, bindings)) = pending.pop() {
            let context = Instantiations::context(&key, &bindings);
            if usage.systems.contains_key(&context) {
                continue;
            }
            let implementation = &self.entries[&key];
            usage.owners.entry(key).or_default().insert(context.clone());
            if let Some(owner) = implementation.owner.as_deref().and_then(|path| {
                self.resolve(&implementation.namespace, path, &mut BTreeSet::new())
            }) {
                usage
                    .owners
                    .entry(owner.key.clone())
                    .or_default()
                    .insert(context.clone());
            }
            usage.systems.insert(
                context.clone(),
                self.generic_system_endpoints(implementation, &bindings),
            );
            for (constructor, arguments) in &implementation.plugin_arguments {
                let Some(owner) =
                    self.resolve(&implementation.namespace, constructor, &mut BTreeSet::new())
                else {
                    continue;
                };
                let Some(children) = index.get(&owner.key) else {
                    continue;
                };
                let mut resolved = Vec::new();
                for argument in arguments {
                    let Ok(value) = syn::parse_str::<syn::GenericArgument>(argument) else {
                        continue;
                    };
                    let value =
                        Bindings::argument(self, &implementation.namespace, &bindings, &value);
                    resolved.push(value.to_token_stream().to_string());
                }
                if resolved.len() != arguments.len() {
                    continue;
                }
                for key in children {
                    let child = &self.entries[key];
                    let Some(values) = self.type_bindings(
                        &child.namespace,
                        &child.plugin_parameters,
                        &child.generic_bindings,
                        &resolved,
                        &bindings,
                    ) else {
                        continue;
                    };
                    let child_context = Instantiations::context(key, &values);
                    usage
                        .children
                        .entry(context.clone())
                        .or_default()
                        .insert(child_context);
                    pending.push((key.clone(), values));
                }
            }
        }
        usage
    }

    pub(super) fn resolve_function(
        &self,
        symbol: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<&Declaration> {
        if !visiting.insert(symbol.into()) {
            return None;
        }
        if let Some(keys) = self.functions.get(symbol) {
            if keys.len() == 1 {
                return self.entries.get(&keys[0]);
            }
            return None;
        }
        let parts: Vec<_> = symbol.split("::").collect();
        for index in (1..parts.len()).rev() {
            let namespace = parts[..index].join("::");
            if self.imports.contains_key(&namespace) || index == 1 && self.roots.contains(parts[0])
            {
                return self.function_reference(&namespace, &parts[index..].join("::"), visiting);
            }
        }
        None
    }

    pub(super) fn resolve(
        &self,
        namespace: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<&Declaration> {
        if !visiting.is_empty() || self.lookup_depth.get() != 0 {
            return self.lookup_declaration(namespace, reference, visiting);
        }
        let key = (namespace.to_string(), reference.to_string());
        if let Some(result) = self.root_declarations.borrow().get(&key) {
            visiting.extend(result.visited.iter().cloned());
            return result
                .declaration
                .as_ref()
                .and_then(|key| self.entries.get(key));
        }
        let declaration = self.lookup_declaration(namespace, reference, visiting);
        self.root_declarations.borrow_mut().insert(
            key,
            DeclarationLookup {
                declaration: declaration.map(|entry| entry.key.clone()),
                visited: visiting.clone(),
            },
        );
        declaration
    }

    pub(super) fn lookup_declaration(
        &self,
        namespace: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<&Declaration> {
        let reference = reference
            .split("::")
            .map(|part| part.strip_prefix("r#").unwrap_or(part))
            .collect::<Vec<_>>()
            .join("::");
        let reference = reference.as_str();
        let mut scope = namespace;
        while let Some((parent, name)) = scope.rsplit_once("::") {
            if self
                .imports
                .get(parent)
                .is_some_and(|imports| imports.modules.contains(name))
                && self
                    .module_binding(parent, name, &mut BTreeSet::new())
                    .as_deref()
                    != Some(scope)
            {
                return None;
            }
            scope = parent;
        }
        let marker = format!("{namespace}|{reference}");
        let depth = self.lookup_depth.get();
        if depth > 128 || !visiting.insert(marker) {
            return None;
        }
        self.lookup_depth.set(depth + 1);
        let entry = self.resolve_path(namespace, reference, visiting);
        self.lookup_depth.set(depth);
        entry
    }

    pub(super) fn is_root_shadowed(&self, first: &str) -> bool {
        if self.names.contains_key(first) {
            return true;
        }
        if let Some(shadowed) = self.shadowed_roots.borrow().as_ref() {
            return shadowed.contains(first);
        }
        let mut shadowed = BTreeSet::new();
        for (scope, imports) in &self.imports {
            for module in &imports.modules {
                if self.roots.contains(module) {
                    shadowed.insert(module.clone());
                }
            }
            for (alias, target) in &imports.aliases {
                if self.roots.contains(alias) && (target != "self" || scope != alias) {
                    shadowed.insert(alias.clone());
                }
            }
        }
        let result = shadowed.contains(first);
        *self.shadowed_roots.borrow_mut() = Some(shadowed);
        result
    }

    pub(super) fn resolve_path(
        &self,
        namespace: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<&Declaration> {
        let parts = reference.split("::").collect::<Vec<_>>();
        let first = parts.first().copied()?;
        if first == "bevy"
            && parts.get(1) == Some(&"window")
            && !self.local_binding(namespace, "bevy")
        {
            return self.resolve("bevy_window", &parts[2..].join("::"), visiting);
        }
        if first == "crate" {
            let root = namespace.split("::").next()?;
            return self.resolve(root, &parts[1..].join("::"), visiting);
        }
        if first == "self" {
            return self.resolve(namespace, &parts[1..].join("::"), visiting);
        }
        if first == "super" {
            let parent = namespace.rsplit_once("::")?.0;
            return self.resolve(parent, &parts[1..].join("::"), visiting);
        }
        if parts.len() > 1 && self.roots.contains(first) {
            let shadowed = self.is_root_shadowed(first);
            let module = if shadowed {
                self.root_binding(namespace, first)?
            } else {
                first.to_string()
            };
            return self.resolve(&module, &parts[1..].join("::"), visiting);
        }
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if self.imports.get(current).is_some_and(|imports| {
                imports.ambiguous.contains(first) || imports.opaque_modules.contains(first)
            }) {
                return None;
            }
            if parts.len() > 1
                && self
                    .imports
                    .get(current)
                    .is_some_and(|imports| imports.modules.contains(first))
            {
                let module = self.module_binding(current, first, visiting)?;
                return self.resolve(&module, &parts[1..].join("::"), visiting);
            }
            let symbol = format!("{current}::{reference}");
            if self.symbols.contains_key(&symbol) {
                return self.symbol(&symbol, visiting);
            }
            if let Some(entry) = self.symbol(&symbol, visiting) {
                return Some(entry);
            }
            if let Some(imports) = self.imports.get(current) {
                if imports.ambiguous.contains(first) || imports.opaque_modules.contains(first) {
                    return None;
                }
                if parts.len() > 1 && imports.modules.contains(first) {
                    let module = self.module_binding(current, first, visiting)?;
                    return self.resolve(&module, &parts[1..].join("::"), visiting);
                }
                if let Some(target) = imports.aliases.get(first) {
                    let suffix = parts[1..].join("::");
                    let target = if suffix.is_empty() {
                        target.clone()
                    } else {
                        format!("{target}::{suffix}")
                    };
                    return self.resolve(current, &target, visiting);
                }
                if parts.len() > 1 {
                    scope = current.rsplit_once("::").map(|(parent, _)| parent);
                    continue;
                }
                let mut found: Option<&Declaration> = None;
                for prefix in &imports.globs {
                    if let Some(entry) =
                        self.resolve(current, &format!("{prefix}::{reference}"), visiting)
                    {
                        if found.is_some_and(|previous| previous.key != entry.key) {
                            return None;
                        }
                        found = Some(entry);
                    }
                }
                if found.is_some() {
                    return found;
                }
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        self.symbol(reference, visiting)
    }

    pub(super) fn root_binding(&self, namespace: &str, name: &str) -> Option<String> {
        let key = (namespace.to_string(), name.to_string());
        if let Some(binding) = self.root_bindings.borrow().get(&key) {
            return binding.clone();
        }
        let binding = self.lexical_root(namespace, name);
        self.root_bindings.borrow_mut().insert(key, binding.clone());
        binding
    }

    pub(super) fn lexical_root(&self, namespace: &str, name: &str) -> Option<String> {
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if let Some(imports) = self.imports.get(current) {
                if imports.ambiguous.contains(name) || imports.opaque_modules.contains(name) {
                    return None;
                }
                if imports
                    .aliases
                    .get(name)
                    .is_some_and(|target| target == name)
                {
                    return Some(name.to_string());
                }
                if let Some(module) = self.module_binding(current, name, &mut BTreeSet::new()) {
                    return Some(module);
                }
                if let Some(target) = imports.aliases.get(name)
                    && target.contains("::")
                    && let Some(root) = target.split("::").next()
                    && matches!(root, "std" | "core" | "alloc")
                    && self.external_root(current, root)
                {
                    return Some(target.clone());
                }
                if imports.aliases.contains_key(name)
                    || self.symbols.contains_key(&format!("{current}::{name}"))
                {
                    return None;
                }
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        Some(name.to_string())
    }

    pub(super) fn symbol(
        &self,
        symbol: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<&Declaration> {
        if let Some(keys) = self.symbols.get(symbol) {
            if keys.len() == 1 {
                return self.entries.get(&keys[0]);
            }
            return None;
        }
        if let Some(keys) = self.functions.get(symbol) {
            if keys.len() != 1 {
                return None;
            }
            let entry = self.entries.get(&keys[0])?;
            if entry.renderer {
                return Some(entry);
            }
        }
        let (namespace, name) = symbol.rsplit_once("::")?;
        let imports = self.imports.get(namespace)?;
        if imports.ambiguous.contains(name) || imports.opaque_modules.contains(name) {
            return None;
        }
        let target = imports.aliases.get(name)?;
        self.resolve(namespace, target, visiting)
    }
}
