use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

impl Inventory {
    #[inline(never)]
    pub(super) fn automatic_boundary(&self, entry: &Declaration) -> bool {
        self.compiler_registration(entry)
            || self.registered_compiler_owner(entry)
            || self.automatic_compiler_helper(entry)
            || self.fixture_lock(entry)
            || self.framework_bootstrap(entry)
            || self.manifest_source(entry)
            || self.typed_page(entry)
            || self.host_page_marker(entry)
            || self.store_schema(entry)
            || self.automatic_renderer(entry)
            || self.automatic_job_adapter(entry)
            || self.automatic_ecs_command(entry)
            || self.automatic_serde_dto(entry)
            || self.automatic_contract_conversion(entry)
            || self.automatic_inventory_macro(entry)
            || self.automatic_pre_world_boundary(entry)
            || self.automatic_binary_entrypoint(entry)
            || self.automatic_error_type(entry)
            || self.automatic_stateless_adapter(entry)
            || self.automatic_value_handle(entry)
            || self.automatic_drop_guard(entry)
            || self.automatic_cef_ffi(entry)
            || self.automatic_ui_state_projection(entry)
            || self.automatic_tuple_event_list(entry)
            || self.automatic_parser_visitor(entry)
            || self.automatic_static_trait(entry)
            || self.automatic_native_io_adapter(entry)
            || self.automatic_adapter_helper(entry)
            || self.automatic_ui_transport_projection(entry)
            || self.automatic_schedule_label(entry)
            || self.automatic_reflect_type_data(entry)
            || self.automatic_app_extension(entry)
            || self.automatic_plugin_group(entry)
            || self.automatic_app_plugin_enum(entry)
    }

    pub(super) fn automatic_plugin_group(&self, entry: &Declaration) -> bool {
        if !entry.production || entry.local || entry.dynamic || entry.opaque || entry.projection {
            return false;
        }
        let is_pg_impl = |imp: &Declaration| {
            imp.production
                && matches!(imp.kind, Kind::Impl)
                && !imp.local
                && !imp.dynamic
                && !imp.opaque
                && imp.implemented_trait.as_deref().is_some_and(|tr| {
                    self.framework_handle(&imp.namespace, tr, &mut BTreeSet::new())
                        .as_deref()
                        == Some("PluginGroup")
                })
        };
        match entry.kind {
            Kind::Struct => {
                entry.field_types.is_empty()
                    && self.implementations(entry).into_iter().any(is_pg_impl)
            }
            Kind::Impl => {
                is_pg_impl(entry)
                    && entry
                        .owner
                        .as_deref()
                        .and_then(|owner| {
                            self.resolve(&entry.namespace, owner, &mut BTreeSet::new())
                        })
                        .is_some_and(|owner| {
                            owner.production
                                && matches!(owner.kind, Kind::Struct)
                                && owner.field_types.is_empty()
                        })
            }
            _ => false,
        }
    }

    pub(super) fn automatic_app_plugin_enum(&self, entry: &Declaration) -> bool {
        entry.production
            && matches!(entry.kind, Kind::Enum)
            && !entry.local
            && !entry.dynamic
            && !entry.opaque
            && entry.contract_paths.iter().any(|path| {
                self.function_reference(&entry.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|attr| {
                        attr.key == "crates/util/vmux_macro/src/lib.rs||fn:app_plugin"
                            && attr.reference_paths.contains("proc_macro_attribute")
                    })
            })
    }

    pub(super) fn automatic_schedule_label(&self, entry: &Declaration) -> bool {
        entry.production
            && matches!(entry.kind, Kind::Struct | Kind::Enum)
            && !entry.local
            && !entry.dynamic
            && !entry.opaque
            && entry.field_types.is_empty()
            && entry.derive_paths.iter().any(|path| {
                self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("ScheduleLabel")
            })
    }

    pub(super) fn automatic_reflect_type_data(&self, entry: &Declaration) -> bool {
        if !entry.production || entry.local || entry.dynamic || entry.opaque || entry.projection {
            return false;
        }
        let is_from_type_impl = |imp: &Declaration| {
            imp.production
                && matches!(imp.kind, Kind::Impl)
                && imp.implemented_trait.as_deref().is_some_and(|tr| {
                    self.external_path(&imp.namespace, tr, &mut BTreeSet::new())
                        .is_some_and(|resolved| {
                            matches!(
                                resolved.as_str(),
                                "bevy_reflect::FromType"
                                    | "bevy::reflect::FromType"
                                    | "bevy::prelude::FromType"
                                    | "bevy_reflect::CreateTypeData"
                                    | "bevy::reflect::CreateTypeData"
                                    | "bevy::prelude::CreateTypeData"
                            )
                        })
                })
        };
        match entry.kind {
            Kind::Struct => self
                .implementations(entry)
                .into_iter()
                .any(is_from_type_impl),
            Kind::Impl => {
                if is_from_type_impl(entry) {
                    return true;
                }
                entry
                    .owner
                    .as_deref()
                    .and_then(|owner| self.resolve(&entry.namespace, owner, &mut BTreeSet::new()))
                    .is_some_and(|owner| {
                        owner.production
                            && matches!(owner.kind, Kind::Struct)
                            && self
                                .implementations(owner)
                                .into_iter()
                                .any(is_from_type_impl)
                    })
            }
            _ => false,
        }
    }

