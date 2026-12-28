use super::compiler_inputs::CompilerInputs;
use super::*;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;
use syn::Type;
use syn::ext::IdentExt;
use syn::visit::Visit;

type InventoryJob = Box<dyn FnOnce(&Inventory) + Send>;

struct WorkspaceInventoryWorker {
    sender: Mutex<mpsc::Sender<InventoryJob>>,
}

static WORKSPACE_INVENTORY: OnceLock<WorkspaceInventoryWorker> = OnceLock::new();

impl WorkspaceInventoryWorker {
    fn start(root: &'static Path) -> Self {
        let (sender, receiver) = mpsc::channel::<InventoryJob>();
        thread::Builder::new()
            .name("policy-workspace-inventory".to_string())
            .spawn(move || {
                let inventory = Inventory::workspace(root);
                while let Ok(job) = receiver.recv() {
                    job(&inventory);
                }
            })
            .expect("spawn policy workspace inventory worker");
        Self {
            sender: Mutex::new(sender),
        }
    }

    fn execute<R: Send + 'static>(&self, f: impl FnOnce(&Inventory) -> R + Send + 'static) -> R {
        let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<R, Box<dyn Any + Send>>>(1);
        let job: InventoryJob = Box::new(move |inventory| {
            let outcome = catch_unwind(AssertUnwindSafe(|| f(inventory)));
            let _ = reply_tx.send(outcome);
        });
        {
            let guard = self.sender.lock().expect("inventory worker sender lock");
            guard
                .send(job)
                .expect("send job to policy workspace inventory worker");
        }
        match reply_rx
            .recv()
            .expect("receive result from policy workspace inventory worker")
        {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }
}

impl Inventory {
    pub(super) fn real_query_registrations(&self) -> BTreeSet<String> {
        let mut registered = BTreeSet::new();
        for implementation in self.entries.values() {
            if !implementation.plugin
                || implementation
                    .plugin_path
                    .as_deref()
                    .and_then(|path| {
                        self.framework_handle(&implementation.namespace, path, &mut BTreeSet::new())
                    })
                    .as_deref()
                    != Some("Plugin")
            {
                continue;
            }
            for (app, callback) in &implementation.registered_systems {
                if self
                    .framework_handle(&implementation.namespace, app, &mut BTreeSet::new())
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
                if function.production == implementation.production && self.registered(function) {
                    registered.insert(function.key.clone());
                }
            }
        }
        registered
    }

