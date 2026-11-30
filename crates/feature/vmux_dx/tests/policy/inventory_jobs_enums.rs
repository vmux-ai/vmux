use super::*;
use std::collections::{BTreeMap, BTreeSet};
use syn::Type;

impl Inventory {
    pub(super) fn ensure_job_adapters(&self) {
        if self.job_adapters.borrow().is_some() {
            return;
        }
        let mut jobs = BTreeSet::new();
        for job_plugin_key in [
            "crates/util/vmux_job/src/lib.rs||struct:JobPlugin",
            "crates/util/vmux_ecs/src/jobs.rs||struct:JobPlugin",
        ] {
            if let Some(contexts) = self.generic_usage.owners.get(job_plugin_key) {
                for (plugin_key, bindings) in contexts {
                    let Some(plugin) = self.entries.get(plugin_key) else {
                        continue;
                    };
                    for (name, value) in bindings {
                        if name != "J" {
                            continue;
                        }
                        let Ok(syn::GenericArgument::Type(ty)) =
                            syn::parse_str::<syn::GenericArgument>(value)
                        else {
                            continue;
                        };
                        self.collect_registered_jobs(&plugin.namespace, &ty, &mut jobs);
                    }
                }
            }
        }
        let mut keys = BTreeSet::new();
        for job_key in jobs {
            self.record_job_adapter(&self.entries[&job_key], &mut keys);
        }
        let helpers = self.collect_job_helpers(&keys);
        keys.extend(helpers);
        *self.job_adapters.borrow_mut() = Some(keys);
    }

