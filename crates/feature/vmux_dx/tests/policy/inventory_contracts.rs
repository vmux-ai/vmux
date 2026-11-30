use super::*;
use std::collections::BTreeSet;
use syn::{Item, Type};

impl Inventory {
    #[inline(never)]
    pub(super) fn automatic_contract_conversion(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Impl)
            || entry.local
            || entry.dynamic
            || entry.opaque
        {
            return false;
        }
        let Some(interface) = entry.implemented_trait.as_deref() else {
            return false;
        };
        let tail = interface.rsplit("::").next().unwrap_or(interface);
        if !matches!(tail, "From" | "TryFrom") {
            return false;
        }
        if entry
            .owner
            .as_deref()
            .and_then(|owner| self.resolve(&entry.namespace, owner, &mut BTreeSet::new()))
            .is_some()
        {
            return false;
        }
        let resolved = self.external_path(&entry.namespace, interface, &mut BTreeSet::new());
        let standard = match resolved.as_deref() {
            Some(
                "std::convert::From"
                | "core::convert::From"
                | "std::convert::TryFrom"
                | "core::convert::TryFrom",
            ) => true,
            None => {
                matches!(interface, "From" | "TryFrom")
                    && !self.local_binding(&entry.namespace, interface)
            }
            _ => false,
        };
        if !standard
            || self.has_bevy_runtime_access(entry)
            || self.renderer_has_forbidden_access(entry)
        {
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
        let mut has_contract = false;
        for reference in &arg_paths {
            let Some(source) = self.resolve(&entry.namespace, reference, &mut BTreeSet::new())
            else {
                continue;
            };
            if source.contract && !source.projection {
                has_contract = true;
            } else {
                return false;
            }
        }
        has_contract
    }

