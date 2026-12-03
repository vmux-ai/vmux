use super::*;
use std::collections::{BTreeMap, BTreeSet};
use syn::{Item, Type};

impl Inventory {
    pub(super) fn automatic_value_handle(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_value_handles();
        self.value_handles
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn type_has_direct_borrow(ty: &Type) -> bool {
        match ty {
            Type::Reference(_) => true,
            Type::Paren(inner) => Self::type_has_direct_borrow(&inner.elem),
            Type::Group(inner) => Self::type_has_direct_borrow(&inner.elem),
            Type::Tuple(tuple) => tuple.elems.iter().any(Self::type_has_direct_borrow),
            Type::Path(path) if path.qself.is_none() => {
                let Some(segment) = path.path.segments.last() else {
                    return false;
                };
                if segment.ident != "Option" {
                    return false;
                }
                let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
                    return false;
                };
                arguments.args.iter().any(|arg| {
                    matches!(arg, syn::GenericArgument::Type(inner) if Self::type_has_direct_borrow(inner))
                })
            }
            _ => false,
        }
    }

    pub(super) fn is_primitive_scalar(ty: &Type) -> bool {
        match ty {
            Type::Path(path) if path.qself.is_none() && path.path.segments.len() == 1 => {
                let ident = path.path.segments[0].ident.to_string();
                matches!(
                    ident.as_str(),
                    "bool"
                        | "char"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "f32"
                        | "f64"
                )
            }
            Type::Paren(inner) => Self::is_primitive_scalar(&inner.elem),
            Type::Group(inner) => Self::is_primitive_scalar(&inner.elem),
            Type::Tuple(tuple) => tuple.elems.iter().all(Self::is_primitive_scalar),
            _ => false,
        }
    }