    pub(super) fn automatic_app_extension(&self, entry: &Declaration) -> bool {
        if !entry.production || entry.local || entry.dynamic || entry.opaque || entry.projection {
            return false;
        }
        let is_app_ext_impl = |imp: &Declaration| {
            imp.production
                && matches!(imp.kind, Kind::Impl)
                && !imp.local
                && !imp.dynamic
                && !imp.opaque
                && imp.owner.as_deref().is_some_and(|owner| {
                    self.framework_handle(&imp.namespace, owner, &mut BTreeSet::new())
                        .as_deref()
                        == Some("App")
                })
                && imp.implemented_trait.as_deref().is_some_and(|tr| {
                    self.resolve(&imp.namespace, tr, &mut BTreeSet::new())
                        .is_some_and(|trait_decl| {
                            trait_decl.production
                                && matches!(trait_decl.kind, Kind::Trait)
                                && trait_decl.namespace.split("::").next()
                                    == imp.namespace.split("::").next()
                        })
                })
        };
        let trait_used_by_plugin = |trait_decl: &Declaration| {
            self.entries.values().any(|other| {
                other.production
                    && other.plugin
                    && (other
                        .reference_paths
                        .iter()
                        .chain(other.field_paths.iter())
                        .any(|p| {
                            self.resolve_path_or_prefix(&other.namespace, p)
                                .is_some_and(|resolved| resolved.key == trait_decl.key)
                        })
                        || self.imports.get(&other.namespace).is_some_and(|imp| {
                            imp.aliases.iter().any(|(alias, target)| {
                                !imp.ambiguous.contains(alias)
                                    && self
                                        .resolve(&other.namespace, target, &mut BTreeSet::new())
                                        .is_some_and(|resolved| resolved.key == trait_decl.key)
                            })
                        }))
            })
        };
        match entry.kind {
            Kind::Impl => {
                if !is_app_ext_impl(entry) {
                    return false;
                }
                entry
                    .implemented_trait
                    .as_deref()
                    .and_then(|tr| self.resolve(&entry.namespace, tr, &mut BTreeSet::new()))
                    .is_some_and(trait_used_by_plugin)
            }
            Kind::Trait => {
                trait_used_by_plugin(entry)
                    && self.entries.values().any(|imp| {
                        is_app_ext_impl(imp)
                            && imp
                                .implemented_trait
                                .as_deref()
                                .and_then(|tr| {
                                    self.resolve(&imp.namespace, tr, &mut BTreeSet::new())
                                })
                                .is_some_and(|resolved| resolved.key == entry.key)
                    })
            }
            _ => false,
        }
    }

    pub(super) fn automatic_adapter_helper(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_adapter_helpers();
        self.adapter_helpers
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn adapter_helper_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || entry.ecs
            || entry.plugin
            || entry.local
            || entry.opaque
            || entry.projection
            || entry.bundle_derive.is_some()
            || entry.query_derive.is_some()
            || self.has_bevy_runtime_access(entry)
            || self.manifest_source(entry)
            || self.typed_page(entry)
            || self.host_page_marker(entry)
            || self.store_schema(entry)
        {
            return false;
        }
        if entry.dynamic && !matches!(entry.kind, Kind::Struct | Kind::Alias) {
            return false;
        }
        match entry.kind {
            Kind::Const | Kind::Function | Kind::Alias | Kind::Static => true,
            Kind::Trait => {
                self.event_interface(entry).is_none()
                    && !self.entries.values().any(|other| {
                        other.production
                            && other.ecs
                            && other.dynamic
                            && other.field_paths.iter().any(|path| {
                                self.resolve(&other.namespace, path, &mut BTreeSet::new())
                                    .is_some_and(|resolved| resolved.key == entry.key)
                            })
                    })
            }
            Kind::Enum => {
                entry
                    .enum_shape
                    .as_ref()
                    .is_some_and(|shape| !shape.component && !shape.signal)
                    && !self.enum_job(entry)
                    && self.adapter_helper_impls_clean(entry)
            }
            Kind::Struct => self.adapter_helper_impls_clean(entry),
            _ => false,
        }
    }