    pub(super) fn automatic_ecs_command(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_ecs_commands();
        self.ecs_commands
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    #[inline(never)]
    pub(super) fn ensure_ecs_commands(&self) {
        if self.ecs_commands.borrow().is_some() {
            return;
        }
        let mut candidates = BTreeSet::new();
        let mut candidate_names = BTreeSet::new();
        for entry in self.entries.values() {
            if !entry.production
                || !matches!(entry.kind, Kind::Struct)
                || entry.local
                || entry.dynamic
                || entry.opaque
                || entry.ecs
                || entry.projection
            {
                continue;
            }
            let has_command_impl = self
                .implementations(entry)
                .into_iter()
                .any(|implementation| self.real_command_impl(implementation));
            if has_command_impl {
                candidates.insert(entry.key.clone());
                candidate_names.insert(entry.name.as_str());
            }
        }
        let mut proved = BTreeSet::new();
        if !candidates.is_empty() {
            for owner in self.entries.values() {
                if !owner.production || owner.local || owner.dynamic || owner.opaque {
                    continue;
                }
                let valid_caller =
                    (owner.ecs || owner.bundle_derive.is_some() || owner.query_derive.is_some())
                        && self.used(owner)
                        || matches!(owner.kind, Kind::Function) && self.registered(owner);
                if !valid_caller {
                    continue;
                }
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
                        if target.namespace.split("::").next() == owner_crate
                            && candidates.contains(&target.key)
                        {
                            proved.insert(target.key.clone());
                            for implementation in self.implementations(target) {
                                if implementation.production
                                    && !implementation.local
                                    && !implementation.dynamic
                                    && !implementation.opaque
                                    && (self.real_command_impl(implementation)
                                        || implementation.implemented_trait.is_none())
                                {
                                    proved.insert(implementation.key.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        *self.ecs_commands.borrow_mut() = Some(proved);
    }

    pub(super) fn real_command_impl(&self, implementation: &Declaration) -> bool {
        if !implementation.production
            || !matches!(implementation.kind, Kind::Impl)
            || implementation.local
            || implementation.dynamic
            || implementation.opaque
        {
            return false;
        }
        let Some(interface) = implementation.implemented_trait.as_deref() else {
            return false;
        };
        self.framework_handle(&implementation.namespace, interface, &mut BTreeSet::new())
            .as_deref()
            == Some("Command")
            && implementation
                .bodies
                .iter()
                .any(|body| body.production && body.name == "apply")
    }

    pub(super) fn automatic_serde_dto(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_serde_dtos();
        self.serde_dtos
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn serde_dto_forbidden_field(&self, entry: &Declaration) -> bool {
        for path in &entry.field_paths {
            let tail = path.rsplit("::").next().unwrap_or(path);
            let forbidden_name = matches!(
                tail,
                "Mutex"
                    | "RwLock"
                    | "OnceLock"
                    | "LazyLock"
                    | "RefCell"
                    | "AtomicBool"
                    | "AtomicU8"
                    | "AtomicU16"
                    | "AtomicU32"
                    | "AtomicU64"
                    | "AtomicUsize"
                    | "AtomicI8"
                    | "AtomicI16"
                    | "AtomicI32"
                    | "AtomicI64"
                    | "AtomicIsize"
                    | "AtomicPtr"
            );
            if forbidden_name {
                return true;
            }
            if let Some(field) = self.resolve(&entry.namespace, path, &mut BTreeSet::new()) {
                if field.key == entry.key {
                    continue;
                }
                if !field.production || field.local || field.dynamic || field.opaque {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn serde_dto_candidate(&self, entry: &Declaration) -> bool {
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
            || self.serde_dto_forbidden_field(entry)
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
        let has_serde = entry.contract
            || entry.derive_paths.iter().any(|path| {
                self.external_path(&entry.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|target| {
                        matches!(
                            target.as_str(),
                            "serde::Deserialize"
                                | "serde::Serialize"
                                | "serde_derive::Deserialize"
                                | "serde_derive::Serialize"
                                | "rkyv::Archive"
                                | "rkyv::Serialize"
                                | "rkyv::Deserialize"
                        )
                    })
            });
        has_serde && self.renderer_impls_clean(entry)
    }

    #[inline(never)]
    pub(super) fn ensure_serde_dtos(&self) {
        if self.serde_dtos.borrow().is_some() {
            return;
        }
        let mut candidates = BTreeSet::new();
        let mut candidate_names = BTreeSet::new();
        for entry in self.entries.values() {
            if self.serde_dto_candidate(entry) {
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
            self.ensure_renderer_graph();
            let jobs = self.job_adapters.borrow();
            let renderers = self.renderer_graph.borrow();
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
                        });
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
                        && !self.renderer_has_forbidden_access(implementation)
                    {
                        finalized.insert(implementation.key.clone());
                    }
                }
            }
            proved = finalized;
        }
        *self.serde_dtos.borrow_mut() = Some(proved);
    }

    pub(super) fn automatic_inventory_macro(&self, entry: &Declaration) -> bool {
        if !matches!(entry.kind, Kind::Macro)
            || entry.local
            || entry.dynamic
            || entry.inventory_inputs.is_empty()
        {
            return false;
        }
        for (interface, input) in &entry.inventory_inputs {
            let Some(interface) =
                self.external_path(&entry.namespace, interface, &mut BTreeSet::new())
            else {
                return false;
            };
            if !matches!(
                interface.as_str(),
                "inventory::collect" | "inventory::submit"
            ) {
                return false;
            }
            let Some(target) = self.resolve(&entry.namespace, input, &mut BTreeSet::new()) else {
                return false;
            };
            if !matches!(target.kind, Kind::Struct)
                || target.local
                || target.dynamic
                || target.opaque
                || self.has_bevy_runtime_access(target)
            {
                return false;
            }
        }
        true
    }

    pub(super) fn contract_standard_impl(
        &self,
        entry: &Declaration,
        declaration: &Declaration,
        policy: &Policy,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !entry.production
            || !declaration.contract
            || entry.local
            || entry.dynamic
            || entry.opaque
            || self.has_bevy_runtime_access(entry)
            || self.renderer_has_forbidden_access(entry)
        {
            return false;
        }
        let Some(interface) = entry.implemented_trait.as_deref() else {
            return false;
        };
        let resolved = self.external_path(&entry.namespace, interface, &mut BTreeSet::new());
        let is_value_trait = match resolved.as_deref() {
            Some(
                "std::fmt::Display"
                | "core::fmt::Display"
                | "std::fmt::Debug"
                | "core::fmt::Debug"
                | "std::default::Default"
                | "core::default::Default"
                | "std::clone::Clone"
                | "core::clone::Clone"
                | "std::cmp::PartialEq"
                | "core::cmp::PartialEq"
                | "std::cmp::Eq"
                | "core::cmp::Eq"
                | "std::hash::Hash"
                | "core::hash::Hash",
            ) => true,
            None => {
                matches!(
                    interface,
                    "Display" | "Debug" | "Default" | "Clone" | "PartialEq" | "Eq" | "Hash"
                ) && !self.local_binding(&entry.namespace, interface)
            }
            _ => false,
        };
        if is_value_trait {
            return true;
        }
        if declaration.projection {
            return false;
        }
        let standard = match resolved.as_deref() {
            Some(
                "std::convert::From"
                | "core::convert::From"
                | "std::convert::TryFrom"
                | "core::convert::TryFrom"
                | "std::convert::AsRef"
                | "core::convert::AsRef",
            ) => true,
            None => {
                matches!(interface, "From" | "TryFrom" | "AsRef")
                    && !self.local_binding(&entry.namespace, interface)
            }
            _ => false,
        };
        if !standard {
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
        for reference in &arg_paths {
            let Some(field) = self.resolve(&entry.namespace, reference, &mut BTreeSet::new())
            else {
                continue;
            };
            if field.key == declaration.key || field.key == entry.key {
                continue;
            }
            let owned = field.contract
                || field.ecs && self.used(field)
                || self.automatic_owned_value(field)
                || self.automatic_boundary(field)
                || policy
                    .values
                    .iter()
                    .any(|value| value.key == field.key && !value.lifetime.trim().is_empty())
                || policy.boundaries.iter().any(|boundary| {
                    boundary.key == field.key
                        && boundary.fingerprint == field.fingerprint
                        && boundary.valid()
                });
            if !owned {
                return false;
            }
        }
        let _ = visiting;
        true
    }

    pub(super) fn automatic_compiler_helper(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_compiler_helpers();
        self.compiler_helpers
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn ensure_compiler_helpers(&self) {
        if self.compiler_helpers.borrow().is_some() {
            return;
        }
        let mut helpers = BTreeSet::new();
        let mut queue = Vec::new();
        for entry in self.entries.values() {
            if entry.production && self.registered_compiler_owner(entry) {
                queue.push(entry.key.clone());
            }
        }
        while let Some(source_key) = queue.pop() {
            let source = &self.entries[&source_key];
            let source_crate = source.namespace.split("::").next();
            let mut origins = vec![source];
            if matches!(source.kind, Kind::Struct | Kind::Enum) {
                for implementation in self.implementations(source) {
                    if implementation.production {
                        origins.push(implementation);
                    }
                }
            }
            for origin in origins {
                for path in origin
                    .field_paths
                    .iter()
                    .chain(origin.reference_paths.iter())
                    .chain(origin.rendered.iter())
                {
                    let target = self
                        .resolve_path_or_prefix(&origin.namespace, path)
                        .or_else(|| {
                            self.function_reference(&origin.namespace, path, &mut BTreeSet::new())
                        })
                        .or_else(|| self.resolve_direct_import_function(&origin.namespace, path));
                    let Some(target) = target else {
                        continue;
                    };
                    if !target.production
                        || target.namespace.split("::").next() != source_crate
                        || target.ecs
                        || target.projection
                        || self.has_bevy_runtime_access(target)
                        || !matches!(
                            target.kind,
                            Kind::Struct | Kind::Enum | Kind::Function | Kind::Const | Kind::Alias
                        )
                    {
                        continue;
                    }
                    if helpers.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                    }
                }
            }
        }
        let mut finalized = helpers.clone();
        for key in &helpers {
            let entry = &self.entries[key];
            if matches!(entry.kind, Kind::Struct | Kind::Enum) {
                for implementation in self.implementations(entry) {
                    if implementation.production && !self.has_bevy_runtime_access(implementation) {
                        finalized.insert(implementation.key.clone());
                    }
                }
            }
        }
        *self.compiler_helpers.borrow_mut() = Some(finalized);
    }

    pub(super) fn store_schema(&self, entry: &Declaration) -> bool {
        if !entry.production || entry.local || entry.dynamic || entry.opaque || entry.projection {
            return false;
        }
        if matches!(entry.kind, Kind::Struct) && !entry.has_fields {
            return entry.contract_paths.iter().any(|path| {
                self.function_reference(&entry.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|attr| {
                        matches!(
                            attr.key.as_str(),
                            "crates/util/vmux_macro/src/lib.rs||fn:store"
                                | "crates/util/vmux_macro/src/lib.rs||fn:ecs_store"
                                | "crates/util/vmux_macro/src/lib.rs||fn:types"
                        ) && attr.reference_paths.contains("proc_macro_attribute")
                    })
            });
        }
        if matches!(entry.kind, Kind::Alias)
            && entry.field_types.len() == 1
            && let Type::Path(path) = &entry.field_types[0]
            && path.qself.is_none()
            && self
                .resolve(
                    &entry.namespace,
                    &References::path(&path.path),
                    &mut BTreeSet::new(),
                )
                .is_some_and(|target| {
                    matches!(
                        target.key.as_str(),
                        "crates/util/vmux_store/src/schema.rs||struct:Types"
                            | "crates/util/vmux_ecs/src/store.rs||struct:Types"
                    )
                })
            && let Some(last) = path.path.segments.last()
            && let syn::PathArguments::AngleBracketed(arguments) = &last.arguments
            && arguments.args.len() == 1
            && let syn::GenericArgument::Type(Type::Path(schema)) = &arguments.args[0]
            && schema.qself.is_none()
        {
            return self
                .resolve(
                    &entry.namespace,
                    &References::path(&schema.path),
                    &mut BTreeSet::new(),
                )
                .is_some_and(|target| self.store_schema(target));
        }
        false
    }

    pub(super) fn host_page_marker(&self, entry: &Declaration) -> bool {
        self.page_macro_struct(entry)
            && entry.page_components.is_empty()
            && entry.page_inputs.is_empty()
            && entry.page_input_errors.is_empty()
            && self.implementations(entry).is_empty()
    }

    pub(super) fn automatic_pre_world_boundary(&self, entry: &Declaration) -> bool {
        if !entry.production || entry.dynamic || entry.ecs || entry.projection {
            return false;
        }
        let path = entry.path.as_str();
        if matches!(entry.kind, Kind::Script) {
            return matches!(path, "scripts/hooks/pre-push" | "scripts/install.sh");
        }
        if entry.opaque || self.has_bevy_runtime_access(entry) {
            return false;
        }
        if path == "crates/feature/vmux_dx/tests/policy.rs"
            || path.starts_with("crates/feature/vmux_dx/tests/policy/")
            || path == "crates/feature/vmux_dx/tests/conventions.rs"
            || path.starts_with("crates/feature/vmux_dx/tests/conventions/")
            || path == "crates/feature/vmux_dx/src/compiler_inputs.rs"
        {
            return true;
        }
        if entry.local {
            return false;
        }
        path.starts_with("crates/util/vmux_macro/src/")
            || path.starts_with("patches/cargo-packager/")
            || path == "patches/bevy_cef_debug_render_process-0.5.2/src/main.rs"
                && matches!(entry.kind, Kind::Function)
                && entry.name == "main"
            || matches!(
                path,
                "crates/build_cfg.rs"
                    | "crates/build_cfg_git.rs"
                    | "crates/build_git_env.rs"
                    | "crates/build_platform_cfg.rs"
                    | "crates/build_product.rs"
                    | "crates/build_cfg_product.rs"
                    | "scripts/ui_build.rs"
                    | "scripts/ui_stylesheet.rs"
            )
            || path.ends_with("/build.rs")
    }

    pub(super) fn automatic_job_adapter(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_job_adapters();
        self.job_adapters
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }
}