    pub(super) fn value_handle_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Struct | Kind::Enum)
            || entry.ecs
            || entry.plugin
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || entry.bundle_derive.is_some()
            || entry.query_derive.is_some()
            || self.has_bevy_runtime_access(entry)
            || self.renderer_helper_forbidden_field(entry)
            || self.manifest_source(entry)
            || self.typed_page(entry)
            || self.host_page_marker(entry)
            || self.store_schema(entry)
        {
            return false;
        }
        let derives_copy = entry.derive_paths.iter().any(|path| {
            match self
                .external_path(&entry.namespace, path, &mut BTreeSet::new())
                .as_deref()
            {
                Some("std::marker::Copy" | "core::marker::Copy") => true,
                None => path == "Copy" && !self.local_binding(&entry.namespace, path),
                _ => false,
            }
        }) || self.implementations(entry).into_iter().any(|imp| {
            imp.production
                && imp.implemented_trait.as_deref().is_some_and(|tr| {
                    matches!(
                        self.external_path(&imp.namespace, tr, &mut BTreeSet::new())
                            .as_deref(),
                        Some("std::marker::Copy" | "core::marker::Copy")
                    ) || tr == "Copy" && !self.local_binding(&imp.namespace, tr)
                })
        });
        let has_static_borrow = matches!(&entry.syntax, Some(Item::Struct(_)))
            && !entry.field_types.is_empty()
            && entry.field_types.iter().all(|ty| {
                matches!(
                    ty,
                    Type::Reference(r)
                        if matches!(r.elem.as_ref(), Type::Path(p) if p.path.is_ident("str"))
                )
            });
        if matches!(entry.kind, Kind::Enum) {
            let valid_enum = derives_copy
                && entry
                    .enum_shape
                    .as_ref()
                    .is_some_and(|shape| !shape.component && !shape.signal)
                && !self.enum_job(entry)
                && entry.field_types.iter().all(Self::is_primitive_scalar);
            if !valid_enum {
                return false;
            }
        } else {
            let has_lifetime = matches!(
                &entry.syntax,
                Some(Item::Struct(structure)) if structure.generics.lifetimes().next().is_some()
            ) && entry.field_types.iter().any(Self::type_has_direct_borrow);
            if !has_lifetime && !derives_copy && !has_static_borrow {
                return false;
            }
        }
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
                    "Plugin"
                        | "FeatureManifestSource"
                        | "LateLintPass"
                        | "Job"
                        | "Command"
                        | "Drop"
                ) {
                    return false;
                }
            }
        }
        true
    }

    #[inline(never)]
    pub(super) fn ensure_value_handles(&self) {
        if self.value_handles.borrow().is_some() {
            return;
        }
        let mut candidates = BTreeSet::new();
        let mut candidate_names = BTreeSet::new();
        for entry in self.entries.values() {
            if self.value_handle_candidate(entry) {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.clone());
            }
        }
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
        let mut proved = BTreeSet::new();
        let mut queue = Vec::new();
        if !candidates.is_empty() {
            self.ensure_job_adapters();
            self.ensure_renderer_graph();
            self.ensure_ecs_commands();
            self.ensure_serde_dtos();
            self.ensure_stateless_adapters();
            let jobs = self.job_adapters.borrow();
            let renderers = self.renderer_graph.borrow();
            let cmds = self.ecs_commands.borrow();
            let dtos = self.serde_dtos.borrow();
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
                        || renderers.as_ref().is_some_and(|(roots, helpers)| {
                            roots.contains(&owner.key) || helpers.contains(&owner.key)
                        })
                        || cmds.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || dtos.as_ref().is_some_and(|keys| keys.contains(&owner.key))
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
                            queue.push(target.key.clone());
                        }
                    }
                }
            }
            drop(jobs);
            drop(renderers);
            drop(cmds);
            drop(dtos);
            drop(adapters);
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
        *self.value_handles.borrow_mut() = Some(proved);
    }

    pub(super) fn is_binary_entrypoint_file(path: &str) -> bool {
        (path.starts_with("crates/app/") && path.ends_with("/src/main.rs"))
            || (path.starts_with("crates/") && path.contains("/src/bin/"))
            || matches!(
                path,
                "crates/product/vmux_vm/src/main.rs"
                    | "crates/feature/vmux_dx/src/ci_main.rs"
                    | "website/src/main.rs"
            )
    }

    pub(super) fn automatic_binary_entrypoint(&self, entry: &Declaration) -> bool {
        if !entry.production
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.ecs
            || entry.projection
            || !Self::is_binary_entrypoint_file(&entry.path)
        {
            return false;
        }
        if matches!(entry.kind, Kind::Function) && entry.name == "main" {
            return true;
        }
        let Some(main_fn) = self.entries.values().find(|candidate| {
            candidate.production
                && candidate.path == entry.path
                && matches!(candidate.kind, Kind::Function)
                && candidate.name == "main"
                && !candidate.local
                && !candidate.dynamic
                && !candidate.opaque
        }) else {
            return false;
        };
        let mut proved = BTreeSet::from([main_fn.key.clone()]);
        let mut queue = vec![main_fn.key.clone()];
        while let Some(source_key) = queue.pop() {
            let source = &self.entries[&source_key];
            for path in source
                .field_paths
                .iter()
                .chain(source.reference_paths.iter())
            {
                let mut targets: Vec<&Declaration> = Vec::new();
                if let Some(target) = self
                    .function_reference(&source.namespace, path, &mut BTreeSet::new())
                    .or_else(|| self.resolve_path_or_prefix(&source.namespace, path))
                {
                    targets.push(target);
                } else if !path.contains("::") {
                    for candidate in self.entries.values() {
                        if candidate.production
                            && candidate.path == entry.path
                            && candidate.namespace == source.namespace
                            && matches!(candidate.kind, Kind::Function)
                            && candidate.name == *path
                        {
                            targets.push(candidate);
                        }
                    }
                }
                for target in targets {
                    if !target.production
                        || target.path != entry.path
                        || target.local
                        || target.dynamic
                        || target.opaque
                        || target.ecs
                        || target.projection
                        || target.plugin
                    {
                        continue;
                    }
                    let allowed = match target.kind {
                        Kind::Function => target.private,
                        Kind::Struct => target.field_types.is_empty(),
                        _ => false,
                    };
                    if allowed && proved.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                        if matches!(target.kind, Kind::Struct) {
                            for implementation in self.implementations(target) {
                                if implementation.production
                                    && implementation.implemented_trait.is_none()
                                    && !implementation.local
                                    && !implementation.dynamic
                                    && !implementation.opaque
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
        proved.contains(&entry.key)
    }

    pub(super) fn automatic_error_type(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_error_types();
        self.error_types
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn is_error_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Struct | Kind::Enum)
            || entry.ecs
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || entry.bundle_derive.is_some()
            || entry.query_derive.is_some()
            || self.has_bevy_runtime_access(entry)
            || self.renderer_helper_forbidden_field(entry)
        {
            return false;
        }
        if matches!(entry.kind, Kind::Enum)
            && (entry
                .enum_shape
                .as_ref()
                .is_some_and(|shape| shape.component || shape.signal)
                || self.enum_job(entry))
        {
            return false;
        }
        let derives_thiserror = entry.derive_paths.iter().any(|path| {
            self.external_path(&entry.namespace, path, &mut BTreeSet::new())
                .as_deref()
                == Some("thiserror::Error")
        });
        let impls_std_error = self
            .implementations(entry)
            .into_iter()
            .any(|implementation| {
                implementation.production
                    && implementation
                        .implemented_trait
                        .as_deref()
                        .is_some_and(|tr| {
                            matches!(
                                self.external_path(
                                    &implementation.namespace,
                                    tr,
                                    &mut BTreeSet::new()
                                )
                                .as_deref(),
                                Some("std::error::Error" | "core::error::Error")
                            )
                        })
            });
        (derives_thiserror || impls_std_error) && self.renderer_impls_clean(entry)
    }

    #[inline(never)]
    pub(super) fn ensure_error_types(&self) {
        if self.error_types.borrow().is_some() {
            return;
        }
        let mut candidates = BTreeSet::new();
        let mut candidate_names = BTreeSet::new();
        for entry in self.entries.values() {
            if self.is_error_candidate(entry) {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.as_str());
            }
        }
        let mut error_aliases: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if !candidates.is_empty() {
            for entry in self.entries.values() {
                if !entry.production || !matches!(entry.kind, Kind::Alias) {
                    continue;
                }
                let mut targets = Vec::new();
                for path in &entry.field_paths {
                    if let Some(target) = self.resolve(&entry.namespace, path, &mut BTreeSet::new())
                        && candidates.contains(&target.key)
                    {
                        targets.push(target.key.clone());
                    }
                }
                if !targets.is_empty() {
                    candidate_names.insert(entry.name.as_str());
                    error_aliases.insert(entry.key.clone(), targets);
                }
            }
        }
        let mut proved = BTreeSet::new();
        let mut queue = Vec::new();
        if !candidates.is_empty() {
            self.ensure_job_adapters();
            self.ensure_serde_dtos();
            self.ensure_ecs_commands();
            self.ensure_renderer_graph();
            self.ensure_stateless_adapters();
            self.ensure_drop_guards();
            self.ensure_native_io_adapters();
            let jobs = self.job_adapters.borrow();
            let dtos = self.serde_dtos.borrow();
            let cmds = self.ecs_commands.borrow();
            let renderers = self.renderer_graph.borrow();
            let adapters = self.stateless_adapters.borrow();
            let guards = self.drop_guards.borrow();
            let native_io = self.native_io_adapters.borrow();
            for owner in self.entries.values() {
                if !owner.production || owner.local || owner.dynamic || owner.opaque {
                    continue;
                }
                let valid_root =
                    (owner.ecs || owner.bundle_derive.is_some() || owner.query_derive.is_some())
                        && self.used(owner)
                        || matches!(owner.kind, Kind::Function) && self.registered(owner)
                        || jobs.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || dtos.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || cmds.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || renderers.as_ref().is_some_and(|(roots, helpers)| {
                            roots.contains(&owner.key) || helpers.contains(&owner.key)
                        })
                        || adapters
                            .as_ref()
                            .is_some_and(|keys| keys.contains(&owner.key))
                        || guards
                            .as_ref()
                            .is_some_and(|keys| keys.contains(&owner.key))
                        || native_io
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
                        if let Some(aliased) = error_aliases.get(&target.key) {
                            for error_key in aliased {
                                if proved.insert(error_key.clone()) {
                                    queue.push(error_key.clone());
                                }
                            }
                        }
                    }
                }
            }
            drop(jobs);
            drop(dtos);
            drop(cmds);
            drop(renderers);
            drop(adapters);
            drop(guards);
            drop(native_io);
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
                for implementation in self.implementations(entry) {
                    if implementation.production
                        && !implementation.local
                        && !implementation.dynamic
                        && !implementation.opaque
                        && !self.has_bevy_runtime_access(implementation)
                    {
                        finalized.insert(implementation.key.clone());
                    }
                }
            }
            proved = finalized;
        }
        *self.error_types.borrow_mut() = Some(proved);
    }

    pub(super) fn automatic_stateless_adapter(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_stateless_adapters();
        self.stateless_adapters
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn stateless_adapter_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Struct)
            || entry.has_fields
            || !entry.field_types.is_empty()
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
        let impls = self.implementations(entry);
        let mut has_impl = false;
        for implementation in impls {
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
            has_impl = true;
        }
        has_impl
    }

    #[inline(never)]
    pub(super) fn ensure_stateless_adapters(&self) {
        if self.stateless_adapters.borrow().is_some() {
            return;
        }
        let mut candidates = BTreeSet::new();
        let mut candidate_names = BTreeSet::new();
        for entry in self.entries.values() {
            if self.stateless_adapter_candidate(entry) {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.as_str());
            }
        }
        let mut proved = BTreeSet::new();
        let mut queue = Vec::new();
        if !candidates.is_empty() {
            self.ensure_job_adapters();
            self.ensure_renderer_graph();
            self.ensure_ecs_commands();
            self.ensure_serde_dtos();
            let jobs = self.job_adapters.borrow();
            let renderers = self.renderer_graph.borrow();
            let cmds = self.ecs_commands.borrow();
            let dtos = self.serde_dtos.borrow();
            for owner in self.entries.values() {
                if !owner.production || owner.local || owner.opaque {
                    continue;
                }
                let valid_root =
                    (owner.ecs || owner.bundle_derive.is_some() || owner.query_derive.is_some())
                        && self.used(owner)
                        || matches!(owner.kind, Kind::Function) && self.registered(owner)
                        || self.automatic_binary_entrypoint(owner)
                        || self.automatic_pre_world_boundary(owner)
                        || jobs.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || renderers.as_ref().is_some_and(|(roots, helpers)| {
                            roots.contains(&owner.key) || helpers.contains(&owner.key)
                        })
                        || cmds.as_ref().is_some_and(|keys| keys.contains(&owner.key))
                        || dtos.as_ref().is_some_and(|keys| keys.contains(&owner.key));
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
            drop(renderers);
            drop(cmds);
            drop(dtos);
            while let Some(owner_key) = queue.pop() {
                let owner = &self.entries[&owner_key];
                for implementation in self.implementations(owner) {
                    if !implementation.production {
                        continue;
                    }
                    for path in implementation
                        .field_paths
                        .iter()
                        .chain(implementation.reference_paths.iter())
                    {
                        if !path
                            .split("::")
                            .any(|segment| candidate_names.contains(segment))
                        {
                            continue;
                        }
                        let Some(target) =
                            self.resolve_path_or_prefix(&implementation.namespace, path)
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
        *self.stateless_adapters.borrow_mut() = Some(proved);
    }
}