    pub(super) fn adapter_helper_impls_clean(&self, entry: &Declaration) -> bool {
        for implementation in self.implementations(entry) {
            if !implementation.production {
                continue;
            }
            if implementation.plugin
                || implementation.local
                || implementation.opaque
                || self.has_bevy_runtime_access(implementation)
            {
                return false;
            }
            if let Some(tr) = implementation.implemented_trait.as_deref() {
                let tail = tr.rsplit("::").next().unwrap_or(tr);
                if matches!(
                    tail,
                    "Plugin" | "FeatureManifestSource" | "LateLintPass" | "Job" | "Command"
                ) {
                    return false;
                }
            }
        }
        true
    }

    #[inline(never)]
    pub(super) fn ensure_adapter_helpers(&self) {
        if self.adapter_helpers.borrow().is_some() {
            return;
        }
        self.ensure_ecs_commands();
        self.ensure_serde_dtos();
        self.ensure_stateless_adapters();
        self.ensure_value_handles();
        self.ensure_drop_guards();
        self.ensure_cef_ffi();
        self.ensure_parser_visitors();
        self.ensure_native_io_adapters();
        self.ensure_error_types();
        self.ensure_ui_transport_projections();
        let mut io_aliases: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (ns, imports) in &self.imports {
            for (alias, target) in &imports.aliases {
                let first = target.split("::").next().unwrap_or("");
                if first == "std"
                    || first == "tokio"
                    || first == "tokio_util"
                    || Self::is_external_io_handle_path(&format!("{first}::"))
                {
                    io_aliases
                        .entry(ns.as_str())
                        .or_default()
                        .insert(alias.as_str());
                }
            }
        }
        let mut roots = BTreeSet::new();
        for cache in [
            &self.ecs_commands,
            &self.stateless_adapters,
            &self.drop_guards,
            &self.cef_ffi,
            &self.parser_visitors,
            &self.native_io_adapters,
            &self.error_types,
            &self.ui_transport_projections,
        ] {
            if let Some(keys) = cache.borrow().as_ref() {
                roots.extend(keys.iter().cloned());
            }
        }
        for entry in self.entries.values() {
            if !entry.production || entry.local || entry.opaque || entry.projection {
                continue;
            }
            if self.automatic_binary_entrypoint(entry)
                || self.automatic_pre_world_boundary(entry)
                || self.automatic_reflect_type_data(entry)
                || self.automatic_app_extension(entry)
            {
                roots.insert(entry.key.clone());
                continue;
            }
            if entry.ecs && matches!(entry.kind, Kind::Struct) && self.used(entry) {
                let has_io = entry.field_paths.iter().any(|path| {
                    self.external_path(&entry.namespace, path, &mut BTreeSet::new())
                        .is_some_and(|resolved| Self::is_external_io_handle_path(&resolved))
                });
                let has_io_call = self.implementations(entry).into_iter().any(|imp| {
                    imp.production
                        && !imp.local
                        && !imp.opaque
                        && imp.reference_paths.iter().any(|path| {
                            let first = path.split("::").next().unwrap_or("");
                            let plausible = first == "std"
                                || first == "tokio"
                                || first == "tokio_util"
                                || Self::is_external_io_handle_path(&format!("{first}::"))
                                || io_aliases
                                    .get(imp.namespace.as_str())
                                    .is_some_and(|set| set.contains(first));
                            plausible
                                && self
                                    .external_path(&imp.namespace, path, &mut BTreeSet::new())
                                    .is_some_and(|resolved| {
                                        Self::is_external_io_call_path(&resolved)
                                    })
                        })
                });
                let has_drop = self.implementations(entry).into_iter().any(|imp| {
                    imp.production
                        && imp.implemented_trait.as_deref().is_some_and(|tr| {
                            matches!(
                                self.external_path(&imp.namespace, tr, &mut BTreeSet::new())
                                    .as_deref(),
                                Some("std::ops::Drop" | "core::ops::Drop")
                            ) || tr == "Drop" && !self.local_binding(&imp.namespace, tr)
                        })
                });
                if has_io || has_io_call || has_drop {
                    roots.insert(entry.key.clone());
                }
            }
        }
        let mut proved = BTreeSet::new();
        if !roots.is_empty() {
            let mut candidates = BTreeSet::new();
            let mut candidate_type_names = BTreeSet::new();
            let mut candidate_fn_names = BTreeSet::new();
            for entry in self.entries.values() {
                if roots.contains(&entry.key) || !self.adapter_helper_candidate(entry) {
                    continue;
                }
                candidates.insert(entry.key.clone());
                if matches!(entry.kind, Kind::Function) {
                    candidate_fn_names.insert(entry.name.clone());
                } else {
                    candidate_type_names.insert(entry.name.clone());
                }
            }
            let mut ecs_embedded = BTreeSet::new();
            for entry in self.entries.values() {
                if !entry.production
                    || (!entry.ecs && entry.bundle_derive.is_none())
                    || roots.contains(&entry.key)
                {
                    continue;
                }
                for path in &entry.field_paths {
                    if !path
                        .split("::")
                        .any(|segment| candidate_type_names.contains(segment))
                    {
                        continue;
                    }
                    if let Some(target) = self.resolve_path_or_prefix(&entry.namespace, path)
                        && candidates.contains(&target.key)
                    {
                        ecs_embedded.insert(target.key.clone());
                    }
                }
            }
            for blocked in &ecs_embedded {
                candidates.remove(blocked);
            }
            if !candidates.is_empty() {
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
                let mut queue: Vec<String> = roots.iter().cloned().collect();
                while let Some(source_key) = queue.pop() {
                    let Some(owner) = self.entries.get(&source_key) else {
                        continue;
                    };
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
                                .any(|segment| candidate_type_names.contains(segment));
                            let tail = path.rsplit("::").next().unwrap_or(path);
                            let has_fn = candidate_fn_names.contains(tail);
                            if !has_type && !has_fn {
                                continue;
                            }
                            let target = if has_type {
                                self.resolve_path_or_prefix(&source.namespace, path)
                                    .or_else(|| {
                                        self.resolve_direct_import_symbol(&source.namespace, path)
                                    })
                            } else {
                                None
                            }
                            .or_else(|| {
                                if has_fn {
                                    self.function_reference(
                                        &source.namespace,
                                        path,
                                        &mut BTreeSet::new(),
                                    )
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
                            if candidates.contains(&target.key) && proved.insert(target.key.clone())
                            {
                                queue.push(target.key.clone());
                            }
                        }
                    }
                }
                let mut finalized = proved.clone();
                for key in &roots {
                    let Some(owner) = self.entries.get(key) else {
                        continue;
                    };
                    if !self.automatic_app_extension(owner) {
                        continue;
                    }
                    let owner_crate = owner.namespace.split("::").next();
                    for path in owner.field_paths.iter().chain(owner.reference_paths.iter()) {
                        let target = self
                            .resolve_path_or_prefix(&owner.namespace, path)
                            .or_else(|| self.resolve_direct_import_symbol(&owner.namespace, path))
                            .or_else(|| {
                                self.function_reference(
                                    &owner.namespace,
                                    path,
                                    &mut BTreeSet::new(),
                                )
                                .or_else(|| {
                                    self.resolve_direct_import_function(&owner.namespace, path)
                                })
                            });
                        let Some(target) = target else {
                            continue;
                        };
                        if target.production
                            && !target.local
                            && !target.dynamic
                            && !target.opaque
                            && target.namespace.split("::").next() == owner_crate
                            && (matches!(target.kind, Kind::Function) && target.private
                                || matches!(target.kind, Kind::Struct)
                                    && target.namespace == owner.namespace
                                    && !target.plugin)
                        {
                            finalized.insert(target.key.clone());
                        }
                    }
                }
                for key in &proved {
                    let entry = &self.entries[key];
                    for implementation in self.implementations(entry) {
                        if implementation.production
                            && !implementation.plugin
                            && !implementation.local
                            && !implementation.opaque
                            && !self.has_bevy_runtime_access(implementation)
                        {
                            finalized.insert(implementation.key.clone());
                        }
                    }
                }
                let script_owners: Vec<String> = roots
                    .iter()
                    .chain(finalized.iter())
                    .chain(self.registered_keys.iter())
                    .cloned()
                    .collect();
                for key in &script_owners {
                    let Some(entry) = self.entries.get(key) else {
                        continue;
                    };
                    let mut sources = vec![entry];
                    if matches!(entry.kind, Kind::Struct | Kind::Enum) {
                        for implementation in self.implementations(entry) {
                            if implementation.production {
                                sources.push(implementation);
                            }
                        }
                    }
                    for source in sources {
                        for included in &source.included_sources {
                            if let Some(script_key) =
                                self.resolve_included_script(&source.path, included)
                            {
                                finalized.insert(script_key);
                            }
                        }
                    }
                }
                proved = finalized;
            }
        }
        *self.adapter_helpers.borrow_mut() = Some(proved);
    }

    pub(super) fn resolve_included_script(
        &self,
        source_path: &str,
        relative: &str,
    ) -> Option<String> {
        let base = Path::new(source_path).parent()?;
        let mut normalized = PathBuf::new();
        for component in base.join(relative).components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    normalized.pop();
                }
                std::path::Component::Normal(part) => normalized.push(part),
                _ => return None,
            }
        }
        let target = format!(
            "{}||script",
            normalized.to_string_lossy().replace('\\', "/")
        );
        self.entries
            .get(&target)
            .is_some_and(|entry| matches!(entry.kind, Kind::Script))
            .then_some(target)
    }

    pub(super) fn automatic_ui_transport_projection(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_ui_transport_projections();
        self.ui_transport_projections
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn references_ui_transport(&self, entry: &Declaration) -> bool {
        entry
            .field_paths
            .iter()
            .chain(entry.reference_paths.iter())
            .any(|path| {
                self.resolve_path_or_prefix(&entry.namespace, path)
                    .is_some_and(|resolved| {
                        matches!(
                            resolved.key.as_str(),
                            "crates/util/vmux_ecs/src/ui_state.rs||struct:UiStateWrite"
                                | "crates/util/vmux_ecs/src/ui_state.rs||struct:UiStateWriter"
                                | "crates/util/vmux_api/src/page.rs||struct:UiStateEmit"
                        )
                    })
            })
    }

    #[inline(never)]
    pub(super) fn ensure_ui_transport_projections(&self) {
        if self.ui_transport_projections.borrow().is_some() {
            return;
        }
        let mut proved = BTreeSet::new();
        let mut transport_fns = BTreeSet::new();
        for entry in self.entries.values() {
            if !entry.production
                || !matches!(entry.kind, Kind::Function)
                || entry.local
                || entry.dynamic
                || entry.opaque
                || !self.registered(entry)
            {
                continue;
            }
            if self.references_ui_transport(entry) {
                transport_fns.insert(entry.key.clone());
                proved.insert(entry.key.clone());
            }
        }
        let mut wrapper_candidates = BTreeSet::new();
        let mut wrapper_names = BTreeSet::new();
        for entry in self.entries.values() {
            if !entry.production
                || !matches!(entry.kind, Kind::Struct)
                || !entry.ecs
                || !self.used(entry)
                || entry.projection
                || entry.local
                || entry.dynamic
                || entry.opaque
            {
                continue;
            }
            let wraps_ui_state = entry.field_paths.iter().any(|path| {
                self.resolve(&entry.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|field| field.projection)
            });
            if wraps_ui_state {
                wrapper_candidates.insert(entry.key.clone());
                wrapper_names.insert(entry.name.clone());
            }
        }
        if !wrapper_candidates.is_empty() {
            let mut transport_wrappers = BTreeSet::new();
            for fn_key in &transport_fns {
                let func = &self.entries[fn_key];
                for path in func.field_paths.iter().chain(func.reference_paths.iter()) {
                    if !path
                        .split("::")
                        .any(|segment| wrapper_names.contains(segment))
                    {
                        continue;
                    }
                    if let Some(target) = self.resolve_path_or_prefix(&func.namespace, path)
                        && wrapper_candidates.contains(&target.key)
                    {
                        transport_wrappers.insert(target.key.clone());
                    }
                }
            }
            for key in &transport_wrappers {
                proved.insert(key.clone());
                let entry = &self.entries[key];
                for implementation in self.implementations(entry) {
                    if implementation.production
                        && !implementation.plugin
                        && !implementation.local
                        && !implementation.dynamic
                        && !implementation.opaque
                        && !self.has_bevy_runtime_access(implementation)
                    {
                        proved.insert(implementation.key.clone());
                    }
                }
            }
            for entry in self.entries.values() {
                if !entry.production
                    || !matches!(entry.kind, Kind::Function)
                    || entry.local
                    || entry.dynamic
                    || entry.opaque
                    || !self.registered(entry)
                    || transport_fns.contains(&entry.key)
                {
                    continue;
                }
                let touches_wrapper = entry
                    .field_paths
                    .iter()
                    .chain(entry.reference_paths.iter())
                    .any(|path| {
                        path.split("::")
                            .any(|segment| wrapper_names.contains(segment))
                            && self
                                .resolve_path_or_prefix(&entry.namespace, path)
                                .is_some_and(|target| transport_wrappers.contains(&target.key))
                    });
                if touches_wrapper {
                    proved.insert(entry.key.clone());
                }
            }
        }
        *self.ui_transport_projections.borrow_mut() = Some(proved);
    }
}
