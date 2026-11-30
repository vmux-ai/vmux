use super::*;
use std::collections::{BTreeMap, BTreeSet};

impl Inventory {
    pub(super) fn chase_pub_reexport(
        &self,
        full_path: &str,
        is_function: bool,
    ) -> Option<&Declaration> {
        self.chase_pub_reexport_inner(full_path, is_function, &mut BTreeSet::new(), 0)
    }

    pub(super) fn chase_pub_reexport_inner(
        &self,
        full_path: &str,
        is_function: bool,
        seen: &mut BTreeSet<String>,
        depth: usize,
    ) -> Option<&Declaration> {
        if depth >= 8 || !seen.insert(full_path.to_string()) {
            return None;
        }
        let table = if is_function {
            &self.functions
        } else {
            &self.symbols
        };
        if let Some(keys) = table.get(full_path) {
            if keys.len() == 1 {
                return self.entries.get(&keys[0]);
            }
            return None;
        }
        let (module, tail) = full_path.rsplit_once("::")?;
        let imports = self.imports.get(module)?;
        if imports.ambiguous.contains(tail) || imports.opaque_modules.contains(tail) {
            return None;
        }
        if let Some(target) = imports.pub_aliases.get(tail) {
            let next = if target.contains("::") {
                let normalized = Self::normalize_relative_path(module, target);
                if self
                    .roots
                    .contains(normalized.split("::").next().unwrap_or(""))
                {
                    normalized
                } else {
                    format!("{module}::{normalized}")
                }
            } else {
                format!("{module}::{target}")
            };
            return self.chase_pub_reexport_inner(&next, is_function, seen, depth + 1);
        }
        let mut found: Option<&Declaration> = None;
        for glob in &imports.pub_globs {
            let base = Self::normalize_relative_path(module, glob);
            let base = if self.roots.contains(base.split("::").next().unwrap_or("")) {
                base
            } else {
                format!("{module}::{base}")
            };
            let candidate = format!("{base}::{tail}");
            if let Some(entry) =
                self.chase_pub_reexport_inner(&candidate, is_function, &mut seen.clone(), depth + 1)
            {
                if found.is_some_and(|prev| prev.key != entry.key) {
                    return None;
                }
                found = Some(entry);
            }
        }
        found
    }