    pub(super) fn collect_job_helpers(&self, job_keys: &BTreeSet<String>) -> BTreeSet<String> {
        let mut candidates = BTreeSet::new();
        let mut queue: Vec<String> = job_keys.iter().cloned().collect();
        while let Some(owner_key) = queue.pop() {
            let owner = &self.entries[&owner_key];
            let owner_crate = owner.namespace.split("::").next();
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
                    let target = self
                        .resolve_path_or_prefix(&source.namespace, path)
                        .or_else(|| {
                            self.function_reference(&source.namespace, path, &mut BTreeSet::new())
                        });
                    let Some(target) = target else {
                        continue;
                    };
                    if target.namespace.split("::").next() != owner_crate
                        || job_keys.contains(&target.key)
                        || !self.job_helper_candidate(target)
                    {
                        continue;
                    }
                    if candidates.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                    }
                }
            }
        }
        self.prune_job_helpers(job_keys, candidates)
    }

    pub(super) fn job_helper_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || entry.ecs
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || entry.bundle_derive.is_some()
            || entry.query_derive.is_some()
            || self.has_bevy_runtime_access(entry)
        {
            return false;
        }
        match entry.kind {
            Kind::Const | Kind::Function | Kind::Alias | Kind::Static => true,
            Kind::Enum => {
                entry
                    .enum_shape
                    .as_ref()
                    .is_some_and(|shape| shape.payloads == 0 && !shape.component && !shape.signal)
                    && !self.enum_job(entry)
                    && self.value_impls_clean(entry)
            }
            Kind::Struct => self.value_impls_clean(entry),
            _ => false,
        }
    }

    pub(super) fn prune_job_helpers(
        &self,
        job_keys: &BTreeSet<String>,
        mut candidates: BTreeSet<String>,
    ) -> BTreeSet<String> {
        if candidates.is_empty() {
            return BTreeSet::new();
        }
        let external = self.renderer_external_referencers(job_keys, &candidates);
        loop {
            let mut removed = Vec::new();
            for key in &candidates {
                let non_job_caller = external.get(key).is_some_and(|callers| {
                    callers.iter().any(|caller| !candidates.contains(caller))
                });
                if non_job_caller {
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
        self.finalize_renderer_helpers(job_keys, &candidates)
    }

    pub(super) fn collect_registered_jobs(
        &self,
        namespace: &str,
        ty: &Type,
        jobs: &mut BTreeSet<String>,
    ) {
        if let Type::Tuple(tuple) = ty {
            for elem in &tuple.elems {
                self.collect_registered_jobs(namespace, elem, jobs);
            }
            return;
        }
        let Type::Path(path) = ty else {
            return;
        };
        if path.qself.is_some() {
            return;
        }
        let Some(target) = self.resolve(
            namespace,
            &References::path(&path.path),
            &mut BTreeSet::new(),
        ) else {
            return;
        };
        if !self.valid_job_struct(target) {
            return;
        }
        jobs.insert(target.key.clone());
        let Some(segment) = path.path.segments.last() else {
            return;
        };
        let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
            return;
        };
        for argument in &arguments.args {
            if let syn::GenericArgument::Type(inner) = argument {
                self.collect_registered_jobs(namespace, inner, jobs);
                self.collect_nested_job_inputs(namespace, inner, jobs);
            }
        }
    }

    pub(super) fn collect_nested_job_inputs(
        &self,
        namespace: &str,
        ty: &Type,
        jobs: &mut BTreeSet<String>,
    ) {
        let Type::Path(path) = ty else {
            return;
        };
        if path.qself.is_some() {
            return;
        }
        let Some(target) = self.resolve(
            namespace,
            &References::path(&path.path),
            &mut BTreeSet::new(),
        ) else {
            return;
        };
        if target.production
            && matches!(target.kind, Kind::Struct)
            && !target.local
            && !target.dynamic
            && !target.opaque
            && !target.ecs
            && !target.projection
            && !self.has_bevy_runtime_access(target)
            && self.value_impls_clean(target)
        {
            jobs.insert(target.key.clone());
        }
        let Some(segment) = path.path.segments.last() else {
            return;
        };
        let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
            return;
        };
        for argument in &arguments.args {
            if let syn::GenericArgument::Type(inner) = argument {
                self.collect_nested_job_inputs(namespace, inner, jobs);
            }
        }
    }

    pub(super) fn valid_job_struct(&self, entry: &Declaration) -> bool {
        entry.production
            && matches!(entry.kind, Kind::Struct)
            && !entry.local
            && !entry.dynamic
            && !entry.opaque
            && (!entry.ecs || entry.component_path.is_some())
            && !entry.projection
            && !self.has_bevy_runtime_access(entry)
            && self
                .implementations(entry)
                .into_iter()
                .any(|implementation| self.real_job_impl(implementation))
    }

    pub(super) fn real_job_impl(&self, implementation: &Declaration) -> bool {
        if !implementation.production
            || !matches!(implementation.kind, Kind::Impl)
            || implementation.local
            || implementation.dynamic
            || implementation.opaque
            || self.has_bevy_runtime_access(implementation)
        {
            return false;
        }
        let Some(interface) = implementation.implemented_trait.as_deref() else {
            return false;
        };
        self.resolve(&implementation.namespace, interface, &mut BTreeSet::new())
            .is_some_and(|target| {
                matches!(
                    target.key.as_str(),
                    "crates/util/vmux_job/src/lib.rs||trait:Job"
                        | "crates/util/vmux_ecs/src/jobs.rs||trait:Job"
                )
            })
            && implementation
                .bodies
                .iter()
                .any(|body| body.production && body.name == "run")
    }

    pub(super) fn job_subtrait_marker_impl(&self, implementation: &Declaration) -> bool {
        if !implementation.production
            || !matches!(implementation.kind, Kind::Impl)
            || implementation.local
            || implementation.dynamic
            || implementation.opaque
            || !implementation.bodies.is_empty()
            || self.has_bevy_runtime_access(implementation)
        {
            return false;
        }
        let Some(interface) = implementation.implemented_trait.as_deref() else {
            return false;
        };
        let Some(trait_decl) =
            self.resolve(&implementation.namespace, interface, &mut BTreeSet::new())
        else {
            return false;
        };
        matches!(trait_decl.kind, Kind::Trait)
            && trait_decl.reference_paths.iter().any(|path| {
                self.resolve(&trait_decl.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|target| {
                        matches!(
                            target.key.as_str(),
                            "crates/util/vmux_job/src/lib.rs||trait:Job"
                                | "crates/util/vmux_ecs/src/jobs.rs||trait:Job"
                        )
                    })
            })
    }

    pub(super) fn record_job_adapter(&self, job: &Declaration, keys: &mut BTreeSet<String>) {
        keys.insert(job.key.clone());
        for implementation in self.implementations(job) {
            if !implementation.production
                || implementation.local
                || implementation.dynamic
                || implementation.opaque
                || self.has_bevy_runtime_access(implementation)
            {
                continue;
            }
            let standard_trait = implementation
                .implemented_trait
                .as_deref()
                .is_some_and(|name| {
                    matches!(
                        name.rsplit("::").next().unwrap_or(name),
                        "Clone" | "Debug" | "PartialEq" | "Eq" | "Default"
                    )
                });
            if self.real_job_impl(implementation)
                || self.job_subtrait_marker_impl(implementation)
                || implementation.implemented_trait.is_none()
                || standard_trait
            {
                keys.insert(implementation.key.clone());
            }
        }
    }

    pub(super) fn ensure_enum_owner_candidates(&self) {
        if self.enum_owner_candidates.borrow().is_some() {
            return;
        }
        let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for entry in self.entries.values() {
            if !entry.production || !matches!(entry.kind, Kind::Struct) {
                continue;
            }
            let mut names = BTreeSet::new();
            for path in entry
                .field_paths
                .iter()
                .chain(entry.reference_paths.iter())
                .chain(entry.required_components.iter())
            {
                for segment in path.split("::") {
                    names.insert(segment);
                }
            }
            for implementation in self.implementations(entry) {
                if !implementation.production {
                    continue;
                }
                for path in implementation
                    .field_paths
                    .iter()
                    .chain(implementation.reference_paths.iter())
                {
                    for segment in path.split("::") {
                        names.insert(segment);
                    }
                }
            }
            for name in names {
                by_name
                    .entry(name.to_string())
                    .or_default()
                    .push(entry.key.clone());
            }
        }
        *self.enum_owner_candidates.borrow_mut() = Some(by_name);
    }

    pub(super) fn automatic_enum_purpose(&self, entry: &Declaration, policy: &Policy) -> bool {
        if !entry.production || !matches!(entry.kind, Kind::Enum) {
            return false;
        }
        let Some(shape) = &entry.enum_shape else {
            return false;
        };
        if shape.signal {
            return false;
        }
        if shape.payloads == 0 && !shape.component && !self.enum_job(entry) {
            if self.automatic_pre_world_boundary(entry) {
                return true;
            }
            let system_set = entry.derive_paths.iter().any(|path| {
                self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("SystemSet")
            });
            if system_set && self.used(entry) {
                return true;
            }
            if self.automatic_schedule_label(entry) {
                return true;
            }
            self.ensure_renderer_graph();
            if self
                .renderer_graph
                .borrow()
                .as_ref()
                .is_some_and(|(_, helpers)| helpers.contains(&entry.key))
            {
                return true;
            }
        }
        if self.automatic_serde_dto(entry) && !shape.component && !self.enum_job(entry) {
            return true;
        }
        if self.automatic_value_handle(entry) && !shape.component && !self.enum_job(entry) {
            return true;
        }
        if self.automatic_adapter_helper(entry) && !shape.component && !self.enum_job(entry) {
            return true;
        }
        if self.automatic_native_io_adapter(entry) && !shape.component && !self.enum_job(entry) {
            return true;
        }
        if self.automatic_app_plugin_enum(entry) {
            return true;
        }
        if self.automatic_error_type(entry) && !shape.component && !self.enum_job(entry) {
            return true;
        }
        if entry.contract && !shape.component && !self.enum_job(entry) {
            return true;
        }
        if shape.payloads == 0 && entry.ecs && self.used(entry) && !self.enum_job(entry) {
            return true;
        }
        if self.real_routable_enum(entry) {
            self.ensure_renderer_graph();
            if self
                .renderer_graph
                .borrow()
                .as_ref()
                .is_some_and(|(renderers, _)| renderers.contains(&entry.key))
            {
                return true;
            }
        }
        if entry.contract_paths.iter().any(|path| {
            self.contract_kind(&entry.namespace, path, &mut BTreeSet::new())
                .as_deref()
                == Some("ui_event_variants")
        }) && self.automatic_boundary_keys().iter().any(|owner_key| {
            let owner = &self.entries[owner_key];
            owner.production && self.owner_references(owner, entry)
        }) {
            return true;
        }
        self.automatic_enum_struct_owner(entry, shape, policy)
    }

    pub(super) fn automatic_enum_struct_owner(
        &self,
        entry: &Declaration,
        shape: &EnumShape,
        policy: &Policy,
    ) -> bool {
        self.ensure_enum_owner_candidates();
        let index = self.enum_owner_candidates.borrow();
        let Some(owners) = index.as_ref().and_then(|map| map.get(&entry.name)) else {
            return false;
        };
        for owner_key in owners {
            let owner = &self.entries[owner_key];
            if owner.key == entry.key {
                continue;
            }
            if !entry.ecs
                && owner.projection
                && self.owner_references(owner, entry)
                && self.canonical(owner, policy, &mut BTreeSet::new())
            {
                return true;
            }
            if shape.payloads > 0 {
                continue;
            }
            if owner.ecs
                && self.used(owner)
                && (self.owner_references(owner, entry) || self.required_component(owner, entry))
                && self.canonical(owner, policy, &mut BTreeSet::new())
            {
                return true;
            }
            if !shape.component
                && !self.enum_job(entry)
                && self.automatic_boundary(owner)
                && self.owner_references(owner, entry)
            {
                return true;
            }
        }
        false
    }
}
