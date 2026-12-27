use super::*;
use std::collections::BTreeSet;
use syn::{Item, Type};

impl Inventory {
    pub(super) fn automatic_parser_visitor(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_parser_visitors();
        self.parser_visitors
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn parser_visitor_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Struct)
            || entry.ecs
            || entry.plugin
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || self.has_bevy_runtime_access(entry)
        {
            return false;
        }
        let mut has_visitor_trait = false;
        for implementation in self.implementations(entry) {
            if !implementation.production {
                continue;
            }
            if implementation.plugin
                || implementation.local
                || implementation.dynamic
                || implementation.opaque
                || self.has_bevy_runtime_access(implementation)
            {
                return false;
            }
            if let Some(tr) = implementation.implemented_trait.as_deref()
                && self
                    .external_path(&implementation.namespace, tr, &mut BTreeSet::new())
                    .is_some_and(|resolved| {
                        matches!(
                            resolved.as_str(),
                            "syn::visit::Visit"
                                | "syn::visit_mut::VisitMut"
                                | "yaml_rust::parser::MarkedEventReceiver"
                                | "yaml_rust2::parser::MarkedEventReceiver"
                                | "vte::Perform"
                                | "serde::de::Visitor"
                        )
                    })
            {
                has_visitor_trait = true;
            }
        }
        has_visitor_trait
    }

    #[inline(never)]
    pub(super) fn ensure_parser_visitors(&self) {
        if self.parser_visitors.borrow().is_some() {
            return;
        }
        let mut candidates = BTreeSet::new();
        let mut candidate_names = BTreeSet::new();
        for entry in self.entries.values() {
            if self.parser_visitor_candidate(entry) {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.clone());
            }
        }
        let mut proved = BTreeSet::new();
        if !candidates.is_empty() {
            self.ensure_job_adapters();
            self.ensure_stateless_adapters();
            let jobs = self.job_adapters.borrow();
            let adapters = self.stateless_adapters.borrow();
            for owner in self.entries.values() {
                if !owner.production || owner.local || owner.dynamic || owner.opaque {
                    continue;
                }
                let valid_root =
                    (owner.ecs || owner.bundle_derive.is_some() || owner.query_derive.is_some())
                        && self.used(owner)
                        || matches!(owner.kind, Kind::Function) && self.registered(owner)
                        || jobs.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || adapters
                            .as_ref()
                            .is_some_and(|keys| keys.contains(&owner.key));
                if !valid_root {
                    continue;
                }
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
                        if !path
                            .split("::")
                            .any(|segment| candidate_names.contains(segment))
                        {
                            continue;
                        }
                        let Some(target) = self.resolve_path_or_prefix(&source.namespace, path)
                        else {
                            continue;
                        };
                        if candidates.contains(&target.key) && proved.insert(target.key.clone()) {
                            for implementation in self.implementations(target) {
                                if implementation.production {
                                    proved.insert(implementation.key.clone());
                                }
                            }
                        }
                    }
                }
            }
            drop(jobs);
            drop(adapters);
        }
        *self.parser_visitors.borrow_mut() = Some(proved);
    }

    pub(super) fn automatic_static_trait(&self, entry: &Declaration) -> bool {
        if !entry.production || !matches!(entry.kind, Kind::Trait) {
            return false;
        }
        self.ensure_static_traits();
        self.static_traits
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    #[inline(never)]
    pub(super) fn ensure_static_traits(&self) {
        if self.static_traits.borrow().is_some() {
            return;
        }
        let mut proved = BTreeSet::new();
        self.ensure_job_adapters();
        self.ensure_drop_guards();
        let jobs = self.job_adapters.borrow();
        let guards = self.drop_guards.borrow();
        for entry in self.entries.values() {
            if !entry.production
                || !matches!(entry.kind, Kind::Trait)
                || entry.local
                || entry.dynamic
                || entry.opaque
                || entry.projection
                || self.has_bevy_runtime_access(entry)
                || self
                    .event_trait_interface(entry, &mut BTreeSet::new())
                    .is_some()
                || matches!(entry.name.as_str(), "Plugin" | "Default" | "Component")
            {
                continue;
            }
            let mut has_dyn = false;
            for other in self.entries.values() {
                if other.dynamic
                    && other
                        .field_paths
                        .iter()
                        .chain(other.reference_paths.iter())
                        .any(|path| {
                            path.rsplit("::").next() == Some(entry.name.as_str())
                                && self
                                    .resolve(&other.namespace, path, &mut BTreeSet::new())
                                    .is_some_and(|resolved| resolved.key == entry.key)
                        })
                {
                    has_dyn = true;
                    break;
                }
            }
            if has_dyn {
                continue;
            }
            let mut impl_count = 0usize;
            let mut all_valid = true;
            for implementation in self.entries.values() {
                if !implementation.production || !matches!(implementation.kind, Kind::Impl) {
                    continue;
                }
                let Some(tr) = implementation.implemented_trait.as_deref() else {
                    continue;
                };
                if tr.rsplit("::").next() != Some(entry.name.as_str()) {
                    continue;
                }
                if self
                    .resolve(&implementation.namespace, tr, &mut BTreeSet::new())
                    .is_none_or(|resolved| resolved.key != entry.key)
                {
                    continue;
                }
                let Some(owner) = implementation.owner.as_deref().and_then(|path| {
                    self.resolve(&implementation.namespace, path, &mut BTreeSet::new())
                }) else {
                    all_valid = false;
                    break;
                };
                let has_event_derive = owner
                    .derive_paths
                    .iter()
                    .any(|path| matches!(path.rsplit("::").next(), Some("Event" | "EntityEvent")));
                let owner_ok = owner.ecs
                    && self.used(owner)
                    && !has_event_derive
                    && self.event_interface(owner).is_none()
                    || jobs.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                    || guards
                        .as_ref()
                        .is_some_and(|keys| keys.contains(&owner.key));
                if !owner_ok
                    || implementation.local
                    || implementation.dynamic
                    || implementation.opaque
                    || self.has_bevy_runtime_access(implementation)
                {
                    all_valid = false;
                    break;
                }
                impl_count += 1;
            }
            if impl_count > 0 && all_valid {
                proved.insert(entry.key.clone());
            }
        }
        drop(jobs);
        drop(guards);
        *self.static_traits.borrow_mut() = Some(proved);
    }

    pub(super) fn automatic_ui_state_projection(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Impl)
            || entry.local
            || entry.dynamic
            || entry.opaque
            || self.has_bevy_runtime_access(entry)
        {
            return false;
        }
        let Some(interface) = entry.implemented_trait.as_deref() else {
            return false;
        };
        let is_projection_trait = self
            .resolve(&entry.namespace, interface, &mut BTreeSet::new())
            .is_some_and(|resolved| {
                resolved.key == "crates/sdk/vmux_api/src/ui_state.rs||trait:UiStateProjection"
            });
        if !is_projection_trait {
            return false;
        }
        let Some(owner) = entry
            .owner
            .as_deref()
            .and_then(|owner| self.resolve(&entry.namespace, owner, &mut BTreeSet::new()))
        else {
            return false;
        };
        if !owner.contract {
            return false;
        }
        let Some(Item::Impl(implementation)) = &entry.syntax else {
            return false;
        };
        let Some((_, trait_path, _)) = &implementation.trait_ else {
            return false;
        };
        let mut arg_paths = BTreeSet::new();
        for segment in &trait_path.segments {
            if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
                for argument in &arguments.args {
                    if let syn::GenericArgument::Type(ty) = argument {
                        Self::collect_non_collection_types(ty, &mut arg_paths);
                    }
                }
            }
        }
        let mut has_patch = false;
        for reference in &arg_paths {
            let Some(patch) = self.resolve(&entry.namespace, reference, &mut BTreeSet::new())
            else {
                return false;
            };
            if patch.contract {
                has_patch = true;
            } else {
                return false;
            }
        }
        has_patch
    }

    pub(super) fn automatic_tuple_event_list(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Impl)
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.path != "patches/bevy_cef-0.5.2/src/common/ipc/ui_event.rs"
        {
            return false;
        }
        let Some(interface) = entry.implemented_trait.as_deref() else {
            return false;
        };
        interface.rsplit("::").next() == Some("UiEventList")
            && matches!(entry.implemented_type, Some(Type::Tuple(_)))
    }

    pub(super) fn automatic_drop_guard(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_drop_guards();
        self.drop_guards
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn drop_guard_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Struct)
            || entry.ecs
            || entry.plugin
            || entry.local
            || entry.dynamic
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
        let mut has_drop = false;
        for implementation in self.implementations(entry) {
            if !implementation.production {
                continue;
            }
            if implementation.plugin
                || implementation.local
                || implementation.dynamic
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
                let is_drop = match self
                    .external_path(&implementation.namespace, tr, &mut BTreeSet::new())
                    .as_deref()
                {
                    Some("std::ops::Drop" | "core::ops::Drop") => true,
                    None => tr == "Drop" && !self.local_binding(&implementation.namespace, tr),
                    _ => false,
                };
                if is_drop {
                    has_drop = true;
                }
            }
        }
        has_drop
    }

    #[inline(never)]
    pub(super) fn ensure_drop_guards(&self) {
        if self.drop_guards.borrow().is_some() {
            return;
        }
        let mut candidates = BTreeSet::new();
        let mut candidate_names = BTreeSet::new();
        for entry in self.entries.values() {
            if self.drop_guard_candidate(entry) {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.clone());
            }
        }
        let mut proved = BTreeSet::new();
        let mut queue = Vec::new();
        if !candidates.is_empty() {
            loop {
                let before = candidate_names.len();
                for imports in self.imports.values() {
                    for (alias, target) in &imports.aliases {
                        if candidate_names.contains(target.rsplit("::").next().unwrap_or(target)) {
                            candidate_names.insert(alias.clone());
                        }
                    }
                }
                if candidate_names.len() == before {
                    break;
                }
            }
            self.ensure_job_adapters();
            self.ensure_ecs_commands();
            self.ensure_stateless_adapters();
            self.ensure_value_handles();
            let jobs = self.job_adapters.borrow();
            let cmds = self.ecs_commands.borrow();
            let adapters = self.stateless_adapters.borrow();
            let handles = self.value_handles.borrow();
            for owner in self.entries.values() {
                if !owner.production || owner.local || owner.dynamic || owner.opaque {
                    continue;
                }
                let valid_root =
                    (owner.ecs || owner.bundle_derive.is_some() || owner.query_derive.is_some())
                        && self.used(owner)
                        || matches!(owner.kind, Kind::Function) && self.registered(owner)
                        || jobs.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || cmds.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || adapters
                            .as_ref()
                            .is_some_and(|keys| keys.contains(&owner.key))
                        || handles
                            .as_ref()
                            .is_some_and(|keys| keys.contains(&owner.key));
                if !valid_root {
                    continue;
                }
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
                        if !path
                            .split("::")
                            .any(|segment| candidate_names.contains(segment))
                        {
                            continue;
                        }
                        let Some(target) = self.resolve_path_or_prefix(&source.namespace, path)
                        else {
                            continue;
                        };
                        if candidates.contains(&target.key) && proved.insert(target.key.clone()) {
                            queue.push(target.key.clone());
                        }
                    }
                }
            }
            drop(jobs);
            drop(cmds);
            drop(adapters);
            drop(handles);
            while let Some(owner_key) = queue.pop() {
                let owner = &self.entries[&owner_key];
                let mut sources = vec![owner];
                for implementation in self.implementations(owner) {
                    if implementation.production {
                        sources.push(implementation);
                    }
                }
                for source in sources {
                    for path in source
                        .field_paths
                        .iter()
                        .chain(source.reference_paths.iter())
                    {
                        if !path
                            .split("::")
                            .any(|segment| candidate_names.contains(segment))
                        {
                            continue;
                        }
                        let Some(target) = self.resolve_path_or_prefix(&source.namespace, path)
                        else {
                            continue;
                        };
                        if candidates.contains(&target.key) && proved.insert(target.key.clone()) {
                            queue.push(target.key.clone());
                        }
                    }
                }
            }
            let mut finalized = proved.clone();
            for key in &proved {
                let entry = &self.entries[key];
                for path in &entry.field_paths {
                    if let Some(target) = self.resolve(&entry.namespace, path, &mut BTreeSet::new())
                        && target.key != entry.key
                        && target.production
                        && target.path == entry.path
                        && matches!(target.kind, Kind::Struct)
                        && matches!(&target.syntax, Some(Item::Struct(s)) if matches!(s.vis, syn::Visibility::Inherited))
                        && !target.ecs
                        && !target.plugin
                        && !target.local
                        && !target.dynamic
                        && !target.opaque
                        && !target.projection
                        && !self.has_bevy_runtime_access(target)
                        && !self.renderer_helper_forbidden_field(target)
                        && self.value_impls_clean(target)
                    {
                        finalized.insert(target.key.clone());
                        for imp in self.implementations(target) {
                            if imp.production {
                                finalized.insert(imp.key.clone());
                            }
                        }
                    }
                }
                for implementation in self.implementations(entry) {
                    if implementation.production {
                        finalized.insert(implementation.key.clone());
                    }
                }
            }
            proved = finalized;
        }
        *self.drop_guards.borrow_mut() = Some(proved);
    }

    pub(super) fn automatic_cef_ffi(&self, entry: &Declaration) -> bool {
        if !entry.production
            || (!entry.path.starts_with("patches/bevy_cef_core-0.5.2/")
                && !entry.path.starts_with("patches/bevy_cef-0.5.2/")
                && !entry.path.starts_with("crates/sdk/vmux_cef/"))
        {
            return false;
        }
        self.ensure_cef_ffi();
        self.cef_ffi
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn is_cef_handler_struct(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Struct)
            || entry.ecs
            || entry.plugin
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || self.has_bevy_runtime_access(entry)
        {
            return false;
        }
        let mut has_cef_trait = false;
        for implementation in self.implementations(entry) {
            if !implementation.production {
                continue;
            }
            if implementation.plugin
                || implementation.local
                || implementation.dynamic
                || implementation.opaque
                || self.has_bevy_runtime_access(implementation)
            {
                return false;
            }
            if let Some(tr) = implementation.implemented_trait.as_deref() {
                let tail = tr.rsplit("::").next().unwrap_or(tr);
                let is_cef_ext = self
                    .external_path(&implementation.namespace, tr, &mut BTreeSet::new())
                    .is_some_and(|resolved| resolved.starts_with("cef::"));
                if is_cef_ext
                    || tail == "ProcessMessageHandler"
                    || tail.starts_with("Impl") && tail.ends_with("Handler")
                    || tail.starts_with("Wrap") && tail.ends_with("Handler")
                    || matches!(
                        tail,
                        "ImplApp"
                            | "WrapApp"
                            | "ImplClient"
                            | "WrapClient"
                            | "ImplSchemeHandlerFactory"
                            | "WrapSchemeHandlerFactory"
                    )
                {
                    has_cef_trait = true;
                }
            }
        }
        has_cef_trait
    }

    #[inline(never)]
    pub(super) fn ensure_cef_ffi(&self) {
        if self.cef_ffi.borrow().is_some() {
            return;
        }
        let mut proved = BTreeSet::new();
        let mut queue = Vec::new();
        for entry in self.entries.values() {
            let is_cef_patch = entry.path.starts_with("patches/bevy_cef_core-0.5.2/")
                || entry.path.starts_with("patches/bevy_cef-0.5.2/")
                || entry.path.starts_with("crates/sdk/vmux_cef/");
            if !is_cef_patch || !entry.production {
                continue;
            }
            let is_cef_plugin = (entry.path.starts_with("patches/bevy_cef-0.5.2/")
                || entry.path.starts_with("crates/sdk/vmux_cef/"))
                && matches!(entry.kind, Kind::Struct)
                && self
                    .implementations(entry)
                    .into_iter()
                    .any(|implementation| implementation.production && implementation.plugin);
            let is_cef_handler_impl = matches!(entry.kind, Kind::Impl)
                && entry.implemented_trait.as_deref().is_some_and(|tr| {
                    let tail = tr.rsplit("::").next().unwrap_or(tr);
                    tail.starts_with("Impl") && tail.ends_with("Handler")
                });
            let is_cef_ecs = entry.ecs && matches!(entry.kind, Kind::Struct | Kind::Enum);
            let is_cef_core_config_fn = is_cef_patch
                && matches!(entry.kind, Kind::Function)
                && !entry.local
                && !entry.opaque
                && !self.has_bevy_runtime_access(entry)
                && entry.reference_paths.iter().any(|path| {
                    let tail = path.rsplit("::").next().unwrap_or(path);
                    matches!(
                        tail,
                        "CefEmbeddedPageConfig"
                            | "CefEmbeddedPageEnvConfig"
                            | "resolved_cef_embedded_page_config"
                            | "CEF_EMBEDDED_PAGE_CONFIG"
                    )
                });
            if (self.is_cef_handler_struct(entry)
                || is_cef_plugin
                || is_cef_handler_impl
                || is_cef_ecs
                || is_cef_core_config_fn)
                && proved.insert(entry.key.clone())
            {
                queue.push(entry.key.clone());
                for implementation in self.implementations(entry) {
                    if implementation.production && proved.insert(implementation.key.clone()) {
                        queue.push(implementation.key.clone());
                    }
                }
            }
        }
        while let Some(source_key) = queue.pop() {
            let source = &self.entries[&source_key];
            for path in source
                .field_paths
                .iter()
                .chain(source.reference_paths.iter())
            {
                let mut targets: Vec<&Declaration> = Vec::new();
                if let Some(target) = self
                    .resolve_path_or_prefix(&source.namespace, path)
                    .or_else(|| {
                        self.function_reference(&source.namespace, path, &mut BTreeSet::new())
                    })
                    .or_else(|| self.resolve_direct_import_function(&source.namespace, path))
                    .or_else(|| self.resolve_direct_import_symbol(&source.namespace, path))
                {
                    targets.push(target);
                } else if !path.contains("::") {
                    for candidate in self.entries.values() {
                        if candidate.production
                            && candidate.path == source.path
                            && candidate.namespace == source.namespace
                            && candidate.name == *path
                        {
                            targets.push(candidate);
                        }
                    }
                }
                for target in targets {
                    let is_cef_core = target.path.starts_with("patches/bevy_cef_core-0.5.2/");
                    let is_cef_bevy = target.path.starts_with("patches/bevy_cef-0.5.2/")
                        || target.path.starts_with("crates/sdk/vmux_cef/");
                    if !target.production
                        || (!is_cef_core && !is_cef_bevy)
                        || target.opaque
                        || target.projection
                        || (is_cef_core
                            && (target.local
                                || target.ecs
                                || target.plugin
                                || self.has_bevy_runtime_access(target)))
                    {
                        continue;
                    }
                    if !matches!(
                        target.kind,
                        Kind::Function
                            | Kind::Const
                            | Kind::Static
                            | Kind::Alias
                            | Kind::Struct
                            | Kind::Enum
                            | Kind::Trait
                    ) {
                        continue;
                    }
                    if is_cef_core
                        && matches!(target.kind, Kind::Struct)
                        && self.implementations(target).into_iter().any(|i| {
                            i.production
                                && (i.plugin
                                    || i.local
                                    || i.opaque
                                    || self.has_bevy_runtime_access(i))
                        })
                    {
                        continue;
                    }
                    if proved.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                        if matches!(target.kind, Kind::Struct | Kind::Enum) {
                            for implementation in self.implementations(target) {
                                if implementation.production
                                    && proved.insert(implementation.key.clone())
                                {
                                    queue.push(implementation.key.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        *self.cef_ffi.borrow_mut() = Some(proved);
    }
}
