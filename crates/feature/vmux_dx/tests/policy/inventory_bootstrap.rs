use super::compiler_inputs::CompilerInputs;
use super::*;
use quote::ToTokens;
use std::collections::BTreeSet;
use syn::{Item, Type};

impl Inventory {
    pub(super) fn compiler_harness(&self, source: &Declaration) -> bool {
        let Some(file) = self.parsed_file(&source.path) else {
            return false;
        };
        CompilerInputs::harness(
            &file,
            &source.name,
            &Workspace::current().0.join(&source.path),
        )
        .is_ok()
    }

    pub(super) fn registered_compiler_owner(&self, entry: &Declaration) -> bool {
        if !self.compiler_boundary(entry) {
            return false;
        }
        let source = match &entry.owner {
            Some(owner) => self.resolve(&entry.namespace, owner, &mut BTreeSet::new()),
            None => Some(entry),
        };
        let Some(source) = source else {
            return false;
        };
        if !source.production {
            return self.compiler_harness(source);
        }
        if !self.implementations(source).iter().any(|implementation| {
            let Some((interface, _)) = implementation.name.split_once(" for ") else {
                return false;
            };
            let interface = interface.split('<').next().unwrap().replace(' ', "");
            self.external_path(&implementation.namespace, &interface, &mut BTreeSet::new())
                .as_deref()
                == Some("rustc_lint::LateLintPass")
        }) {
            return false;
        }
        self.entries.values().any(|registration| {
            matches!(registration.kind, Kind::Function)
                && self.compiler_registration(registration)
                && self.compiler_factory_registration(registration, source)
        })
    }