    pub(super) fn resolve_direct_import_function(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<&Declaration> {
        let imports = self.imports.get(namespace);
        if let Some((first, rest)) = name.split_once("::") {
            if let Some(imports) = imports {
                if imports.ambiguous.contains(first) || imports.opaque_modules.contains(first) {
                    return None;
                }
                if let Some(target) = imports.aliases.get(first) {
                    let base = Self::normalize_relative_path(namespace, target);
                    let candidate = format!("{base}::{rest}");
                    return self.chase_pub_reexport(&candidate, true);
                }
            }
            let normalized = Self::normalize_relative_path(namespace, name);
            if let Some(found) = self.chase_pub_reexport(&normalized, true) {
                return Some(found);
            }
            let local = format!("{namespace}::{name}");
            return self.chase_pub_reexport(&local, true);
        }
        let imports = imports?;
        if imports.ambiguous.contains(name)
            || imports.modules.contains(name)
            || imports.opaque_modules.contains(name)
        {
            return None;
        }
        if let Some(target) = imports.aliases.get(name) {
            let normalized = Self::normalize_relative_path(namespace, target);
            let candidate = if self
                .roots
                .contains(normalized.split("::").next().unwrap_or(""))
            {
                normalized
            } else {
                format!("{namespace}::{normalized}")
            };
            return self.chase_pub_reexport(&candidate, true);
        }
        let mut found: Option<&Declaration> = None;
        for glob in &imports.globs {
            let base = Self::normalize_relative_path(namespace, glob);
            let candidate = format!("{base}::{name}");
            if let Some(entry) = self.chase_pub_reexport(&candidate, true) {
                if found.is_some_and(|prev| prev.key != entry.key) {
                    return None;
                }
                found = Some(entry);
            }
        }
        found
    }

    pub(super) fn resolve_direct_import_symbol(
        &self,
        namespace: &str,
        path: &str,
    ) -> Option<&Declaration> {
        let imports = self.imports.get(namespace)?;
        let first = path.split("::").next()?;
        if imports.ambiguous.contains(first) || imports.opaque_modules.contains(first) {
            return None;
        }
        if let Some(target) = imports.aliases.get(first) {
            let base = Self::normalize_relative_path(namespace, target);
            let base = if self.roots.contains(base.split("::").next().unwrap_or("")) {
                base
            } else {
                format!("{namespace}::{base}")
            };
            if let Some((_, rest)) = path.split_once("::") {
                let full = format!("{base}::{rest}");
                let mut current = full.as_str();
                loop {
                    if let Some(found) = self.chase_pub_reexport(current, false) {
                        return Some(found);
                    }
                    let Some((prefix, _)) = current.rsplit_once("::") else {
                        break;
                    };
                    current = prefix;
                }
                return None;
            }
            return self.chase_pub_reexport(&base, false);
        }
        if path.contains("::") {
            let normalized = Self::normalize_relative_path(namespace, path);
            let mut current = normalized.as_str();
            loop {
                if let Some(found) = self.chase_pub_reexport(current, false) {
                    return Some(found);
                }
                let Some((prefix, _)) = current.rsplit_once("::") else {
                    break;
                };
                current = prefix;
            }
            let local = format!("{namespace}::{path}");
            let mut current = local.as_str();
            loop {
                if let Some(found) = self.chase_pub_reexport(current, false) {
                    return Some(found);
                }
                let Some((prefix, _)) = current.rsplit_once("::") else {
                    break;
                };
                current = prefix;
            }
            return None;
        }
        if imports.modules.contains(first) {
            return None;
        }
        let mut found: Option<&Declaration> = None;
        for glob in &imports.globs {
            let base = Self::normalize_relative_path(namespace, glob);
            let candidate = format!("{base}::{first}");
            if let Some(entry) = self.chase_pub_reexport(&candidate, false) {
                if found.is_some_and(|prev| prev.key != entry.key) {
                    return None;
                }
                found = Some(entry);
            }
        }
        found
    }

    pub(super) fn collect_renderer_roots(&self) -> BTreeSet<String> {
        let mut renderers = BTreeSet::new();
        let mut queue = Vec::new();
        for entry in self.entries.values() {
            if !entry.production {
                continue;
            }
            if self.typed_page(entry) {
                for (_, component) in &entry.page_components {
                    let Some(target) =
                        self.function_reference(&entry.namespace, component, &mut BTreeSet::new())
                    else {
                        continue;
                    };
                    if self.real_dioxus_component(target) && renderers.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                    }
                }
            }
            if !entry.launch_components.is_empty() && self.has_dioxus_launch_builder(entry) {
                for component in &entry.launch_components {
                    let Some(target) =
                        self.function_reference(&entry.namespace, component, &mut BTreeSet::new())
                    else {
                        continue;
                    };
                    if self.real_dioxus_component(target) && renderers.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                    }
                }
            }
        }
        while let Some(parent_key) = queue.pop() {
            let parent = &self.entries[&parent_key];
            for child_path in &parent.rendered {
                let Some(child) = self
                    .function_reference(&parent.namespace, child_path, &mut BTreeSet::new())
                    .or_else(|| self.resolve_direct_import_function(&parent.namespace, child_path))
                else {
                    continue;
                };
                if self.real_dioxus_component(child) && renderers.insert(child.key.clone()) {
                    queue.push(child.key.clone());
                }
            }
            let parent_crate = parent.namespace.split("::").next();
            for path in parent
                .reference_paths
                .iter()
                .chain(parent.field_paths.iter())
            {
                let Some(catalog) = self.resolve_path_or_prefix(&parent.namespace, path) else {
                    continue;
                };
                if catalog.namespace.split("::").next() != parent_crate {
                    continue;
                }
                if self.real_story_catalog(catalog) {
                    for component in &catalog.story_components {
                        let Some(child) = self.function_reference(
                            &catalog.namespace,
                            component,
                            &mut BTreeSet::new(),
                        ) else {
                            continue;
                        };
                        if self.real_dioxus_component(child) && renderers.insert(child.key.clone())
                        {
                            queue.push(child.key.clone());
                        }
                    }
                }
                if self.real_routable_enum(catalog) {
                    renderers.insert(catalog.key.clone());
                    for component in &catalog.routable_components {
                        let Some(child) = self.function_reference(
                            &catalog.namespace,
                            component,
                            &mut BTreeSet::new(),
                        ) else {
                            continue;
                        };
                        if self.real_dioxus_component(child) && renderers.insert(child.key.clone())
                        {
                            queue.push(child.key.clone());
                        }
                    }
                }
            }
        }
        renderers
    }

    pub(super) fn real_story_catalog(&self, entry: &Declaration) -> bool {
        entry.production
            && matches!(entry.kind, Kind::Enum)
            && !entry.local
            && !entry.dynamic
            && !entry.opaque
            && !entry.story_components.is_empty()
            && entry.contract_paths.iter().any(|path| {
                self.function_reference(&entry.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|attr| {
                        attr.key == "crates/util/vmux_macro/src/lib.rs||fn:story_catalog"
                            && attr.reference_paths.contains("proc_macro_attribute")
                    })
            })
    }

    pub(super) fn resolve_path_or_prefix(
        &self,
        namespace: &str,
        path: &str,
    ) -> Option<&Declaration> {
        let mut current = path;
        loop {
            if let Some(target) = self.resolve(namespace, current, &mut BTreeSet::new()) {
                return Some(target);
            }
            let (prefix, _) = current.rsplit_once("::")?;
            current = prefix;
        }
    }

    pub(super) fn collect_renderer_helpers(
        &self,
        renderers: &BTreeSet<String>,
    ) -> BTreeSet<String> {
        let mut renderer_crates: BTreeSet<&str> = renderers
            .iter()
            .filter_map(|key| self.entries[key].namespace.split("::").next())
            .collect();
        if !renderer_crates.is_empty() {
            let mut imported_crates = Vec::new();
            for key in renderers {
                let entry = &self.entries[key];
                if let Some(imports) = self.imports.get(&entry.namespace) {
                    for target in imports.aliases.values().chain(imports.globs.iter()) {
                        let first = target.split("::").next().unwrap_or("");
                        if self.roots.contains(first) {
                            imported_crates.push(first);
                        }
                    }
                }
            }
            for krate in imported_crates {
                renderer_crates.insert(krate);
            }
        }
        let hook_wrapped = self.collect_hook_wrapped_structs(&renderer_crates);
        let mut helper_type_names = BTreeSet::new();
        let mut helper_fn_names = BTreeSet::new();
        for entry in self.entries.values() {
            if !entry
                .namespace
                .split("::")
                .next()
                .is_some_and(|krate| renderer_crates.contains(krate))
                || !self.renderer_helper_candidate_with(entry, hook_wrapped.contains(&entry.key))
            {
                continue;
            }
            if matches!(entry.kind, Kind::Function) {
                helper_fn_names.insert(entry.name.clone());
            } else {
                helper_type_names.insert(entry.name.clone());
            }
        }
        loop {
            let before = helper_type_names.len() + helper_fn_names.len();
            for imports in self.imports.values() {
                for (alias, target) in &imports.aliases {
                    let tail = target.rsplit("::").next().unwrap_or(target);
                    if helper_type_names.contains(tail) {
                        helper_type_names.insert(alias.clone());
                    }
                    if helper_fn_names.contains(tail) {
                        helper_fn_names.insert(alias.clone());
                    }
                }
            }
            if helper_type_names.len() + helper_fn_names.len() == before {
                break;
            }
        }
        let mut candidates = BTreeSet::new();
        let mut queue: Vec<String> = renderers.iter().cloned().collect();
        while let Some(owner_key) = queue.pop() {
            let owner = &self.entries[&owner_key];
            let mut sources = vec![owner];
            if matches!(owner.kind, Kind::Struct | Kind::Enum) {
                for implementation in self.implementations(owner) {
                    if implementation.production {
                        sources.push(implementation);
                    }
                }
            }
            for source in sources {
                for path in source
                    .field_paths
                    .iter()
                    .chain(source.reference_paths.iter())
                {
                    let has_type = path
                        .split("::")
                        .any(|segment| helper_type_names.contains(segment));
                    let tail = path.rsplit("::").next().unwrap_or(path);
                    let has_fn = helper_fn_names.contains(tail);
                    if !has_type && !has_fn {
                        continue;
                    }
                    let target = if has_type {
                        self.resolve_path_or_prefix(&source.namespace, path)
                            .or_else(|| self.resolve_direct_import_symbol(&source.namespace, path))
                    } else {
                        None
                    }
                    .or_else(|| {
                        if has_fn {
                            self.function_reference(&source.namespace, path, &mut BTreeSet::new())
                                .or_else(|| {
                                    self.resolve_direct_import_function(&source.namespace, path)
                                })
                        } else {
                            None
                        }
                    });
                    let Some(target) = target else {
                        continue;
                    };
                    if !target
                        .namespace
                        .split("::")
                        .next()
                        .is_some_and(|krate| renderer_crates.contains(krate))
                        || !self.renderer_helper_candidate_with(
                            target,
                            hook_wrapped.contains(&target.key),
                        )
                    {
                        continue;
                    }
                    if candidates.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                    }
                }
            }
        }
        self.prune_renderer_helpers(renderers, candidates)
    }

    pub(super) fn renderer_external_referencers(
        &self,
        renderers: &BTreeSet<String>,
        candidates: &BTreeSet<String>,
    ) -> BTreeMap<String, BTreeSet<String>> {
        let mut candidate_type_names = BTreeSet::new();
        let mut candidate_fn_names = BTreeSet::new();
        for key in candidates {
            let entry = &self.entries[key];
            if matches!(entry.kind, Kind::Function) {
                candidate_fn_names.insert(entry.name.clone());
            } else {
                candidate_type_names.insert(entry.name.clone());
            }
        }
        loop {
            let before = candidate_type_names.len() + candidate_fn_names.len();
            for imports in self.imports.values() {
                for (alias, target) in &imports.aliases {
                    let tail = target.rsplit("::").next().unwrap_or(target);
                    if candidate_type_names.contains(tail) {
                        candidate_type_names.insert(alias.clone());
                    }
                    if candidate_fn_names.contains(tail) {
                        candidate_fn_names.insert(alias.clone());
                    }
                }
            }
            if candidate_type_names.len() + candidate_fn_names.len() == before {
                break;
            }
        }
        let mut referencers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for entry in self.entries.values() {
            if !entry.production || renderers.contains(&entry.key) {
                continue;
            }
            let caller_key = if matches!(entry.kind, Kind::Impl) {
                entry
                    .owner
                    .as_deref()
                    .and_then(|owner| self.resolve(&entry.namespace, owner, &mut BTreeSet::new()))
                    .map_or_else(|| entry.key.clone(), |resolved| resolved.key.clone())
            } else {
                entry.key.clone()
            };
            for path in entry.field_paths.iter().chain(entry.reference_paths.iter()) {
                let has_type = path
                    .split("::")
                    .any(|segment| candidate_type_names.contains(segment));
                let tail = path.rsplit("::").next().unwrap_or(path);
                let has_fn = candidate_fn_names.contains(tail);
                if !has_type && !has_fn {
                    continue;
                }
                let target = if has_type {
                    self.resolve_path_or_prefix(&entry.namespace, path)
                } else {
                    None
                }
                .or_else(|| {
                    if has_fn {
                        self.function_reference(&entry.namespace, path, &mut BTreeSet::new())
                    } else {
                        None
                    }
                });
                let Some(target) = target else {
                    continue;
                };
                if !candidates.contains(&target.key) || target.key == caller_key {
                    continue;
                }
                referencers
                    .entry(target.key.clone())
                    .or_default()
                    .insert(caller_key.clone());
            }
        }
        referencers
    }

    pub(super) fn prune_renderer_helpers(
        &self,
        renderers: &BTreeSet<String>,
        mut candidates: BTreeSet<String>,
    ) -> BTreeSet<String> {
        if candidates.is_empty() {
            return BTreeSet::new();
        }
        let external_referencers = self.renderer_external_referencers(renderers, &candidates);
        loop {
            let mut removed = Vec::new();
            for key in &candidates {
                let entry = &self.entries[key];
                let non_ui_caller = external_referencers.get(key).is_some_and(|callers| {
                    callers.iter().any(|caller| !candidates.contains(caller))
                });
                let bad_field = matches!(entry.kind, Kind::Struct)
                    && entry.field_paths.iter().any(|path| {
                        self.resolve(&entry.namespace, path, &mut BTreeSet::new())
                            .or_else(|| self.resolve_direct_import_symbol(&entry.namespace, path))
                            .is_some_and(|field| {
                                field.key != entry.key
                                    && !(field.contract
                                        || field.projection
                                        || field.ecs && self.used(field)
                                        || self.serde_dto_candidate(field)
                                        || self.value_handle_candidate(field)
                                        || candidates.contains(&field.key))
                            })
                    });
                if non_ui_caller || bad_field {
                    removed.push(key.clone());
                }
            }
            if removed.is_empty() {
                break;
            }
            for key in removed {
                candidates.remove(&key);
            }
        }
        self.finalize_renderer_helpers(renderers, &candidates)
    }

    pub(super) fn finalize_renderer_helpers(
        &self,
        renderers: &BTreeSet<String>,
        surviving: &BTreeSet<String>,
    ) -> BTreeSet<String> {
        let mut surviving_type_names = BTreeSet::new();
        let mut surviving_fn_names = BTreeSet::new();
        for key in surviving {
            let entry = &self.entries[key];
            if matches!(entry.kind, Kind::Function) {
                surviving_fn_names.insert(entry.name.as_str());
            } else {
                surviving_type_names.insert(entry.name.as_str());
            }
        }
        let mut reachable = BTreeSet::new();
        let mut queue: Vec<String> = renderers.iter().cloned().collect();
        while let Some(owner_key) = queue.pop() {
            let owner = &self.entries[&owner_key];
            let mut sources = vec![owner];
            if matches!(owner.kind, Kind::Struct | Kind::Enum) {
                for implementation in self.implementations(owner) {
                    if implementation.production {
                        sources.push(implementation);
                    }
                }
            }
            for source in sources {
                for path in source
                    .field_paths
                    .iter()
                    .chain(source.reference_paths.iter())
                {
                    let has_type = path
                        .split("::")
                        .any(|segment| surviving_type_names.contains(segment));
                    let tail = path.rsplit("::").next().unwrap_or(path);
                    let has_fn = surviving_fn_names.contains(tail);
                    if !has_type && !has_fn {
                        continue;
                    }
                    let target = if has_type {
                        self.resolve_path_or_prefix(&source.namespace, path)
                            .or_else(|| self.resolve_direct_import_symbol(&source.namespace, path))
                    } else {
                        None
                    }
                    .or_else(|| {
                        if has_fn {
                            self.function_reference(&source.namespace, path, &mut BTreeSet::new())
                                .or_else(|| {
                                    self.resolve_direct_import_function(&source.namespace, path)
                                })
                        } else {
                            None
                        }
                    });
                    let Some(target) = target else {
                        continue;
                    };
                    if surviving.contains(&target.key) && reachable.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                    }
                }
            }
        }
        let mut helpers = reachable.clone();
        for key in &reachable {
            let entry = &self.entries[key];
            if matches!(entry.kind, Kind::Struct | Kind::Enum) {
                for implementation in self.implementations(entry) {
                    if implementation.production {
                        helpers.insert(implementation.key.clone());
                    }
                }
            }
        }
        helpers
    }
}
