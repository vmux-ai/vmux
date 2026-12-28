use std::collections::BTreeSet;

use super::{Declaration, DeclarationLookup, Inventory};

impl Inventory {
    pub(super) fn resolve_function(
        &self,
        symbol: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<&Declaration> {
        if self.lookup_ready
            && let Some(last) = symbol.rsplit("::").next()
            && !self.function_or_alias_names.contains(last)
        {
            return None;
        }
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

    fn function_reference_uncached(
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

    fn lookup_declaration(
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

    fn is_root_shadowed(&self, first: &str) -> bool {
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

    fn resolve_path(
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

    fn root_binding(&self, namespace: &str, name: &str) -> Option<String> {
        let key = (namespace.to_string(), name.to_string());
        if let Some(binding) = self.root_bindings.borrow().get(&key) {
            return binding.clone();
        }
        let binding = self.lexical_root(namespace, name);
        self.root_bindings.borrow_mut().insert(key, binding.clone());
        binding
    }

    fn lexical_root(&self, namespace: &str, name: &str) -> Option<String> {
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

    fn symbol(&self, symbol: &str, visiting: &mut BTreeSet<String>) -> Option<&Declaration> {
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

    fn external_root(&self, namespace: &str, root: &str) -> bool {
        if matches!(root, "crate" | "self" | "super") {
            return false;
        }
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if let Some(imports) = self.imports.get(current) {
                if imports.opaque_modules.contains(root) || imports.ambiguous.contains(root) {
                    return false;
                }
                if imports.modules.contains(root)
                    && self
                        .module_binding(current, root, &mut BTreeSet::new())
                        .is_none()
                {
                    return false;
                }
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        let Some(binding) = self.root_binding(namespace, root) else {
            return false;
        };
        !self.roots.contains(binding.split("::").next().unwrap())
    }

    fn local_binding(&self, namespace: &str, name: &str) -> bool {
        if !self.lookup_ready {
            return self.lookup_binding(namespace, name);
        }
        let key = (namespace.to_string(), name.to_string());
        if let Some(result) = self.local_bindings.borrow().get(&key) {
            return *result;
        }
        let result = self.lookup_binding(namespace, name);
        self.local_bindings.borrow_mut().insert(key, result);
        result
    }

    fn lookup_binding(&self, namespace: &str, name: &str) -> bool {
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if self.symbols.contains_key(&format!("{current}::{name}"))
                || self.symbols.contains_key(&format!("{current}::r#{name}"))
            {
                return true;
            }
            if let Some(imports) = self.imports.get(current)
                && (imports.aliases.contains_key(name) || imports.modules.contains(name))
            {
                return true;
            }
            if self.exported_binding(current, name, &mut BTreeSet::new()) {
                return true;
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        false
    }

    fn exported_binding(
        &self,
        namespace: &str,
        name: &str,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let mut cycle = false;
        self.exported_binding_tracked(namespace, name, visiting, &mut cycle)
    }

    fn exported_binding_tracked(
        &self,
        namespace: &str,
        name: &str,
        visiting: &mut BTreeSet<String>,
        cycle: &mut bool,
    ) -> bool {
        let marker = format!("binding:{namespace}|{name}");
        if visiting.len() > 64 || visiting.contains(&marker) {
            *cycle = true;
            return false;
        }
        let cache_key = (namespace.to_string(), name.to_string());
        if let Some(cached) = self.exported_binding_cache.borrow().get(&cache_key) {
            return *cached;
        }
        let top_level = visiting.is_empty();
        visiting.insert(marker);
        let mut local_cycle = false;
        let result = if self.symbols.contains_key(&format!("{namespace}::{name}"))
            || self.symbols.contains_key(&format!("{namespace}::r#{name}"))
        {
            true
        } else if let Some(imports) = self.imports.get(namespace) {
            if imports.aliases.contains_key(name) || imports.modules.contains(name) {
                true
            } else {
                let mut found = false;
                for prefix in &imports.globs {
                    let Some(source) = self.glob_namespace_tracked(
                        namespace,
                        prefix,
                        &mut visiting.clone(),
                        &mut local_cycle,
                    ) else {
                        let first = prefix.split("::").next().unwrap();
                        if matches!(first, "crate" | "self" | "super")
                            || self.roots.contains(first)
                            || (self.lookup_ready && self.module_or_alias_names.contains(first)
                                || !self.lookup_ready)
                                && self.exported_binding_tracked(
                                    namespace,
                                    first,
                                    visiting,
                                    &mut local_cycle,
                                )
                        {
                            found = true;
                            break;
                        }
                        continue;
                    };
                    if self.exported_binding_tracked(&source, name, visiting, &mut local_cycle) {
                        found = true;
                        break;
                    }
                }
                found
            }
        } else {
            false
        };
        if local_cycle {
            *cycle = true;
        }
        if top_level || !local_cycle {
            self.exported_binding_cache
                .borrow_mut()
                .insert(cache_key, result);
        }
        result
    }

    pub(super) fn glob_namespace(
        &self,
        namespace: &str,
        prefix: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<String> {
        let mut cycle = false;
        self.glob_namespace_tracked(namespace, prefix, visiting, &mut cycle)
    }

    fn glob_namespace_tracked(
        &self,
        namespace: &str,
        prefix: &str,
        visiting: &mut BTreeSet<String>,
        cycle: &mut bool,
    ) -> Option<String> {
        let marker = format!("path:{namespace}|{prefix}");
        if visiting.len() > 64 || visiting.contains(&marker) {
            *cycle = true;
            return None;
        }
        let key = (namespace.to_string(), prefix.to_string());
        if let Some(result) = self.root_namespaces.borrow().get(&key) {
            return result.clone();
        }
        let top_level = visiting.is_empty();
        let mut local_cycle = false;
        let result = self.lookup_namespace_tracked(namespace, prefix, visiting, &mut local_cycle);
        if local_cycle {
            *cycle = true;
        }
        if top_level || !local_cycle {
            self.root_namespaces
                .borrow_mut()
                .insert(key, result.clone());
        }
        result
    }

    fn lookup_namespace_tracked(
        &self,
        namespace: &str,
        prefix: &str,
        visiting: &mut BTreeSet<String>,
        cycle: &mut bool,
    ) -> Option<String> {
        let mut scoped = visiting.clone();
        let visiting = &mut scoped;
        if !visiting.insert(format!("path:{namespace}|{prefix}")) {
            *cycle = true;
            return None;
        }
        let mut parts = prefix.split("::");
        let first = parts.next()?;
        let mut current = match first {
            "crate" => namespace.split("::").next()?.to_string(),
            "self" => namespace.to_string(),
            "super" => namespace.rsplit_once("::")?.0.to_string(),
            _ => {
                let mut scope = Some(namespace);
                let mut found = None;
                while let Some(parent) = scope {
                    if let Some(module) =
                        self.module_binding_tracked(parent, first, visiting, cycle)
                    {
                        found = Some(module);
                        break;
                    }
                    if self.exported_binding_tracked(parent, first, &mut visiting.clone(), cycle) {
                        return None;
                    }
                    scope = parent.rsplit_once("::").map(|(parent, _)| parent);
                }
                match found {
                    Some(module) => module,
                    None if self.roots.contains(first) => first.to_string(),
                    None => return None,
                }
            }
        };
        for part in parts {
            if part == "super" {
                current = current.rsplit_once("::")?.0.to_string();
            } else {
                current = self.module_binding_tracked(&current, part, visiting, cycle)?;
            }
        }
        Some(current)
    }

    pub(super) fn module_binding(
        &self,
        namespace: &str,
        name: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<String> {
        let mut cycle = false;
        self.module_binding_tracked(namespace, name, visiting, &mut cycle)
    }

    fn module_binding_tracked(
        &self,
        namespace: &str,
        name: &str,
        visiting: &mut BTreeSet<String>,
        cycle: &mut bool,
    ) -> Option<String> {
        if self.lookup_ready && !self.module_or_alias_names.contains(name) {
            return None;
        }
        let marker = format!("module:{namespace}|{name}");
        if visiting.len() > 64 || visiting.contains(&marker) {
            *cycle = true;
            return None;
        }
        let key = (namespace.to_string(), name.to_string());
        if let Some(result) = self.root_modules.borrow().get(&key) {
            return result.clone();
        }
        let top_level = visiting.is_empty();
        let mut local_cycle = false;
        let result = self.lookup_module_tracked(namespace, name, visiting, &mut local_cycle);
        if local_cycle {
            *cycle = true;
        }
        if top_level || !local_cycle {
            self.root_modules.borrow_mut().insert(key, result.clone());
        }
        result
    }

    fn lookup_module_tracked(
        &self,
        namespace: &str,
        name: &str,
        visiting: &mut BTreeSet<String>,
        cycle: &mut bool,
    ) -> Option<String> {
        let mut scoped = visiting.clone();
        let visiting = &mut scoped;
        if !visiting.insert(format!("module:{namespace}|{name}")) {
            *cycle = true;
            return None;
        }
        let imports = self.imports.get(namespace)?;
        if imports.ambiguous.contains(name) || imports.opaque_modules.contains(name) {
            return None;
        }
        if imports.modules.contains(name) {
            if let Some(paths) = imports.module_sources.get(name) {
                let mut bound = None;
                for path in paths {
                    let Some(source) = self.usage.get(path) else {
                        continue;
                    };
                    let candidates = self.module_namespaces.get(path)?;
                    if candidates.len() != 1
                        || candidates.first() != Some(&source.namespace)
                        || bound.is_some()
                    {
                        return None;
                    }
                    bound = Some(source.namespace.clone());
                }
                return bound;
            }
            return Some(format!("{namespace}::{name}"));
        }
        if let Some(target) = imports.aliases.get(name) {
            return self.glob_namespace_tracked(namespace, target, visiting, cycle);
        }
        let mut found = None;
        for prefix in &imports.globs {
            let Some(source) =
                self.glob_namespace_tracked(namespace, prefix, &mut visiting.clone(), cycle)
            else {
                continue;
            };
            if let Some(module) = self.module_binding_tracked(&source, name, visiting, cycle) {
                if found.as_ref().is_some_and(|previous| *previous != module) {
                    return None;
                }
                found = Some(module);
            }
        }
        found
    }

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

    fn framework_handle_uncached(
        &self,
        namespace: &str,
        reference: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<String> {
        let parts = reference.split("::").collect::<Vec<_>>();
        if parts.len() > 1
            && !matches!(
                parts.last().copied(),
                Some("component" | "Plugin" | "QueryData")
            )
        {
            return None;
        }
        if !visiting.insert(format!("handle:{namespace}|{reference}"))
            || self
                .resolve(namespace, reference, &mut BTreeSet::new())
                .is_some()
        {
            return None;
        }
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
                "Plugin" => matches!(
                    prefix,
                    "bevy_app" | "bevy_app::prelude" | "bevy::app" | "bevy::prelude"
                ),
                "QueryData" => matches!(
                    prefix,
                    "bevy_ecs::query"
                        | "bevy_ecs::prelude"
                        | "bevy::ecs::query"
                        | "bevy::ecs::prelude"
                        | "bevy::prelude"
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
                if matches!(reference, "component" | "Plugin" | "QueryData") {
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
        found
    }

    fn resolve_glob_module(&self, namespace: &str, prefix: &str) -> Option<String> {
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

    fn local_glob_free_of(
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

    fn normalize_relative_path(namespace: &str, target: &str) -> String {
        if let Some(rest) = target.strip_prefix("crate::") {
            let krate = namespace.split("::").next().unwrap_or(namespace);
            return format!("{krate}::{rest}");
        }
        if let Some(rest) = target.strip_prefix("self::") {
            return format!("{namespace}::{rest}");
        }
        if target.starts_with("super::") {
            let mut base: Vec<&str> = namespace.split("::").collect();
            let mut rest = target;
            while let Some(next) = rest.strip_prefix("super::") {
                if base.len() > 1 {
                    base.pop();
                }
                rest = next;
            }
            return format!("{}::{rest}", base.join("::"));
        }
        target.to_string()
    }
}
