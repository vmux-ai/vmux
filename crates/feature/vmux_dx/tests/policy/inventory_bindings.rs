use super::*;
use std::collections::BTreeSet;

impl Inventory {
    pub(super) fn contract_kind(
        &self,
        namespace: &str,
        path: &str,
        visiting: &mut BTreeSet<String>,
    ) -> Option<String> {
        if !visiting.insert(format!("{namespace}|{path}")) {
            return None;
        }
        let parts: Vec<_> = path.split("::").collect();
        if parts.len() == 1 {
            let mut scope = Some(namespace);
            while let Some(current) = scope {
                if let Some(imports) = self.imports.get(current) {
                    if imports.ambiguous.contains(path) || imports.opaque_modules.contains(path) {
                        return None;
                    }
                    if let Some(target) = imports.aliases.get(path) {
                        return self.contract_kind(current, target, visiting);
                    }
                }
                scope = current.rsplit_once("::").map(|(parent, _)| parent);
            }
            return None;
        }
        if parts.len() != 2
            || !matches!(
                parts[1],
                "ui_event"
                    | "ui_state"
                    | "ui_state_patch"
                    | "contract"
                    | "agent"
                    | "string_id"
                    | "app_plugin"
                    | "service_message"
                    | "ui_event_variants"
            )
        {
            return None;
        }
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if let Some(imports) = self.imports.get(current)
                && (imports.opaque_modules.contains(parts[0])
                    || imports.ambiguous.contains(parts[0]))
            {
                return None;
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        let root = if parts[0] == "crate" {
            namespace.split("::").next()?.to_string()
        } else {
            self.root_binding(namespace, parts[0])?
        };
        if root != "vmux_api" && root != "vmux_macro" {
            return None;
        }
        if parts[1] == "app_plugin" && root != "vmux_macro" {
            return None;
        }
        Some(parts[1].into())
    }

    pub(super) fn standard_result(&self, entry: &Declaration, reference: &str) -> bool {
        let mut parts = Vec::new();
        for part in reference.split("::") {
            parts.push(part.strip_prefix("r#").unwrap_or(part));
        }
        let reference = parts.join("::");
        let reference = reference.as_str();
        if entry.key.split('|').nth(1).is_some_and(|scope| {
            scope
                .split("::")
                .any(|part| part.starts_with("fn ") || part.starts_with("impl "))
        }) {
            return false;
        }
        let namespace = entry.namespace.as_str();
        if entry
            .generic_bindings
            .contains(reference.split("::").next().unwrap())
        {
            return false;
        }
        if matches!(
            reference,
            "std::result::Result" | "core::result::Result" | "std::io::Result"
        ) {
            return !self.local_binding(namespace, reference.split("::").next().unwrap());
        }
        if reference == "io::Result" {
            let mut scope = Some(namespace);
            while let Some(current) = scope {
                if self.symbols.contains_key(&format!("{current}::io")) {
                    return false;
                }
                if let Some(imports) = self.imports.get(current) {
                    if imports.ambiguous.contains("io") || imports.opaque_modules.contains("io") {
                        return false;
                    }
                    if let Some(target) = imports.aliases.get("io") {
                        return target == "std::io" && !self.local_binding(current, "std");
                    }
                    if self.exported_binding(current, "io", &mut BTreeSet::new()) {
                        return false;
                    }
                }
                scope = current.rsplit_once("::").map(|(parent, _)| parent);
            }
            return false;
        }
        if reference != "Result" {
            return false;
        }
        let mut scope = Some(namespace);
        while let Some(current) = scope {
            if self.symbols.contains_key(&format!("{current}::Result"))
                || self.symbols.contains_key(&format!("{current}::r#Result"))
            {
                return false;
            }
            if let Some(imports) = self.imports.get(current) {
                if imports.ambiguous.contains("Result") || imports.modules.contains("Result") {
                    return false;
                }
                if let Some(target) = imports.aliases.get("Result") {
                    return matches!(
                        target.as_str(),
                        "std::result::Result" | "core::result::Result" | "std::io::Result"
                    ) && !self.local_binding(current, target.split("::").next().unwrap());
                }
                for prefix in &imports.globs {
                    let root = prefix.split("::").next().unwrap();
                    if matches!(root, "crate" | "self" | "super")
                        || self.roots.contains(root)
                        || self.local_binding(current, root)
                    {
                        return false;
                    }
                }
            }
            scope = current.rsplit_once("::").map(|(parent, _)| parent);
        }
        true
    }

    pub(super) fn external_root(&self, namespace: &str, root: &str) -> bool {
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

    pub(super) fn external_type(&self, entry: &Declaration, reference: &str) -> bool {
        let first = reference.split("::").next().unwrap();
        if reference.rsplit("::").next() == Some("Result")
            || entry.generic_bindings.contains(first)
            || entry.key.split('|').nth(1).is_some_and(|scope| {
                scope
                    .split("::")
                    .any(|part| part.starts_with("fn ") || part.starts_with("impl "))
            })
        {
            return false;
        }
        if reference.contains("::") {
            return self.external_root(&entry.namespace, first);
        }
        let mut external = false;
        let mut scope = Some(entry.namespace.as_str());
        while let Some(namespace) = scope {
            if self
                .symbols
                .contains_key(&format!("{namespace}::{reference}"))
            {
                return false;
            }
            if let Some(imports) = self.imports.get(namespace) {
                if imports.ambiguous.contains(reference)
                    || imports.modules.contains(reference)
                    || imports.opaque_modules.contains(reference)
                {
                    return false;
                }
                if let Some(target) = imports.aliases.get(reference) {
                    return self.external_root(namespace, target.split("::").next().unwrap());
                }
                for prefix in &imports.globs {
                    if !self.external_root(namespace, prefix.split("::").next().unwrap()) {
                        return false;
                    }
                    external = true;
                }
            }
            scope = namespace.rsplit_once("::").map(|(parent, _)| parent);
        }
        external
    }

    pub(super) fn local_binding(&self, namespace: &str, name: &str) -> bool {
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

    pub(super) fn lookup_binding(&self, namespace: &str, name: &str) -> bool {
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

    pub(super) fn exported_binding(
        &self,
        namespace: &str,
        name: &str,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let mut cycle = false;
        self.exported_binding_tracked(namespace, name, visiting, &mut cycle)
    }

    pub(super) fn exported_binding_tracked(
        &self,
        namespace: &str,
        name: &str,
        visiting: &mut BTreeSet<String>,
        cycle: &mut bool,
    ) -> bool {
        let marker = format!("binding:{namespace}|{name}");
        if visiting.contains(&marker) {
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
                            || self.exported_binding_tracked(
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

    pub(super) fn glob_namespace_tracked(
        &self,
        namespace: &str,
        prefix: &str,
        visiting: &mut BTreeSet<String>,
        cycle: &mut bool,
    ) -> Option<String> {
        let marker = format!("path:{namespace}|{prefix}");
        if visiting.contains(&marker) {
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

    pub(super) fn lookup_namespace_tracked(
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

    pub(super) fn module_binding_tracked(
        &self,
        namespace: &str,
        name: &str,
        visiting: &mut BTreeSet<String>,
        cycle: &mut bool,
    ) -> Option<String> {
        let marker = format!("module:{namespace}|{name}");
        if visiting.contains(&marker) {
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

    pub(super) fn lookup_module_tracked(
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
}