    pub(super) fn compiler_factory_registration(
        &self,
        registration: &Declaration,
        owner: &Declaration,
    ) -> bool {
        let Some(file) = self.parsed_file(&registration.path) else {
            return false;
        };
        for item in &file.items {
            let Item::Fn(function) = item else {
                continue;
            };
            if function.sig.ident != registration.name
                || Usage::test_only(&function.attrs)
                || Declaration::fingerprint(&function.to_token_stream().to_string())
                    != registration.fingerprint
            {
                continue;
            }
            for input in &function.sig.inputs {
                let syn::FnArg::Typed(input) = input else {
                    continue;
                };
                let syn::Pat::Ident(binding) = input.pat.as_ref() else {
                    continue;
                };
                let Type::Reference(reference) = input.ty.as_ref() else {
                    continue;
                };
                let Type::Path(ty) = reference.elem.as_ref() else {
                    continue;
                };
                if reference.mutability.is_none()
                    || self
                        .external_path(
                            &registration.namespace,
                            &References::path(&ty.path),
                            &mut BTreeSet::new(),
                        )
                        .as_deref()
                        != Some("rustc_lint::LintStore")
                {
                    continue;
                }
                for statement in &function.block.stmts {
                    if matches!(statement, syn::Stmt::Local(local) if matches!(&local.pat, syn::Pat::Ident(name) if name.ident == binding.ident))
                    {
                        return false;
                    }
                    let syn::Stmt::Expr(expression, _) = statement else {
                        continue;
                    };
                    if matches!(expression, syn::Expr::Return(_))
                        || matches!(expression, syn::Expr::Assign(assignment) if matches!(assignment.left.as_ref(), syn::Expr::Path(path) if path.path.is_ident(&binding.ident)))
                    {
                        return false;
                    }
                    let syn::Expr::MethodCall(call) = expression else {
                        return false;
                    };
                    if Usage::test_only(&call.attrs) {
                        continue;
                    }
                    if call.method == "register_late_lint_pass"
                        && matches!(call.receiver.as_ref(), syn::Expr::Path(path) if path.path.is_ident(&binding.ident))
                        && call.args.first().is_some_and(|factory| {
                            self.compiler_factory_value(&registration.namespace, factory, owner)
                        })
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(super) fn compiler_factory_value(
        &self,
        namespace: &str,
        value: &syn::Expr,
        owner: &Declaration,
    ) -> bool {
        match value {
            syn::Expr::Closure(closure) => {
                self.compiler_factory_value(namespace, &closure.body, owner)
            }
            syn::Expr::Paren(value) => self.compiler_factory_value(namespace, &value.expr, owner),
            syn::Expr::Group(value) => self.compiler_factory_value(namespace, &value.expr, owner),
            syn::Expr::Block(block) => {
                if block.block.stmts.len() != 1 {
                    return false;
                }
                let Some(syn::Stmt::Expr(value, None)) = block.block.stmts.first() else {
                    return false;
                };
                self.compiler_factory_value(namespace, value, owner)
            }
            syn::Expr::Call(call) => {
                let syn::Expr::Path(function) = call.func.as_ref() else {
                    return false;
                };
                let path = References::path(&function.path);
                if (path == "Box::new" && !self.local_binding(namespace, "Box")
                    || matches!(
                        self.external_path(namespace, &path, &mut BTreeSet::new())
                            .as_deref(),
                        Some("std::boxed::Box::new" | "alloc::boxed::Box::new")
                    ))
                    && call.args.len() == 1
                {
                    return self.compiler_factory_value(
                        namespace,
                        call.args.first().unwrap(),
                        owner,
                    );
                }
                if let Some((path, "default")) = path.rsplit_once("::")
                    && call.args.is_empty()
                    && owner.derive_paths.contains("Default")
                    && !self.local_binding(namespace, "Default")
                    && !self.implementations(owner).iter().any(|implementation| {
                        implementation
                            .bodies
                            .iter()
                            .any(|body| body.name == "default")
                    })
                {
                    return self
                        .resolve(namespace, path, &mut BTreeSet::new())
                        .is_some_and(|resolved| resolved.key == owner.key);
                }
                false
            }
            syn::Expr::Path(path) => self
                .resolve(
                    namespace,
                    &References::path(&path.path),
                    &mut BTreeSet::new(),
                )
                .is_some_and(|resolved| resolved.key == owner.key),
            syn::Expr::Struct(value) => self
                .resolve(
                    namespace,
                    &References::path(&value.path),
                    &mut BTreeSet::new(),
                )
                .is_some_and(|resolved| resolved.key == owner.key),
            _ => false,
        }
    }

    pub(super) fn typed_page(&self, entry: &Declaration) -> bool {
        if !matches!(entry.kind, Kind::Struct)
            || entry.has_fields
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || entry.page_inputs.is_empty()
            || entry.page_components.is_empty()
            || !entry.page_input_errors.is_empty()
        {
            return false;
        }
        for (attribute, component) in &entry.page_components {
            let Some(attribute) = self
                .function_reference(&entry.namespace, attribute, &mut BTreeSet::new())
                .or_else(|| self.resolve_direct_import_function(&entry.namespace, attribute))
            else {
                return false;
            };
            if attribute.key != "crates/sdk/vmux_macro/src/lib.rs||fn:page"
                || !attribute.reference_paths.contains("proc_macro_attribute")
            {
                return false;
            }
            let Some(component) = self
                .function_reference(&entry.namespace, component, &mut BTreeSet::new())
                .or_else(|| self.resolve_direct_import_function(&entry.namespace, component))
            else {
                return false;
            };
            if entry.production && !component.production
                || !component.contract_paths.iter().any(|path| {
                    self.framework_handle(&component.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        == Some("component")
                })
            {
                return false;
            }
        }
        for (_, input) in &entry.page_inputs {
            let Some(input) = self.resolve(&entry.namespace, input, &mut BTreeSet::new()) else {
                return false;
            };
            if !(input.projection || input.contract || input.ecs && self.used(input)) {
                return false;
            }
            if !self.owner_references(entry, input) {
                return false;
            }
        }
        true
    }

    pub(super) fn framework_bootstrap(&self, entry: &Declaration) -> bool {
        self.framework_bootstrap_from(entry, &mut BTreeSet::new())
    }

    pub(super) fn fixture_bootstrap(&self, entry: &Declaration) -> bool {
        if entry.production || entry.local || entry.dynamic || entry.opaque || entry.projection {
            return false;
        }
        let owner =
            match entry.kind {
                Kind::Struct => entry,
                Kind::Impl => {
                    let Some(owner) = entry.owner.as_ref().and_then(|path| {
                        self.resolve(&entry.namespace, path, &mut BTreeSet::new())
                    }) else {
                        return false;
                    };
                    owner
                }
                _ => return false,
            };
        if owner.production || !matches!(owner.kind, Kind::Struct) || !self.plugin_markers(owner) {
            return false;
        }
        for implementation in self.implementations(owner) {
            if implementation.production
                || matches!(entry.kind, Kind::Impl) && implementation.key != entry.key
                || implementation
                    .plugin_path
                    .as_deref()
                    .and_then(|path| {
                        self.framework_handle(&implementation.namespace, path, &mut BTreeSet::new())
                    })
                    .as_deref()
                    != Some("Plugin")
                || implementation.bodies.is_empty()
                || implementation.bodies.iter().any(|body| {
                    body.name != "build"
                        || !self.bootstrap_arguments(
                            implementation,
                            body,
                            &BTreeSet::from([owner.key.clone()]),
                        )
                })
                || implementation.registered_systems.is_empty()
            {
                continue;
            }
            if implementation
                .registered_systems
                .iter()
                .all(|(app, callback)| {
                    self.framework_handle(&implementation.namespace, app, &mut BTreeSet::new())
                        .as_deref()
                        == Some("App")
                        && self
                            .function_reference(
                                &implementation.namespace,
                                callback,
                                &mut BTreeSet::new(),
                            )
                            .is_some_and(|function| {
                                !function.production
                                    && function.private
                                    && self.fixture_registered_keys.contains(&function.key)
                            })
                })
            {
                return true;
            }
        }
        false
    }

    pub(super) fn framework_bootstrap_from(
        &self,
        entry: &Declaration,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !visiting.insert(entry.key.clone()) {
            return false;
        }
        if entry.local || entry.dynamic || entry.opaque || entry.projection {
            return false;
        }
        let owner =
            match entry.kind {
                Kind::Struct => entry,
                Kind::Impl => {
                    let Some(owner) = entry.owner.as_ref().and_then(|owner| {
                        self.resolve(&entry.namespace, owner, &mut BTreeSet::new())
                    }) else {
                        return false;
                    };
                    owner
                }
                _ => return false,
            };
        if !matches!(owner.kind, Kind::Struct)
            || !self.plugin_markers(owner)
            || !owner.production
            || owner.local
            || owner.dynamic
            || owner.opaque
            || owner.projection
        {
            return false;
        }
        if matches!(entry.kind, Kind::Impl) && self.plugin_default(entry, owner) {
            return self.framework_child_interfaces(owner, visiting);
        }
        if matches!(entry.kind, Kind::Impl) && self.plugin_const_only_impl(entry) {
            return self.framework_bootstrap_from(owner, visiting);
        }
        if let Some((requires, has_declarative, has_configure)) = self.plugin_macro_spec(owner) {
            let children_ok = requires
                .iter()
                .all(|path| self.framework_child(owner, path, &mut visiting.clone()));
            if children_ok {
                if matches!(entry.kind, Kind::Struct) && has_declarative && !has_configure {
                    return true;
                }
                if has_configure {
                    for implementation in self.implementations(owner) {
                        if matches!(entry.kind, Kind::Impl) && implementation.key != entry.key {
                            continue;
                        }
                        if implementation.implemented_trait.is_some()
                            || !implementation.production
                            || implementation.bodies.is_empty()
                            || !implementation
                                .bodies
                                .iter()
                                .any(|body| body.production && body.name == "configure")
                            || implementation.bodies.iter().any(|body| {
                                !body.production
                                    || !self.bootstrap_arguments(implementation, body, visiting)
                            })
                        {
                            continue;
                        }
                        if implementation.registered_systems.is_empty() {
                            if has_declarative
                                || self.framework_children(implementation, visiting)
                                || implementation.bodies.iter().any(|body| {
                                    body.name == "configure"
                                        && body.has_message_registration
                                        && body.bootstrap_app.as_deref().is_some_and(|app| {
                                            self.framework_handle(
                                                &implementation.namespace,
                                                app,
                                                &mut BTreeSet::new(),
                                            )
                                            .as_deref()
                                                == Some("App")
                                        })
                                })
                            {
                                return true;
                            }
                            continue;
                        }
                        let registered =
                            implementation
                                .registered_systems
                                .iter()
                                .all(|(app, callback)| {
                                    self.framework_handle(
                                        &implementation.namespace,
                                        app,
                                        &mut BTreeSet::new(),
                                    )
                                    .as_deref()
                                        == Some("App")
                                        && self
                                            .function_reference(
                                                &implementation.namespace,
                                                callback,
                                                &mut BTreeSet::new(),
                                            )
                                            .is_some_and(|function| {
                                                function.production
                                                    && function.private
                                                    && self.registered_keys.contains(&function.key)
                                            })
                                });
                        if registered {
                            return true;
                        }
                    }
                }
            }
        }
        for implementation in self.implementations(owner) {
            if matches!(entry.kind, Kind::Impl) && implementation.key != entry.key {
                continue;
            }
            let interface = implementation.plugin_path.as_ref().and_then(|path| {
                self.framework_handle(&implementation.namespace, path, &mut BTreeSet::new())
            });
            if !implementation.plugin
                || !implementation.production
                || interface.as_deref() != Some("Plugin")
            {
                continue;
            }
            if implementation.bodies.is_empty()
                || !implementation
                    .bodies
                    .iter()
                    .any(|body| body.production && body.name == "build")
                || implementation.bodies.iter().any(|body| {
                    !body.production
                        || (!body.is_unique_bool
                            && !self.bootstrap_arguments(implementation, body, visiting))
                })
            {
                continue;
            }
            if implementation.registered_systems.is_empty() {
                if self.framework_children(implementation, visiting) {
                    return true;
                }
                let has_contract_registration = implementation.bodies.iter().any(|body| {
                    body.name == "build"
                        && body.has_message_registration
                        && body.bootstrap_app.as_deref().is_some_and(|app| {
                            self.framework_handle(
                                &implementation.namespace,
                                app,
                                &mut BTreeSet::new(),
                            )
                            .as_deref()
                                == Some("App")
                        })
                });
                if has_contract_registration {
                    return true;
                }
                continue;
            }
            let registered = implementation
                .registered_systems
                .iter()
                .all(|(app, callback)| {
                    if self
                        .framework_handle(&implementation.namespace, app, &mut BTreeSet::new())
                        .as_deref()
                        != Some("App")
                    {
                        return false;
                    }
                    if matches!(
                        self.framework_handle(
                            &implementation.namespace,
                            callback,
                            &mut BTreeSet::new(),
                        )
                        .as_deref(),
                        Some(
                            "ApplyDeferred"
                                | "save_on"
                                | "load_on"
                                | "save_on_default_event"
                                | "load_on_default_event"
                        )
                    ) {
                        return true;
                    }
                    if let Some(function) = self.function_reference(
                        &implementation.namespace,
                        callback,
                        &mut BTreeSet::new(),
                    ) {
                        return function.production
                            && function.private
                            && self.registered_keys.contains(&function.key);
                    }
                    if !callback.contains("::")
                        && let Some(keys) = self
                            .functions
                            .get(&format!("{}::{callback}", implementation.namespace))
                        && keys.len() > 1
                    {
                        return keys.iter().all(|key| {
                            self.entries.get(key).is_some_and(|function| {
                                function.production
                                    && function.private
                                    && self.registered_keys.contains(&function.key)
                            })
                        });
                    }
                    false
                });
            if registered {
                return true;
            }
        }
        false
    }

    pub(super) fn bootstrap_arguments(
        &self,
        implementation: &Declaration,
        body: &BodyShape,
        visiting: &BTreeSet<String>,
    ) -> bool {
        let Some(defaults) = &body.bootstrap_defaults else {
            return false;
        };
        let Some(factories) = &body.bootstrap_factories else {
            return false;
        };
        for path in defaults {
            let root = self
                .resolve(&implementation.namespace, path, &mut BTreeSet::new())
                .map(|declaration| declaration.namespace.clone())
                .or_else(|| {
                    self.external_path(&implementation.namespace, path, &mut BTreeSet::new())
                });
            if root.is_some_and(|root| {
                matches!(
                    root.split("::").next(),
                    Some(
                        "bevy"
                            | "bevy_app"
                            | "bevy_asset"
                            | "bevy_ecs"
                            | "bevy_tasks"
                            | "bevy_time"
                            | "bevy_window"
                            | "bevy_cef"
                            | "bevy_cef_core"
                            | "vmux_cef"
                            | "vmux_cef_core"
                    )
                )
            }) {
                continue;
            }
            if self
                .resolve(&implementation.namespace, path, &mut BTreeSet::new())
                .is_some_and(|target| {
                    self.framework_default_plugin(target)
                        || self.automatic_native_io_adapter(target)
                        || self.automatic_adapter_helper(target)
                })
            {
                continue;
            }
            if !self.plugin_default_path(&implementation.namespace, path, &mut visiting.clone()) {
                return false;
            }
        }
        for factory in factories {
            if !self.system_set_factory(&implementation.namespace, factory)
                && !self.plugin_factory(implementation, factory)
            {
                return false;
            }
        }
        true
    }

    pub(super) fn framework_default_plugin(&self, target: &Declaration) -> bool {
        matches!(
            target.key.as_str(),
            "crates/sdk/vmux_ecs/src/ui_state.rs||struct:UiPlugin"
                | "crates/sdk/vmux_ecs/src/ui_state.rs||struct:UiStatePlugin"
                | "crates/sdk/vmux_feature/src/manifest.rs||struct:FeaturePlugin"
                | "crates/sdk/vmux_store/src/schema.rs||struct:SchemaPlugin"
                | "crates/sdk/vmux_ecs/src/store.rs||struct:SchemaPlugin"
                | "crates/sdk/vmux_ecs/src/identity.rs||struct:IdentityIndexPlugin"
                | "crates/sdk/vmux_job/src/lib.rs||struct:JobPlugin"
                | "crates/sdk/vmux_ecs/src/jobs.rs||struct:JobPlugin"
                | "crates/sdk/vmux_ecs/src/operation.rs||struct:OperationPlugin"
                | "crates/sdk/vmux_runner/src/lib.rs||struct:HeadlessRunnerPlugin"
                | "crates/sdk/vmux_runner/src/winit.rs||struct:WinitWakePlugin"
                | "crates/sdk/vmux_task/src/tokio_task.rs||struct:TokioRuntimePlugin"
                | "crates/product/vmux_app/src/plugin.rs||struct:VmuxEcsPlugin"
                | "crates/sdk/vmux_ecs/src/ui.rs||struct:UiIpcEventPlugin"
                | "patches/bevy_cef-0.5.2/src/common/ipc/ui_event.rs||struct:UiEventPlugin"
        )
    }

    pub(super) fn plugin_factory(&self, implementation: &Declaration, expression: &str) -> bool {
        let Ok(expr) = syn::parse_str::<syn::Expr>(expression) else {
            return false;
        };
        self.plugin_factory_expr(implementation, &expr)
    }

    pub(super) fn plugin_factory_expr(
        &self,
        implementation: &Declaration,
        expr: &syn::Expr,
    ) -> bool {
        match expr {
            syn::Expr::Call(call) => self.plugin_factory_call(implementation, call),
            syn::Expr::MethodCall(call) => self.plugin_factory_method(implementation, call),
            _ => false,
        }
    }

    pub(super) fn plugin_factory_call(
        &self,
        implementation: &Declaration,
        call: &syn::ExprCall,
    ) -> bool {
        let syn::Expr::Path(value) = call.func.as_ref() else {
            return false;
        };
        if value.qself.is_some() || value.path.segments.len() < 2 {
            return false;
        }
        let method = value.path.segments.last().unwrap().ident.to_string();
        let mut owner_path = value.path.clone();
        owner_path.segments.pop();
        let owner_ref = References::path(&owner_path);
        if call.args.is_empty() && matches!(method.as_str(), "manifest" | "url") {
            return self.page_macro_owner_ref(implementation, &owner_ref);
        }
        if call.args.len() == 1 {
            if method == "new"
                && self
                    .framework_handle(&implementation.namespace, &owner_ref, &mut BTreeSet::new())
                    .as_deref()
                    == Some("Schedule")
                && matches!(&call.args[0], syn::Expr::Path(_))
            {
                return true;
            }
            let full = References::path(&value.path);
            let external =
                self.external_path(&implementation.namespace, &full, &mut BTreeSet::new());
            if matches!(
                external.as_deref(),
                Some(
                    "std::time::Duration::from_secs"
                        | "std::time::Duration::from_millis"
                        | "std::time::Duration::from_micros"
                        | "std::time::Duration::from_nanos"
                        | "core::time::Duration::from_secs"
                        | "core::time::Duration::from_millis"
                        | "core::time::Duration::from_micros"
                        | "core::time::Duration::from_nanos"
                )
            ) && matches!(
                &call.args[0],
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Int(_),
                    ..
                })
            ) {
                return true;
            }
            if matches!(
                external.as_deref(),
                Some(
                    "bevy_tasks::IoTaskPool::get_or_init" | "bevy::tasks::IoTaskPool::get_or_init"
                )
            ) {
                return true;
            }
            if matches!(
                external.as_deref(),
                Some(
                    "bevy::time::common_conditions::on_timer"
                        | "bevy_time::common_conditions::on_timer"
                )
            ) && self.plugin_factory_expr(implementation, &call.args[0])
            {
                return true;
            }
        }
        let Some(owner) = self
            .resolve(&implementation.namespace, &owner_ref, &mut BTreeSet::new())
            .or_else(|| self.resolve_direct_import_symbol(&implementation.namespace, &owner_ref))
        else {
            return false;
        };
        if call.args.is_empty()
            && matches!(
                method.as_str(),
                "with_post_update_flush" | "state" | "events"
            )
            && matches!(
                owner.key.as_str(),
                "crates/sdk/vmux_ecs/src/ui_state.rs||struct:UiPlugin"
                    | "crates/sdk/vmux_ecs/src/ui_state.rs||struct:UiStatePlugin"
            )
        {
            return true;
        }
        if call.args.is_empty()
            && matches!(method.as_str(), "plugin" | "page")
            && self.typed_page(owner)
        {
            return true;
        }
        if call.args.len() == 1
            && matches!(method.as_str(), "scheme" | "page")
            && owner.key == "crates/sdk/vmux_ecs/src/host_spawn.rs||struct:HostSpawnRoute"
            && matches!(
                &call.args[0],
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(_),
                    ..
                })
            )
        {
            return true;
        }
        if call.args.len() == 1
            && method == "new"
            && owner.key == "crates/sdk/vmux_ecs/src/search.rs||struct:SearchPlugin"
            && matches!(&call.args[0], syn::Expr::Path(_))
        {
            return true;
        }
        if call.args.len() == 1
            && method == "new"
            && owner.key
                == "crates/feature/vmux_layout/src/host/hosted_page.rs||struct:HostedUiPlugin"
            && self.is_manifest_call(implementation, &call.args[0])
        {
            return true;
        }
        if call.args.len() == 2
            && matches!(method.as_str(), "page" | "subtree")
            && owner.key == "crates/sdk/vmux_ecs/src/page.rs||struct:HostedPage"
            && (matches!(
                &call.args[1],
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(_),
                    ..
                })
            ) || matches!(
                &call.args[1],
                syn::Expr::Field(field)
                    if matches!(field.member, syn::Member::Named(ref id) if id == "title")
                        && (self.is_manifest_call(implementation, &field.base)
                            || self.plugin_factory_expr(implementation, &field.base))
            ))
            && (matches!(
                &call.args[0],
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(_),
                    ..
                }) | syn::Expr::Path(_)
            ) || self.is_url_call(implementation, &call.args[0]))
        {
            return true;
        }
        false
    }

    pub(super) fn is_page_plugin_chain(
        &self,
        implementation: &Declaration,
        expr: &syn::Expr,
    ) -> bool {
        let syn::Expr::MethodCall(call) = expr else {
            return false;
        };
        let method = call.method.to_string();
        if method == "plugin" && call.args.is_empty() {
            return self.is_manifest_call(implementation, &call.receiver);
        }
        if matches!(method.as_str(), "hosted" | "route" | "alias") && call.args.len() == 1 {
            return self.is_page_plugin_chain(implementation, &call.receiver)
                && self.plugin_factory_expr(implementation, &call.args[0]);
        }
        false
    }

    pub(super) fn plugin_factory_method(
        &self,
        implementation: &Declaration,
        call: &syn::ExprMethodCall,
    ) -> bool {
        let method = call.method.to_string();
        if method == "plugin" && call.args.is_empty() {
            return self.is_manifest_call(implementation, &call.receiver);
        }
        if matches!(method.as_str(), "hosted" | "route" | "alias") && call.args.len() == 1 {
            return self.is_page_plugin_chain(implementation, &call.receiver)
                && self.plugin_factory_expr(implementation, &call.args[0]);
        }
        if method == "build" && call.args.is_empty() {
            return self.is_vmux_plugin_builder(implementation, &call.receiver);
        }
        false
    }

    pub(super) fn is_vmux_plugin_builder(
        &self,
        implementation: &Declaration,
        mut expr: &syn::Expr,
    ) -> bool {
        loop {
            match expr {
                syn::Expr::MethodCall(call) => {
                    let valid_args = call.args.is_empty()
                        || (call.args.len() == 1
                            && matches!(
                                &call.args[0],
                                syn::Expr::Lit(syn::ExprLit {
                                    lit: syn::Lit::Bool(_),
                                    ..
                                })
                            ));
                    if !valid_args {
                        return false;
                    }
                    expr = &call.receiver;
                }
                syn::Expr::Call(call) => {
                    let syn::Expr::Path(value) = call.func.as_ref() else {
                        return false;
                    };
                    if value.qself.is_some()
                        || !call.args.is_empty()
                        || value.path.segments.len() < 2
                        || value.path.segments.last().unwrap().ident != "builder"
                    {
                        return false;
                    }
                    let mut owner_path = value.path.clone();
                    owner_path.segments.pop();
                    return self
                        .resolve(
                            &implementation.namespace,
                            &References::path(&owner_path),
                            &mut BTreeSet::new(),
                        )
                        .is_some_and(|owner| {
                            owner.key == "crates/product/vmux_app/src/plugin.rs||enum:VmuxPlugin"
                        });
                }
                _ => return false,
            }
        }
    }

    pub(super) fn is_manifest_call(&self, implementation: &Declaration, expr: &syn::Expr) -> bool {
        let syn::Expr::Call(call) = expr else {
            return false;
        };
        let syn::Expr::Path(value) = call.func.as_ref() else {
            return false;
        };
        if value.qself.is_some()
            || !call.args.is_empty()
            || value.path.segments.len() < 2
            || value.path.segments.last().unwrap().ident != "manifest"
        {
            return false;
        }
        let mut owner_path = value.path.clone();
        owner_path.segments.pop();
        self.page_macro_owner_ref(implementation, &References::path(&owner_path))
    }

    pub(super) fn is_url_call(&self, implementation: &Declaration, expr: &syn::Expr) -> bool {
        let syn::Expr::Call(call) = expr else {
            return false;
        };
        let syn::Expr::Path(value) = call.func.as_ref() else {
            return false;
        };
        if value.qself.is_some()
            || !call.args.is_empty()
            || value.path.segments.len() < 2
            || value.path.segments.last().unwrap().ident != "url"
        {
            return false;
        }
        let mut owner_path = value.path.clone();
        owner_path.segments.pop();
        self.page_macro_owner_ref(implementation, &References::path(&owner_path))
    }

    pub(super) fn page_macro_owner_ref(
        &self,
        implementation: &Declaration,
        owner_ref: &str,
    ) -> bool {
        if owner_ref == "Self" {
            return self.page_macro_plugin_owner(implementation);
        }
        self.resolve(&implementation.namespace, owner_ref, &mut BTreeSet::new())
            .is_some_and(|owner| self.page_macro_struct(owner))
    }

    pub(super) fn page_macro_struct(&self, owner: &Declaration) -> bool {
        owner.production
            && matches!(owner.kind, Kind::Struct)
            && !owner.has_fields
            && !owner.local
            && !owner.dynamic
            && !owner.opaque
            && !owner.projection
            && owner.contract_paths.iter().any(|path| {
                self.function_reference(&owner.namespace, path, &mut BTreeSet::new())
                    .or_else(|| self.resolve_direct_import_function(&owner.namespace, path))
                    .is_some_and(|attr| {
                        attr.key == "crates/sdk/vmux_macro/src/lib.rs||fn:page"
                            && attr.reference_paths.contains("proc_macro_attribute")
                    })
            })
    }
}