    pub(super) fn enum_job(&self, entry: &Declaration) -> bool {
        for implementation in self.implementations(entry) {
            if !matches!(implementation.kind, Kind::Impl) {
                continue;
            }
            for path in &implementation.reference_paths {
                let Some(target) =
                    self.resolve(&implementation.namespace, path, &mut BTreeSet::new())
                else {
                    continue;
                };
                if matches!(
                    target.key.as_str(),
                    "crates/sdk/vmux_job/src/lib.rs||trait:Job"
                        | "crates/sdk/vmux_ecs/src/jobs.rs||trait:Job"
                ) {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn body_owner(&self, key: &str) -> Option<&Declaration> {
        if let Some(entry) = self.entries.get(key)
            && entry.bodies.iter().any(|body| body.key == key)
        {
            return Some(entry);
        }
        let (owner, _) = key.rsplit_once("::")?;
        self.entries
            .get(owner)
            .filter(|entry| entry.bodies.iter().any(|body| body.key == key))
    }

    pub(super) fn shape_matches(&self, key: &str, fingerprint: &str) -> bool {
        if let Some(entry) = self.entries.get(key)
            && entry.enum_shape.is_some()
        {
            return entry.fingerprint == fingerprint;
        }
        self.body_owner(key).is_some_and(|entry| {
            entry
                .bodies
                .iter()
                .any(|body| body.key == key && body.fingerprint == fingerprint)
        })
    }

    pub(super) fn nominal<'a>(&'a self, mut entry: &'a Declaration) -> Option<&'a Declaration> {
        let mut visiting = BTreeSet::new();
        while matches!(entry.kind, Kind::Alias) {
            if !visiting.insert(entry.key.clone()) {
                return None;
            }
            let Type::Path(path) = entry.field_types.first()? else {
                return None;
            };
            let path = path
                .path
                .segments
                .iter()
                .map(|part| part.ident.unraw().to_string())
                .collect::<Vec<_>>()
                .join("::");
            entry = self.resolve(&entry.namespace, &path, &mut BTreeSet::new())?;
        }
        Some(entry)
    }

    pub(super) fn with_workspace<R: Send + 'static>(
        f: impl FnOnce(&Self) -> R + Send + 'static,
    ) -> R {
        WORKSPACE_INVENTORY
            .get_or_init(|| WorkspaceInventoryWorker::start(Workspace::root()))
            .execute(f)
    }

    pub(super) fn workspace(root: &Path) -> Self {
        let mut inventory = Self::default();
        for directory in ["crates", "examples", "website", "patches", "scripts"] {
            inventory.walk(root, &root.join(directory));
        }
        inventory.resolve_usage();
        inventory
    }

    pub(super) fn walk(&mut self, root: &Path, directory: &Path) {
        let mut paths = Vec::new();
        for item in std::fs::read_dir(directory).expect("ownership source directory") {
            paths.push(item.expect("ownership directory entry").path());
        }
        paths.sort_by_key(|path| {
            let order = match path.file_name().and_then(|name| name.to_str()) {
                Some("lib.rs" | "mod.rs") => 0,
                Some("main.rs") => 1,
                _ if path.is_dir() => 3,
                _ => 2,
            };
            (order, path.clone())
        });
        for path in paths {
            if path.is_dir() {
                if matches!(
                    path.file_name().and_then(|name| name.to_str()),
                    Some(
                        "target"
                            | "node_modules"
                            | ".git"
                            | ".worktrees"
                            | "dist"
                            | ".vmux"
                            | ".build-tools"
                    )
                ) {
                    continue;
                }
                self.walk(root, &path);
            } else if matches!(
                path.extension().and_then(|name| name.to_str()),
                Some("rs" | "js" | "sh")
            ) || path
                .strip_prefix(root)
                .is_ok_and(|relative| relative == Path::new("scripts/hooks/pre-push"))
            {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .expect("UTF-8 source path");
                let source = std::fs::read_to_string(&path).expect("read ownership source");
                if CompilerInputs::current().owner(&path).is_some() {
                    self.script(relative, &source);
                } else {
                    self.source(relative, &source);
                }
            }
        }
    }

    pub(super) fn fixture(source: &str) -> Self {
        let mut inventory = Self::default();
        inventory.source("fixture.rs", source);
        inventory.resolve_usage();
        inventory
    }

    pub(super) fn source(&mut self, path: &str, source: &str) {
        self.lookup_ready = false;
        self.local_bindings.get_mut().clear();
        self.interface_fields.clear();
        self.bundle_used_keys.clear();
        self.fixture_bundle_used_keys.clear();
        self.event_used_keys.clear();
        self.fixture_event_used_keys.clear();
        self.event_instantiations.clear();
        self.clear_generated_queries();
        self.sources.insert(path.into(), source.into());
        if path.ends_with(".rs") {
            let namespace = self.namespace(path, &[]).0;
            if let Some(root) = namespace.split("::").next() {
                self.roots.insert(root.to_string());
                self.imports.entry(root.to_string()).or_default();
            }
        }
        self.root_bindings.get_mut().clear();
        self.root_namespaces.get_mut().clear();
        self.root_modules.get_mut().clear();
        self.exported_binding_cache.get_mut().clear();
        self.root_declarations.get_mut().clear();
        self.owner_reference_cache.get_mut().clear();
        self.boundary_reference_cache.get_mut().clear();
        self.framework_handle_cache.get_mut().clear();
        self.function_reference_cache.get_mut().clear();
        *self.states_by_function.get_mut() = None;
        *self.constructors_by_owner.get_mut() = None;
        *self.shadowed_roots.get_mut() = None;
        *self.automatic_boundary_keys.get_mut() = None;
        *self.renderer_graph.get_mut() = None;
        *self.job_adapters.get_mut() = None;
        *self.compiler_helpers.get_mut() = None;
        *self.ecs_commands.get_mut() = None;
        *self.serde_dtos.get_mut() = None;
        *self.error_types.get_mut() = None;
        *self.stateless_adapters.get_mut() = None;
        *self.value_handles.get_mut() = None;
        *self.drop_guards.get_mut() = None;
        *self.cef_ffi.get_mut() = None;
        *self.parser_visitors.get_mut() = None;
        *self.static_traits.get_mut() = None;
        *self.native_io_adapters.get_mut() = None;
        *self.adapter_helpers.get_mut() = None;
        *self.ui_transport_projections.get_mut() = None;
        *self.enum_owner_candidates.get_mut() = None;
        *self.owned_values.get_mut() = None;
        *self.test_fixtures.get_mut() = None;
        *self.implementation_index.get_mut() = None;
        if !path.ends_with(".rs") {
            self.script(path, source);
            return;
        }
        let file = match self.parsed.get(path) {
            Some((cached, file)) if cached == source => Rc::clone(file),
            _ => {
                let file = Rc::new(
                    syn::parse_file(source).unwrap_or_else(|error| panic!("{path}: {error}")),
                );
                self.parsed
                    .insert(path.into(), (source.into(), Rc::clone(&file)));
                file
            }
        };
        let mut usage = Usage {
            testing: path.contains("/tests/"),
            namespace: self.namespace(path, &[]).0,
            ..Usage::default()
        };
        usage.visit_file(&file);
        usage.visit_file(&file);
        self.usage.insert(path.to_string(), usage);
        Declarations {
            path,
            scope: Vec::new(),
            inventory: self,
            production: true,
        }
        .visit_file(&file);
        self.root_namespaces.get_mut().clear();
        self.root_modules.get_mut().clear();
        self.exported_binding_cache.get_mut().clear();
        self.root_declarations.get_mut().clear();
    }

    pub(super) fn namespace(&self, path: &str, scope: &[String]) -> Namespace {
        let original = Namespace::of(path, scope);
        let Some(candidates) = self
            .resolved_namespaces
            .get(path)
            .or_else(|| self.module_namespaces.get(path))
        else {
            return original;
        };
        if candidates.len() != 1 {
            return original;
        }
        let root = Namespace::of(path, &[]).0;
        let suffix = original.0.strip_prefix(&root).unwrap();
        Namespace(format!("{}{suffix}", candidates.first().unwrap()))
    }

    pub(super) fn script(&mut self, path: &str, source: &str) {
        self.owner_reference_cache.get_mut().clear();
        self.boundary_reference_cache.get_mut().clear();
        self.framework_handle_cache.get_mut().clear();
        self.function_reference_cache.get_mut().clear();
        *self.states_by_function.get_mut() = None;
        *self.constructors_by_owner.get_mut() = None;
        *self.shadowed_roots.get_mut() = None;
        *self.automatic_boundary_keys.get_mut() = None;
        *self.renderer_graph.get_mut() = None;
        *self.job_adapters.get_mut() = None;
        *self.compiler_helpers.get_mut() = None;
        *self.ecs_commands.get_mut() = None;
        *self.serde_dtos.get_mut() = None;
        *self.error_types.get_mut() = None;
        *self.stateless_adapters.get_mut() = None;
        *self.value_handles.get_mut() = None;
        *self.drop_guards.get_mut() = None;
        *self.cef_ffi.get_mut() = None;
        *self.parser_visitors.get_mut() = None;
        *self.static_traits.get_mut() = None;
        *self.native_io_adapters.get_mut() = None;
        *self.adapter_helpers.get_mut() = None;
        *self.ui_transport_projections.get_mut() = None;
        *self.enum_owner_candidates.get_mut() = None;
        *self.owned_values.get_mut() = None;
        *self.test_fixtures.get_mut() = None;
        *self.implementation_index.get_mut() = None;
        let key = format!("{path}||script");
        self.entries.insert(
            key.clone(),
            Declaration {
                registrations: BTreeSet::new(),
                generic_traits: BTreeMap::new(),
                syntax: None,
                bundle_options: None,
                bundle_derive: None,
                key,
                path: path.into(),
                namespace: String::new(),
                name: path.into(),
                kind: Kind::Script,
                fingerprint: Declaration::fingerprint(source),
                enum_shape: None,
                bodies: Vec::new(),
                ecs: false,
                syntax_ecs: false,
                parameter: false,
                plugin: false,
                plugin_path: None,
                parameter_path: None,
                plugin_children: BTreeSet::new(),
                plugin_arguments: BTreeSet::new(),
                system_arguments: BTreeSet::new(),
                registered_systems: BTreeSet::new(),
                field_types: Vec::new(),
                associated_types: BTreeMap::new(),
                implemented_type: None,
                implemented_trait: None,
                relation_target: None,
                relation_source: None,
                component_hooks: BTreeSet::new(),
                declared_hooks: BTreeSet::new(),
                component_path: None,
                derive_paths: BTreeSet::new(),
                required_components: BTreeSet::new(),
                contract: false,
                contract_paths: BTreeSet::new(),
                component_attributes: BTreeSet::new(),
                projection: false,
                test: false,
                production: true,
                private: false,
                has_fields: false,
                unit_mutex: false,
                owner: None,
                reference_paths: BTreeSet::new(),
                included_sources: BTreeSet::new(),
                page_inputs: BTreeSet::new(),
                page_components: BTreeSet::new(),
                page_input_errors: BTreeSet::new(),
                launch_components: BTreeSet::new(),
                routable_components: BTreeSet::new(),
                inventory_inputs: BTreeSet::new(),
                native_class: None,
                dom_mounts: BTreeSet::new(),
                rendered: BTreeSet::new(),
                renderer: false,
                fields: BTreeSet::new(),
                field_paths: BTreeSet::new(),
                generic_bindings: BTreeSet::new(),
                generic_parameters: Vec::new(),
                plugin_parameters: Vec::new(),
                component_bindings: BTreeMap::new(),
                local: false,
                dynamic: false,
                opaque: true,
                query_options: None,
                query_derive: None,
                generated_query: None,
            },
        );
    }

    pub(super) fn key(&self, suffix: &str) -> String {
        self.entries
            .keys()
            .find(|key| key.ends_with(suffix))
            .expect("fixture declaration")
            .clone()
    }

    pub(super) fn matches(&self, key: &str, fingerprint: &str) -> bool {
        self.entries
            .get(key)
            .is_some_and(|entry| entry.fingerprint == fingerprint)
    }

    pub(super) fn canonical(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !visiting.insert(entry.key.clone()) {
            return false;
        }
        if entry.generated_query.is_some() {
            return self.canonical_query_item(entry, policy, visiting);
        }
        if self.automatic_boundary(entry)
            || self.fixture_bootstrap(entry)
            || self.automatic_test_fixture(entry)
        {
            return true;
        }
        if matches!(entry.kind, Kind::Script) && entry.path.ends_with(".rs") {
            let Some(owner) = CompilerInputs::current().owner(Path::new(&entry.path)) else {
                return false;
            };
            let Some(owner) = self.entries.get(owner) else {
                return false;
            };
            return !owner.production && self.canonical(owner, policy, visiting);
        }
        if policy.boundaries.iter().any(|boundary| {
            boundary.key == entry.key
                && boundary.fingerprint == entry.fingerprint
                && boundary.valid()
        }) {
            return true;
        }
        if self.automatic_owned_value(entry) {
            return true;
        }
        if let Some(value) = policy.values.iter().find(|value| value.key == entry.key)
            && let Some(owner) = self.entries.get(&value.owner)
            && !value.lifetime.trim().is_empty()
            && !entry.local
            && !entry.dynamic
            && !entry.opaque
            && self.owner_references(owner, entry)
        {
            return self.value_root(owner, policy, &mut BTreeSet::new());
        }
        if entry.test {
            return true;
        }
        if entry.projection && entry.ecs {
            return false;
        }
        if entry.contract && !matches!(entry.kind, Kind::Impl) {
            return true;
        }
        if entry.local || entry.dynamic || entry.opaque {
            return false;
        }
        if matches!(entry.kind, Kind::Trait) {
            return self.event_trait_owner(entry, policy, visiting);
        }
        if entry.bundle_derive.is_some() {
            return self.canonical_bundle(entry, policy, visiting);
        }
        for path in &entry.derive_paths {
            if path.rsplit("::").next() == Some("Bundle")
                && self
                    .resolve(&entry.namespace, path, &mut BTreeSet::new())
                    .is_some()
            {
                return false;
            }
        }
        if self
            .interface_fields
            .get(&entry.key)
            .is_some_and(|instances| {
                instances
                    .iter()
                    .any(|(production, _)| *production == entry.production)
            })
            && self.event_interface(entry).is_some()
        {
            return self.used(entry) && self.canonical_interface_fields(entry, policy, visiting);
        }
        if entry.query_derive.is_some() {
            return self.canonical_query_data(entry, policy, visiting);
        }
        if let Some(owner) = &entry.owner {
            let Some(declaration) = self.resolve(&entry.namespace, owner, &mut BTreeSet::new())
            else {
                return false;
            };
            let declaration = self.nominal(declaration).unwrap_or(declaration);
            if declaration.generated_query.is_some() {
                let Some(Type::Path(value)) = &entry.implemented_type else {
                    return false;
                };
                let Some(fields) = self.generated_field_types(&entry.namespace, value, declaration)
                else {
                    return false;
                };
                if fields
                    .iter()
                    .any(|field| !self.query_item_field(entry, field, policy, &mut BTreeSet::new()))
                {
                    return false;
                }
            }
            if declaration.projection {
                return declaration.contract
                    && self.contract_standard_impl(entry, declaration, policy, visiting);
            }
            let impl_on_proved_boundary = entry.production
                && !entry.plugin
                && !self.has_bevy_runtime_access(entry)
                && !declaration.contract
                && !declaration.plugin
                && !self.framework_bootstrap(declaration)
                && !self.manifest_source(declaration)
                && !self.typed_page(declaration)
                && !self.host_page_marker(declaration)
                && !self.store_schema(declaration)
                && self.automatic_boundary(declaration);
            if !declaration.ecs
                && declaration.bundle_derive.is_none()
                && declaration.generated_query.is_none()
                && !impl_on_proved_boundary
                && !self.automatic_owned_value(declaration)
                && !self.automatic_value_handle(declaration)
                && !self.automatic_drop_guard(declaration)
                && !self.automatic_serde_dto(declaration)
                && !self.automatic_native_io_adapter(declaration)
                && !self.contract_standard_impl(entry, declaration, policy, visiting)
                && !policy
                    .values
                    .iter()
                    .any(|value| value.key == declaration.key)
            {
                return false;
            }
            if impl_on_proved_boundary {
                return true;
            }
            return self.canonical(declaration, policy, visiting);
        }
        let owned = match entry.kind {
            Kind::Function => {
                self.registered(entry) || self.helper_owner(entry, &mut BTreeSet::new())
            }
            Kind::Struct | Kind::Enum => entry.ecs && self.used(entry),
            Kind::Alias => {
                self.used(entry)
                    && (self.component_alias(entry, policy, &mut visiting.clone())
                        || self.query_alias_owner(entry, policy, &mut visiting.clone())
                        || entry.field_paths.iter().any(|path| {
                            self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                                .is_some_and(|handle| {
                                    matches!(
                                        handle.as_str(),
                                        "Query"
                                            | "ParamSet"
                                            | "With"
                                            | "Without"
                                            | "Changed"
                                            | "Added"
                                            | "Or"
                                            | "Has"
                                            | "Ref"
                                            | "Mut"
                                            | "Res"
                                            | "ResMut"
                                            | "Single"
                                            | "NonSend"
                                            | "NonSendMut"
                                            | "MessageReader"
                                            | "MessageWriter"
                                            | "MessageMutator"
                                            | "RemovedComponents"
                                    )
                                })
                                || self
                                    .resolve(&entry.namespace, path, &mut BTreeSet::new())
                                    .is_some_and(|target| {
                                        target.parameter && !target.local && !target.opaque
                                    })
                        })
                        || entry.fields.iter().any(|field| {
                            matches!(
                                field.as_str(),
                                "Query"
                                    | "ParamSet"
                                    | "With"
                                    | "Without"
                                    | "Changed"
                                    | "Added"
                                    | "Or"
                                    | "Has"
                                    | "Ref"
                                    | "Mut"
                                    | "Res"
                                    | "ResMut"
                                    | "Single"
                                    | "NonSend"
                                    | "NonSendMut"
                                    | "MessageReader"
                                    | "MessageWriter"
                                    | "RemovedComponents"
                            )
                        }))
            }
            _ => false,
        };
        if !owned {
            return false;
        }
        let mut parameters = References {
            parameter_inventory: Some(self),
            parameter_namespace: &entry.namespace,
            valid: true,
            ..Default::default()
        };
        if entry.generic_bindings.is_empty()
            && (matches!(entry.kind, Kind::Function | Kind::Alias) || entry.parameter)
        {
            for field in &entry.field_types {
                parameters.visit_type(field);
            }
        }
        if parameters.invalid_query {
            return false;
        }
        for key in &parameters.outputs {
            let field = &self.entries[key];
            if field.projection
                || field.path == "crates/sdk/vmux_ecs/src/ui_state.rs" && field.name == "UiState"
            {
                return false;
            }
            if policy
                .upstream
                .iter()
                .any(|upstream| upstream.entries.get(&field.key) == Some(&field.fingerprint))
            {
                continue;
            }
            if !self.canonical(field, policy, &mut visiting.clone()) {
                return false;
            }
        }
        for reference in &entry.field_paths {
            let name = reference.rsplit("::").next().unwrap();
            if name == entry.name {
                continue;
            }
            if let Some(bound) = entry.component_bindings.get(reference)
                && self
                    .resolve(&entry.namespace, bound, &mut BTreeSet::new())
                    .is_none()
                && self.external_type(entry, bound)
            {
                continue;
            }
            match self.resolve(&entry.namespace, reference, &mut BTreeSet::new()) {
                Some(field)
                    if parameters.valid
                        && parameters.indexed.contains(&field.key)
                        && !parameters.retained.contains(&field.key) => {}
                Some(field) if field.projection => {
                    return false;
                }
                Some(field)
                    if field.path == "crates/sdk/vmux_ecs/src/ui_state.rs"
                        && field.name == "UiState" =>
                {
                    return false;
                }
                Some(field)
                    if (matches!(entry.kind, Kind::Function | Kind::Alias) || entry.parameter)
                        && field.ecs
                        && self.used(field)
                        && policy.upstream.iter().any(|upstream| {
                            upstream.entries.get(&field.key) == Some(&field.fingerprint)
                        }) => {}
                Some(field)
                    if entry.path.starts_with("patches/")
                        && policy.upstream.iter().any(|upstream| {
                            upstream.entries.get(&field.key) == Some(&field.fingerprint)
                        }) => {}
                Some(field) if !self.canonical(field, policy, &mut visiting.clone()) => {
                    return false;
                }
                Some(_) => {}
                None if self.names.contains_key(name)
                    && !self.standard_result(entry, reference)
                    && !self.external_type(entry, reference) =>
                {
                    return false;
                }
                None => {}
            }
        }
        true
    }

    pub(super) fn indexed_result(&self, entry: &Declaration) -> bool {
        if !matches!(
            entry.key.as_str(),
            "crates/sdk/vmux_job/src/lib.rs||struct:JobResult"
                | "crates/sdk/vmux_ecs/src/jobs.rs||struct:JobResult"
        ) || !entry.production
            || !entry.ecs
            || entry.generic_parameters.len() != 1
            || entry.field_types.len() != 1
        {
            return false;
        }
        let Type::Path(result) = &entry.field_types[0] else {
            return false;
        };
        if result.qself.is_some() || !self.standard_result(entry, &References::path(&result.path)) {
            return false;
        }
        let Some(segment) = result.path.segments.last() else {
            return false;
        };
        let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
            return false;
        };
        if arguments.args.len() != 2 {
            return false;
        }
        let Some(syn::GenericArgument::Type(Type::Path(output))) = arguments.args.first() else {
            return false;
        };
        let Some(syn::GenericArgument::Type(Type::Path(error))) = arguments.args.last() else {
            return false;
        };
        let error_path = References::path(&error.path);
        let native_error = error.qself.is_none()
            && match self
                .external_path(&entry.namespace, &error_path, &mut BTreeSet::new())
                .as_deref()
            {
                Some("std::string::String" | "alloc::string::String") => true,
                None => error_path == "String" && !self.local_binding(&entry.namespace, "String"),
                _ => false,
            };
        if !native_error {
            return false;
        }

        output.qself.is_none()
            && output.path.segments.len() == 2
            && output.path.segments[0].ident == entry.generic_parameters[0]
            && output.path.segments[1].ident == "Output"
    }

    pub(super) fn component_alias(
        &self,
        entry: &Declaration,
        policy: &Policy,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let Some(owner) = self.nominal(entry) else {
            return false;
        };
        owner.key != entry.key
            && (owner.ecs || owner.bundle_derive.is_some() || owner.generated_query.is_some())
            && self.used(owner)
            && self.canonical(owner, policy, visiting)
    }

    pub(super) fn fixture_dom_mount(&self, adapter: &Declaration) -> bool {
        for (dom, component) in &adapter.dom_mounts {
            if !self.fixture_dom_type(&adapter.namespace, dom, &mut BTreeSet::new()) {
                continue;
            }
            let Some(component) =
                self.function_reference(&adapter.namespace, component, &mut BTreeSet::new())
            else {
                continue;
            };
            if component.production || !component.renderer {
                continue;
            }
            if component.rendered.iter().any(|path| {
                self.resolve(&component.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|child| child.production && child.renderer)
            }) {
                return true;
            }
        }
        false
    }

    pub(super) fn automatic_boundary_keys(&self) -> Vec<String> {
        if let Some(keys) = self.automatic_boundary_keys.borrow().as_ref() {
            return keys.clone();
        }
        let mut keys = Vec::new();
        for entry in self.entries.values() {
            if self.automatic_boundary(entry) {
                keys.push(entry.key.clone());
            }
        }
        *self.automatic_boundary_keys.borrow_mut() = Some(keys.clone());
        keys
    }

    pub(super) fn parsed_file(&self, path: &str) -> Option<Rc<syn::File>> {
        let input = self.sources.get(path)?;
        if let Some((cached, file)) = self.parsed.get(path)
            && cached == input
        {
            return Some(Rc::clone(file));
        }
        syn::parse_file(input).ok().map(Rc::new)
    }
}
