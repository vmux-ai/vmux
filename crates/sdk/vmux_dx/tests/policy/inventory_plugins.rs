use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use syn::{Item, Type};

impl Inventory {
    pub(super) fn page_macro_plugin_owner(&self, implementation: &Declaration) -> bool {
        let Some(owner_path) = implementation.owner.as_deref() else {
            return false;
        };
        let Some(owner) = self.resolve(&implementation.namespace, owner_path, &mut BTreeSet::new())
        else {
            return false;
        };
        self.page_macro_struct(owner)
    }

    pub(super) fn system_set_factory(&self, namespace: &str, expression: &str) -> bool {
        let Ok(syn::Expr::Call(call)) = syn::parse_str::<syn::Expr>(expression) else {
            return false;
        };
        let syn::Expr::Path(value) = call.func.as_ref() else {
            return false;
        };
        if value.qself.is_some() || value.path.segments.len() < 2 || !call.args.is_empty() {
            return false;
        }
        let method = value.path.segments.last().unwrap();
        let syn::PathArguments::AngleBracketed(arguments) = &method.arguments else {
            return false;
        };
        if arguments.args.is_empty()
            || !arguments
                .args
                .iter()
                .all(|arg| matches!(arg, syn::GenericArgument::Type(_)))
        {
            return false;
        }
        let mut path = value.path.clone();
        path.segments.pop();
        if path
            .segments
            .iter()
            .any(|segment| !matches!(segment.arguments, syn::PathArguments::None))
        {
            return false;
        }
        let Some(owner) = self.resolve(namespace, &References::path(&path), &mut BTreeSet::new())
        else {
            return false;
        };
        if !owner.production
            || !matches!(owner.kind, Kind::Struct)
            || owner.field_types.is_empty()
            || !owner.generic_parameters.is_empty()
            || !owner.derive_paths.iter().any(|path| {
                self.framework_handle(&owner.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("SystemSet")
            })
        {
            return false;
        }
        for field_ty in &owner.field_types {
            let Type::Path(field) = field_ty else {
                return false;
            };
            if field.qself.is_some()
                || field
                    .path
                    .segments
                    .iter()
                    .any(|segment| !matches!(segment.arguments, syn::PathArguments::None))
                || !matches!(
                    self.external_path(
                        &owner.namespace,
                        &References::path(&field.path),
                        &mut BTreeSet::new()
                    )
                    .as_deref(),
                    Some("std::any::TypeId" | "core::any::TypeId")
                )
            {
                return false;
            }
        }
        let mut matched = 0;
        for implementation in self.implementations(owner) {
            if !implementation.production || implementation.implemented_trait.is_some() {
                continue;
            }
            for body in &implementation.bodies {
                if !body.production || method.ident != body.name {
                    continue;
                }
                let Some((identity, arity)) = &body.identity_constructor else {
                    return false;
                };
                if *arity != arguments.args.len() {
                    return false;
                }
                if !matches!(
                    self.external_path(&implementation.namespace, identity, &mut BTreeSet::new())
                        .as_deref(),
                    Some("std::any::TypeId" | "core::any::TypeId")
                ) {
                    return false;
                }
                matched += 1;
            }
        }
        if matched == 0
            && method.ident == "of"
            && self.typed_system_set_attr(owner)
            && owner.field_types.len() == arguments.args.len()
        {
            return true;
        }
        matched == 1
    }

    pub(super) fn vmux_macro_attr(&self, entry: &Declaration, macro_name: &str) -> bool {
        let expected = format!("crates/sdk/vmux_macro/src/lib.rs||fn:{macro_name}");
        entry.contract_paths.iter().any(|path| {
            self.function_reference(&entry.namespace, path, &mut BTreeSet::new())
                .is_some_and(|attr| {
                    attr.key == expected && attr.reference_paths.contains("proc_macro_attribute")
                })
        })
    }

    pub(super) fn vmux_macro_meta(&self, entry: &Declaration, macro_name: &str) -> Vec<syn::Meta> {
        let expected = format!("crates/sdk/vmux_macro/src/lib.rs||fn:{macro_name}");
        let attrs = match &entry.syntax {
            Some(Item::Struct(item)) => &item.attrs,
            Some(Item::Enum(item)) => &item.attrs,
            _ => return Vec::new(),
        };
        let mut matched = Vec::new();
        for meta in Declarations::metadata(attrs, true) {
            let path = References::path(meta.path());
            if self
                .function_reference(&entry.namespace, &path, &mut BTreeSet::new())
                .is_some_and(|attr| {
                    attr.key == expected && attr.reference_paths.contains("proc_macro_attribute")
                })
            {
                matched.push(meta);
            }
        }
        matched
    }

    pub(super) fn typed_system_set_attr(&self, entry: &Declaration) -> bool {
        for meta in self.vmux_macro_meta(entry, "system_set") {
            let syn::Meta::List(list) = meta else {
                continue;
            };
            if let Ok(ident) = syn::parse2::<syn::Ident>(list.tokens)
                && ident == "typed"
            {
                return true;
            }
        }
        false
    }

    pub(super) fn relation_target_attr(&self, entry: &Declaration) -> Option<String> {
        for meta in self.vmux_macro_meta(entry, "relation") {
            let syn::Meta::List(list) = meta else {
                continue;
            };
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            let Ok(items) = syn::parse::Parser::parse2(parser, list.tokens) else {
                continue;
            };
            for item in items {
                let syn::Meta::NameValue(value) = item else {
                    continue;
                };
                if value.path.is_ident("target")
                    && let syn::Expr::Path(target) = value.value
                {
                    return Some(References::path(&target.path));
                }
            }
        }
        None
    }

    pub(super) fn plugin_macro_spec(
        &self,
        entry: &Declaration,
    ) -> Option<(Vec<String>, bool, Option<PluginConfigure>)> {
        for meta in self.vmux_macro_meta(entry, "plugin") {
            let syn::Meta::List(list) = meta else {
                continue;
            };
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            let Ok(items) = syn::parse::Parser::parse2(parser, list.tokens) else {
                continue;
            };
            let mut requires = Vec::new();
            let mut has_declarative = false;
            let mut configure = None;
            for item in items {
                match item {
                    syn::Meta::List(clause) if clause.path.is_ident("requires") => {
                        let type_parser =
                            syn::punctuated::Punctuated::<Type, syn::Token![,]>::parse_terminated;
                        let Ok(types) = syn::parse::Parser::parse2(type_parser, clause.tokens)
                        else {
                            return None;
                        };
                        for ty in types {
                            let Type::Path(path) = ty else {
                                return None;
                            };
                            let last_has_args = path.path.segments.last().is_some_and(|seg| {
                                !matches!(seg.arguments, syn::PathArguments::None)
                            });
                            let name = References::path(&path.path);
                            if last_has_args {
                                requires.push(format!("{name}::default"));
                            } else {
                                requires.push(name);
                            }
                        }
                        has_declarative = true;
                    }
                    syn::Meta::List(clause)
                        if clause.path.get_ident().is_some_and(|ident| {
                            matches!(
                                ident.to_string().as_str(),
                                "jobs"
                                    | "messages"
                                    | "resources"
                                    | "types"
                                    | "ui_states"
                                    | "ui_events"
                            )
                        }) =>
                    {
                        has_declarative = true;
                    }
                    syn::Meta::Path(path) if path.is_ident("configure") => {
                        configure = Some(PluginConfigure::Method);
                    }
                    syn::Meta::NameValue(value) if value.path.is_ident("configure") => {
                        let syn::Expr::Path(path) = value.value else {
                            return None;
                        };
                        configure = Some(PluginConfigure::Function(References::path(&path.path)));
                    }
                    _ => {}
                }
            }
            return Some((requires, has_declarative, configure));
        }
        None
    }

    pub(super) fn phantom_data(&self, namespace: &str, path: &str) -> bool {
        self.external_path(namespace, path, &mut BTreeSet::new())
            .is_some_and(|path| {
                matches!(
                    path.as_str(),
                    "std::marker::PhantomData" | "core::marker::PhantomData"
                )
            })
    }

    pub(super) fn plugin_markers(&self, owner: &Declaration) -> bool {
        if !owner.has_fields {
            return true;
        }
        if owner.field_types.is_empty() {
            return false;
        }
        for field in &owner.field_types {
            if !self.phantom_marker_type(&owner.namespace, field, &mut BTreeSet::new()) {
                return false;
            }
        }
        true
    }

    pub(super) fn phantom_marker_type(
        &self,
        namespace: &str,
        value: &Type,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let Type::Path(path) = value else {
            return false;
        };
        if path.qself.is_some() {
            return false;
        }
        let name = References::path(&path.path);
        if self.phantom_data(namespace, &name) {
            return true;
        }
        let Some(alias) = self.resolve(namespace, &name, &mut BTreeSet::new()) else {
            return false;
        };
        if !matches!(alias.kind, Kind::Alias)
            || !alias.production
            || alias.field_types.len() != 1
            || !visiting.insert(alias.key.clone())
        {
            return false;
        }
        let arguments = References::arguments(&path.path);
        let Some(bindings) = self.type_bindings(
            namespace,
            &alias.generic_parameters,
            &alias.generic_bindings,
            &arguments,
            &BTreeMap::new(),
        ) else {
            return false;
        };
        let value = Bindings::apply(self, &alias.namespace, &bindings, &alias.field_types[0]);
        self.phantom_marker_type(&alias.namespace, &value, visiting)
    }

    pub(super) fn plugin_const_only_impl(&self, implementation: &Declaration) -> bool {
        if !implementation.production
            || implementation.implemented_trait.is_some()
            || !implementation.bodies.is_empty()
        {
            return false;
        }
        matches!(
            &implementation.syntax,
            Some(Item::Impl(block))
                if !block.items.is_empty()
                    && block.items.iter().all(|item| matches!(item, syn::ImplItem::Const(_)))
        )
    }

    pub(super) fn plugin_default(&self, implementation: &Declaration, owner: &Declaration) -> bool {
        if !implementation.production || !self.plugin_markers(owner) {
            return false;
        }
        let Some(interface) = &implementation.implemented_trait else {
            return false;
        };
        let interface_path =
            self.external_path(&implementation.namespace, interface, &mut BTreeSet::new());
        let standard = match interface_path.as_deref() {
            Some("std::default::Default" | "core::default::Default") => true,
            None if interface == "Default"
                && !self.local_binding(&implementation.namespace, interface) =>
            {
                true
            }
            _ => false,
        };
        if !standard || implementation.bodies.len() != 1 {
            return false;
        }
        let body = &implementation.bodies[0];
        if !body.production || !body.returns_self {
            return false;
        }
        let Some(markers) = &body.default_markers else {
            return false;
        };
        markers.len() == owner.field_types.len()
            && markers
                .iter()
                .all(|path| self.phantom_data(&implementation.namespace, path))
    }

    pub(super) fn plugin_default_path(
        &self,
        namespace: &str,
        path: &str,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let Some(owner) = self.resolve(namespace, path, &mut BTreeSet::new()) else {
            return false;
        };
        let mut methods = 0;
        for implementation in self.implementations(owner) {
            if !implementation.production {
                continue;
            }
            for body in &implementation.bodies {
                if body.production && body.name == "default" {
                    methods += 1;
                }
            }
        }
        if methods == 0
            && self.vmux_macro_attr(owner, "phantom_default")
            && self.plugin_markers(owner)
        {
            return self.framework_child_interfaces(owner, visiting);
        }
        if methods != 1 {
            return false;
        }
        if !self.framework_child_interfaces(owner, visiting) {
            return false;
        }
        let defaults: Vec<_> = self
            .implementations(owner)
            .into_iter()
            .filter(|implementation| self.plugin_default(implementation, owner))
            .collect();
        defaults.len() == 1
    }

    pub(super) fn framework_children(
        &self,
        implementation: &Declaration,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if implementation.plugin_children.is_empty() {
            return false;
        }
        for body in &implementation.bodies {
            let Some(app) = &body.bootstrap_app else {
                return false;
            };
            if self
                .framework_handle(&implementation.namespace, app, &mut BTreeSet::new())
                .as_deref()
                != Some("App")
            {
                return false;
            }
        }
        if !implementation.plugin_arguments.is_empty()
            && !self.instantiated_plugin_defaults(implementation, visiting)
        {
            return false;
        }
        for path in &implementation.plugin_children {
            if !self.framework_child(implementation, path, &mut visiting.clone()) {
                return false;
            }
        }
        true
    }

    pub(super) fn instantiated_plugin_defaults(
        &self,
        implementation: &Declaration,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let custom: Vec<_> = implementation
            .plugin_arguments
            .iter()
            .filter(|(constructor, _)| {
                let resolved =
                    self.resolve(&implementation.namespace, constructor, &mut BTreeSet::new());
                let is_framework = resolved.is_some_and(|owner| {
                    self.framework_default_plugin(owner)
                        || owner.key
                            == "crates/sdk/vmux_ecs/src/page/hosted_ui.rs||struct:HostedUiPlugin"
                });
                let root = resolved
                    .map(|declaration| declaration.namespace.clone())
                    .or_else(|| {
                        self.external_path(
                            &implementation.namespace,
                            constructor,
                            &mut BTreeSet::new(),
                        )
                    });
                let is_bevy_framework = root.is_some_and(|root| {
                    matches!(
                        root.split("::").next(),
                        Some(
                            "bevy"
                                | "bevy_app"
                                | "bevy_ecs"
                                | "bevy_cef"
                                | "bevy_cef_core"
                                | "vmux_cef"
                                | "vmux_cef_core"
                        )
                    )
                });
                !is_framework && !is_bevy_framework
            })
            .collect();
        if custom.is_empty() {
            return true;
        }
        let contexts: Vec<_> = self
            .generic_usage
            .systems
            .keys()
            .filter(|context| context.0 == implementation.key)
            .collect();
        if contexts.is_empty() {
            return false;
        }
        for (constructor, arguments) in custom {
            if !self.plugin_default_path(
                &implementation.namespace,
                constructor,
                &mut visiting.clone(),
            ) {
                return false;
            }
            let Some(owner) =
                self.resolve(&implementation.namespace, constructor, &mut BTreeSet::new())
            else {
                return false;
            };
            for context in &contexts {
                let mut inherited = BTreeMap::new();
                for (name, value) in &context.1 {
                    let Ok(value) = syn::parse_str::<syn::GenericArgument>(value) else {
                        return false;
                    };
                    inherited.insert(name.clone(), value);
                }
                let mut resolved = Vec::new();
                for argument in arguments {
                    let Ok(value) = syn::parse_str::<syn::GenericArgument>(argument) else {
                        return false;
                    };
                    let value =
                        Bindings::argument(self, &implementation.namespace, &inherited, &value);
                    resolved.push(value.to_token_stream().to_string());
                }
                let mut matched = 0;
                for child in self.implementations(owner) {
                    if !self.actual_plugin(child) {
                        continue;
                    }
                    let Some(values) = self.type_bindings(
                        &child.namespace,
                        &child.plugin_parameters,
                        &child.generic_bindings,
                        &resolved,
                        &inherited,
                    ) else {
                        continue;
                    };
                    let expected = Instantiations::context(&child.key, &values);
                    if !self
                        .generic_usage
                        .children
                        .get(*context)
                        .is_some_and(|children| children.contains(&expected))
                    {
                        return false;
                    }
                    matched += 1;
                }
                if matched != 1 {
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn framework_child_interfaces(
        &self,
        child: &Declaration,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !visiting.insert(child.key.clone()) || !child.production {
            return false;
        }
        let mut installed = false;
        for implementation in self.implementations(child) {
            if !implementation.production
                || implementation.plugin_path.as_ref().is_none_or(|path| {
                    self.framework_handle(&implementation.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        != Some("Plugin")
                })
            {
                continue;
            }
            if !implementation.bodies.iter().any(|body| {
                body.production
                    && body.bootstrap_app.as_ref().is_some_and(|app| {
                        self.framework_handle(&implementation.namespace, app, &mut BTreeSet::new())
                            .as_deref()
                            == Some("App")
                    })
            }) {
                return false;
            }
            installed = true;
            for path in &implementation.plugin_children {
                if !self.framework_child(implementation, path, &mut visiting.clone()) {
                    return false;
                }
            }
        }
        if !installed
            && let Some((requires, has_declarative, configure)) = self.plugin_macro_spec(child)
        {
            if !has_declarative && configure.is_none() {
                return false;
            }
            for path in &requires {
                if !self.framework_child(child, path, &mut visiting.clone()) {
                    return false;
                }
            }
            return true;
        }
        installed
    }

    pub(super) fn framework_child(
        &self,
        implementation: &Declaration,
        path: &str,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        let namespace = implementation.namespace.as_str();
        if let Some(child) = self.resolve(namespace, path, &mut BTreeSet::new()) {
            return matches!(child.kind, Kind::Struct)
                && child.production
                && !child.local
                && !child.dynamic
                && self.framework_child_interfaces(child, visiting);
        }
        if let Some((owner_ref, method)) = path.rsplit_once("::") {
            if method == "manifest" && self.page_macro_owner_ref(implementation, owner_ref) {
                return true;
            }
            if let Some(owner) = self.resolve(namespace, owner_ref, &mut BTreeSet::new()) {
                if method == "default"
                    && (self.framework_default_plugin(owner)
                        || matches!(
                            owner.namespace.split("::").next(),
                            Some(
                                "bevy"
                                    | "bevy_app"
                                    | "bevy_ecs"
                                    | "bevy_cef"
                                    | "bevy_cef_core"
                                    | "vmux_cef"
                                    | "vmux_cef_core"
                            )
                        )
                        || self.plugin_default_path(namespace, owner_ref, visiting))
                {
                    return true;
                }
                if matches!(method, "with_post_update_flush" | "state" | "events")
                    && matches!(
                        owner.key.as_str(),
                        "crates/sdk/vmux_ecs/src/ui_state.rs||struct:UiPlugin"
                            | "crates/sdk/vmux_ecs/src/ui_state.rs||struct:UiStatePlugin"
                    )
                {
                    return true;
                }
                if method == "new"
                    && owner.key
                        == "crates/sdk/vmux_ecs/src/page/hosted_ui.rs||struct:HostedUiPlugin"
                {
                    return true;
                }
                if method == "plugin" && self.typed_page(owner) {
                    return true;
                }
            }
        }
        self.external_path(namespace, path, &mut BTreeSet::new())
            .is_some_and(|path| {
                matches!(
                    path.split("::").next(),
                    Some(
                        "bevy"
                            | "bevy_app"
                            | "bevy_ecs"
                            | "bevy_cef"
                            | "bevy_cef_core"
                            | "vmux_cef"
                            | "vmux_cef_core"
                    )
                )
            })
    }

    pub(super) fn fixture_dom_type(
        &self,
        namespace: &str,
        path: &str,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !visiting.insert(format!("dom:{namespace}|{path}"))
            || self
                .resolve(namespace, path, &mut BTreeSet::new())
                .is_some()
        {
            return false;
        }
        if matches!(
            path,
            "dioxus::core::VirtualDom" | "dioxus::prelude::VirtualDom" | "dioxus_core::VirtualDom"
        ) {
            let root = path.split("::").next().unwrap();
            return self.root_binding(namespace, root).as_deref() == Some(root)
                && self.external_root(namespace, root);
        }
        let mut scope = Some(namespace);
        while let Some(namespace) = scope {
            if let Some(imports) = self.imports.get(namespace) {
                if imports.ambiguous.contains(path)
                    || imports.modules.contains(path)
                    || imports.opaque_modules.contains(path)
                {
                    return false;
                }
                if let Some(target) = imports.aliases.get(path) {
                    return self.fixture_dom_type(namespace, target, visiting);
                }
            }
            scope = namespace.rsplit_once("::").map(|(parent, _)| parent);
        }
        false
    }

    pub(super) fn compiler_registration(&self, adapter: &Declaration) -> bool {
        if matches!(adapter.kind, Kind::Macro) {
            let name = adapter.name.replace(' ', "");
            return self
                .external_path(&adapter.namespace, &name, &mut BTreeSet::new())
                .as_deref()
                .is_some_and(|interface| {
                    matches!(
                        interface,
                        "dylint_linting::impl_late_lint"
                            | "dylint_linting::dylint_library"
                            | "rustc_session::declare_lint"
                            | "rustc_session::impl_lint_pass"
                    )
                });
        }
        if matches!(adapter.kind, Kind::Function) && adapter.name == "register_lints" {
            let mut interfaces = BTreeSet::new();
            for path in &adapter.field_paths {
                if let Some(interface) =
                    self.external_path(&adapter.namespace, path, &mut BTreeSet::new())
                {
                    interfaces.insert(interface);
                }
            }
            if !interfaces.contains("rustc_lint::LintStore")
                || !interfaces.contains("rustc_session::Session")
            {
                return false;
            }
            let Some(source) = self.sources.get(&adapter.path) else {
                return false;
            };
            let Ok(file) = syn::parse_file(source) else {
                return false;
            };
            return file.items.iter().any(|item| {
                let Item::Fn(function) = item else {
                    return false;
                };
                function.sig.ident == "register_lints"
                    && function.attrs.iter().any(|attribute| {
                        attribute.path().is_ident("no_mangle")
                            || attribute.path().is_ident("unsafe")
                                && matches!(&attribute.meta, syn::Meta::List(list) if list.tokens.to_string() == "no_mangle")
                    })
            });
        }
        false
    }

    pub(super) fn compiler_boundary(&self, adapter: &Declaration) -> bool {
        if self.compiler_registration(adapter) {
            return true;
        }
        let source = match &adapter.owner {
            Some(owner) => self.resolve(&adapter.namespace, owner, &mut BTreeSet::new()),
            None => Some(adapter),
        };
        let Some(source) = source else {
            return false;
        };
        if !matches!(source.kind, Kind::Struct) || source.dynamic || source.local || source.opaque {
            return false;
        }
        let mut cargo = false;
        let mut temporary = false;
        for field in &source.field_paths {
            if self
                .external_path(&source.namespace, field, &mut BTreeSet::new())
                .as_deref()
                == Some("tempfile::TempDir")
            {
                temporary = true;
            }
        }
        for implementation in self.implementations(source) {
            if let Some((interface, _)) = implementation.name.split_once(" for ") {
                let interface = interface.split('<').next().unwrap().replace(' ', "");
                if matches!(
                    self.external_path(&implementation.namespace, &interface, &mut BTreeSet::new())
                        .as_deref(),
                    Some(
                        "rustc_lint::LateLintPass"
                            | "rustc_hir::intravisit::Visitor"
                            | "syn::visit::Visit"
                    )
                ) {
                    return true;
                }
            }
            if source.production || !temporary {
                continue;
            }
            for reference in &implementation.reference_paths {
                if self
                    .external_path(&implementation.namespace, reference, &mut BTreeSet::new())
                    .as_deref()
                    == Some("std::process::Command::new")
                {
                    cargo = true;
                }
            }
        }
        if source.production || !temporary || !cargo {
            return false;
        }
        self.compiler_harness(source)
    }
}
