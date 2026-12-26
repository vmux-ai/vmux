use super::*;
use std::collections::BTreeSet;
use syn::Type;

impl Inventory {
    pub(super) fn automatic_renderer(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_renderer_graph();
        let graph = self.renderer_graph.borrow();
        graph.as_ref().is_some_and(|(renderers, helpers)| {
            renderers.contains(&entry.key) || helpers.contains(&entry.key)
        })
    }

    pub(super) fn ensure_renderer_graph(&self) {
        if self.renderer_graph.borrow().is_some() {
            return;
        }
        let mut props_structs = BTreeSet::new();
        for entry in self.entries.values() {
            if !entry.production || entry.ecs || entry.local || entry.dynamic || entry.opaque {
                continue;
            }
            if matches!(entry.kind, Kind::Function)
                && entry.contract_paths.iter().any(|path| {
                    self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        == Some("server")
                })
                && !self.renderer_has_forbidden_access(entry)
            {
                props_structs.insert(entry.key.clone());
                continue;
            }
            if matches!(entry.kind, Kind::Macro)
                && entry.name == "include"
                && entry.path.starts_with("website/")
            {
                props_structs.insert(entry.key.clone());
                continue;
            }
            if matches!(entry.kind, Kind::Struct)
                && entry.derive_paths.iter().any(|path| {
                    self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        == Some("Props")
                })
                && !self.renderer_has_forbidden_access(entry)
                && !self.renderer_helper_forbidden_field(entry)
                && self.renderer_impls_clean(entry)
            {
                props_structs.insert(entry.key.clone());
            }
        }
        let mut renderers = self.collect_renderer_roots();
        renderers.extend(props_structs);
        let mut helpers = self.collect_renderer_helpers(&renderers);
        let mut contract_names = BTreeSet::new();
        for entry in self.entries.values() {
            if entry.production && entry.contract {
                contract_names.insert(entry.name.clone());
            }
        }
        let mut contract_impls = BTreeSet::new();
        if !contract_names.is_empty() {
            loop {
                let before = contract_names.len();
                for imports in self.imports.values() {
                    for (alias, target) in &imports.aliases {
                        if contract_names.contains(target.rsplit("::").next().unwrap_or(target)) {
                            contract_names.insert(alias.clone());
                        }
                    }
                }
                if contract_names.len() == before {
                    break;
                }
            }
            for key in renderers.iter().chain(helpers.iter()) {
                let source = &self.entries[key];
                for path in source
                    .field_paths
                    .iter()
                    .chain(source.reference_paths.iter())
                {
                    if !path
                        .split("::")
                        .any(|segment| contract_names.contains(segment))
                    {
                        continue;
                    }
                    let Some(target) = self.resolve_path_or_prefix(&source.namespace, path) else {
                        continue;
                    };
                    if target.contract {
                        for implementation in self.implementations(target) {
                            if implementation.production
                                && implementation.implemented_trait.is_none()
                                && !implementation.local
                                && !implementation.dynamic
                                && !implementation.opaque
                                && !self.renderer_has_forbidden_access(implementation)
                            {
                                contract_impls.insert(implementation.key.clone());
                            }
                        }
                    }
                }
            }
        }
        helpers.extend(contract_impls);
        let mut included_scripts = BTreeSet::new();
        for key in renderers.iter().chain(helpers.iter()) {
            let entry = &self.entries[key];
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
                    if let Some(script_key) = self.resolve_included_script(&source.path, included) {
                        included_scripts.insert(script_key);
                    }
                }
            }
        }
        helpers.extend(included_scripts);
        *self.renderer_graph.borrow_mut() = Some((renderers, helpers));
    }

    pub(super) fn real_dioxus_component(&self, entry: &Declaration) -> bool {
        entry.production
            && matches!(entry.kind, Kind::Function)
            && entry.renderer
            && !entry.local
            && !entry.dynamic
            && !entry.opaque
            && !entry.ecs
            && !entry.projection
            && !self.registered_keys.contains(&entry.key)
            && entry.contract_paths.iter().any(|path| {
                self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("component")
            })
            && !self.renderer_has_forbidden_access(entry)
    }

    pub(super) fn has_bevy_runtime_access(&self, entry: &Declaration) -> bool {
        for path in entry.field_paths.iter().chain(entry.reference_paths.iter()) {
            if self
                .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                .is_some_and(|handle| {
                    matches!(
                        handle.as_str(),
                        "App"
                            | "Plugin"
                            | "World"
                            | "EntityWorldMut"
                            | "Commands"
                            | "EntityCommands"
                            | "Query"
                            | "Single"
                            | "Populated"
                            | "If"
                            | "Res"
                            | "ResMut"
                            | "NonSend"
                            | "NonSendMut"
                            | "ParamSet"
                            | "SystemParam"
                            | "SystemState"
                            | "MessageReader"
                            | "PopulatedMessageReader"
                            | "MessageWriter"
                            | "MessageMutator"
                            | "On"
                    )
                })
            {
                return true;
            }
        }
        false
    }

    pub(super) fn renderer_has_forbidden_access(&self, entry: &Declaration) -> bool {
        if self.has_bevy_runtime_access(entry) {
            return true;
        }
        for path in entry.field_paths.iter().chain(entry.reference_paths.iter()) {
            if self
                .external_path(&entry.namespace, path, &mut BTreeSet::new())
                .is_some_and(|target| {
                    target.starts_with("std::fs::")
                        || target.starts_with("std::process::")
                        || target.starts_with("tokio::fs::")
                        || target.starts_with("tokio::process::")
                        || target.starts_with("rusqlite::")
                        || target.starts_with("reqwest::")
                        || target.starts_with("ignore::")
                })
            {
                return true;
            }
        }
        false
    }

    pub(super) fn type_has_forbidden_renderer_container(
        ty: &Type,
        inside_signal: bool,
        inside_rc: bool,
    ) -> bool {
        match ty {
            Type::Path(path) if path.qself.is_none() => {
                let Some(segment) = path.path.segments.last() else {
                    return false;
                };
                let name = segment.ident.to_string();
                let is_signal = matches!(name.as_str(), "Signal" | "Memo" | "ReadSignal");
                let is_rc = name == "Rc";
                let is_refcell = name == "RefCell";
                if !inside_signal
                    && !inside_rc
                    && matches!(
                        name.as_str(),
                        "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet"
                    )
                {
                    return true;
                }
                if is_refcell && !inside_rc {
                    return true;
                }
                if matches!(
                    name.as_str(),
                    "Mutex"
                        | "RwLock"
                        | "OnceLock"
                        | "LazyLock"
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
                ) {
                    return true;
                }
                if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
                    for arg in &arguments.args {
                        if let syn::GenericArgument::Type(inner) = arg
                            && Self::type_has_forbidden_renderer_container(
                                inner,
                                inside_signal || is_signal,
                                inside_rc || is_rc,
                            )
                        {
                            return true;
                        }
                    }
                }
                false
            }
            Type::Reference(r) => {
                Self::type_has_forbidden_renderer_container(&r.elem, inside_signal, inside_rc)
            }
            Type::Paren(p) => {
                Self::type_has_forbidden_renderer_container(&p.elem, inside_signal, inside_rc)
            }
            Type::Group(g) => {
                Self::type_has_forbidden_renderer_container(&g.elem, inside_signal, inside_rc)
            }
            Type::Tuple(t) => t
                .elems
                .iter()
                .any(|e| Self::type_has_forbidden_renderer_container(e, inside_signal, inside_rc)),
            Type::Slice(s) => {
                Self::type_has_forbidden_renderer_container(&s.elem, inside_signal, inside_rc)
            }
            Type::Array(a) => {
                Self::type_has_forbidden_renderer_container(&a.elem, inside_signal, inside_rc)
            }
            _ => false,
        }
    }

    pub(super) fn collect_hook_wrapped_type_paths(
        ty: &Type,
        inside_hook: bool,
        out: &mut BTreeSet<String>,
    ) {
        match ty {
            Type::Path(path) if path.qself.is_none() => {
                let Some(segment) = path.path.segments.last() else {
                    return;
                };
                let name = segment.ident.to_string();
                let is_hook = matches!(name.as_str(), "Signal" | "Memo" | "ReadSignal" | "Rc");
                if inside_hook
                    && !is_hook
                    && !matches!(
                        name.as_str(),
                        "RefCell"
                            | "Cell"
                            | "Option"
                            | "Vec"
                            | "HashMap"
                            | "BTreeMap"
                            | "HashSet"
                            | "BTreeSet"
                    )
                {
                    out.insert(References::path(&path.path));
                }
                if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
                    for arg in &arguments.args {
                        if let syn::GenericArgument::Type(inner) = arg {
                            Self::collect_hook_wrapped_type_paths(
                                inner,
                                inside_hook || is_hook,
                                out,
                            );
                        }
                    }
                }
            }
            Type::Reference(r) => Self::collect_hook_wrapped_type_paths(&r.elem, inside_hook, out),
            Type::Paren(p) => Self::collect_hook_wrapped_type_paths(&p.elem, inside_hook, out),
            Type::Group(g) => Self::collect_hook_wrapped_type_paths(&g.elem, inside_hook, out),
            Type::Tuple(t) => {
                for e in &t.elems {
                    Self::collect_hook_wrapped_type_paths(e, inside_hook, out);
                }
            }
            Type::Slice(s) => Self::collect_hook_wrapped_type_paths(&s.elem, inside_hook, out),
            Type::Array(a) => Self::collect_hook_wrapped_type_paths(&a.elem, inside_hook, out),
            _ => {}
        }
    }

    pub(super) fn collect_hook_wrapped_structs(
        &self,
        renderer_crates: &BTreeSet<&str>,
    ) -> BTreeSet<String> {
        let mut wrapped = BTreeSet::new();
        let mut queue = Vec::new();
        for entry in self.entries.values() {
            if !entry.production
                || !matches!(entry.kind, Kind::Struct)
                || entry.ecs
                || entry.local
                || entry.dynamic
                || entry.opaque
                || !entry
                    .namespace
                    .split("::")
                    .next()
                    .is_some_and(|krate| renderer_crates.contains(krate))
                || !entry.field_paths.iter().any(|p| {
                    matches!(
                        p.rsplit("::").next().unwrap_or(p),
                        "Signal" | "Memo" | "ReadSignal" | "Rc"
                    )
                })
            {
                continue;
            }
            let mut paths = BTreeSet::new();
            for ty in &entry.field_types {
                Self::collect_hook_wrapped_type_paths(ty, false, &mut paths);
            }
            for path in paths {
                if let Some(target) = self
                    .resolve(&entry.namespace, &path, &mut BTreeSet::new())
                    .or_else(|| self.resolve_direct_import_symbol(&entry.namespace, &path))
                    && target.production
                    && matches!(target.kind, Kind::Struct)
                    && !target.ecs
                    && wrapped.insert(target.key.clone())
                {
                    queue.push(target.key.clone());
                }
            }
        }
        while let Some(key) = queue.pop() {
            let entry = &self.entries[&key];
            for path in &entry.field_paths {
                if let Some(target) = self
                    .resolve(&entry.namespace, path, &mut BTreeSet::new())
                    .or_else(|| self.resolve_direct_import_symbol(&entry.namespace, path))
                    && target.production
                    && matches!(target.kind, Kind::Struct)
                    && !target.ecs
                    && wrapped.insert(target.key.clone())
                {
                    queue.push(target.key.clone());
                }
            }
        }
        wrapped
    }

    pub(super) fn renderer_helper_forbidden_field(&self, entry: &Declaration) -> bool {
        self.renderer_helper_forbidden_field_with(entry, false)
    }

    pub(super) fn renderer_helper_forbidden_field_with(
        &self,
        entry: &Declaration,
        allow_maps: bool,
    ) -> bool {
        if entry
            .field_types
            .iter()
            .any(|ty| Self::type_has_forbidden_renderer_container(ty, allow_maps, allow_maps))
        {
            return true;
        }
        for path in &entry.field_paths {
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

    pub(super) fn renderer_helper_candidate_with(
        &self,
        entry: &Declaration,
        allow_maps: bool,
    ) -> bool {
        if !entry.production
            || entry.ecs
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || entry.bundle_derive.is_some()
            || entry.query_derive.is_some()
            || self.renderer_has_forbidden_access(entry)
        {
            return false;
        }
        match entry.kind {
            Kind::Const | Kind::Function => true,
            Kind::Enum => {
                entry
                    .enum_shape
                    .as_ref()
                    .is_some_and(|shape| shape.payloads == 0 && !shape.component && !shape.signal)
                    && !self.enum_job(entry)
                    && self.renderer_impls_clean(entry)
            }
            Kind::Struct => {
                !self.renderer_helper_forbidden_field_with(entry, allow_maps)
                    && self.renderer_impls_clean(entry)
            }
            _ => false,
        }
    }

    pub(super) fn renderer_impls_clean(&self, entry: &Declaration) -> bool {
        for implementation in self.implementations(entry) {
            if !implementation.production {
                continue;
            }
            if implementation.local
                || implementation.dynamic
                || implementation.opaque
                || self.renderer_has_forbidden_access(implementation)
            {
                return false;
            }
        }
        true
    }

    pub(super) fn has_dioxus_launch_builder(&self, entry: &Declaration) -> bool {
        entry.reference_paths.iter().any(|path| {
            self.external_path(&entry.namespace, path, &mut BTreeSet::new())
                .is_some_and(|target| {
                    target == "dioxus::LaunchBuilder"
                        || target.starts_with("dioxus::LaunchBuilder::")
                        || target == "dioxus::prelude::LaunchBuilder"
                        || target.starts_with("dioxus::prelude::LaunchBuilder::")
                })
                || self
                    .framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("LaunchBuilder")
                || path.rsplit_once("::").is_some_and(|(prefix, _)| {
                    self.framework_handle(&entry.namespace, prefix, &mut BTreeSet::new())
                        .as_deref()
                        == Some("LaunchBuilder")
                })
        })
    }

    pub(super) fn real_routable_enum(&self, entry: &Declaration) -> bool {
        entry.production
            && matches!(entry.kind, Kind::Enum)
            && !entry.local
            && !entry.dynamic
            && !entry.opaque
            && !entry.routable_components.is_empty()
            && entry.derive_paths.iter().any(|path| {
                self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                    .as_deref()
                    == Some("Routable")
            })
    }

    pub(super) fn normalize_relative_path(namespace: &str, target: &str) -> String {
        if let Some(rest) = target.strip_prefix("crate::") {
            let krate = namespace.split("::").next().unwrap_or(namespace);
            return format!("{krate}::{rest}");
        }
        if let Some(rest) = target.strip_prefix("self::") {
            return format!("{namespace}::{rest}");
        }
        if target.starts_with("super::") {
            let mut base: Vec<&str> = namespace.split("::").collect();
            let mut rest = target;
            while let Some(next) = rest.strip_prefix("super::") {
                if base.len() > 1 {
                    base.pop();
                }
                rest = next;
            }
            return format!("{}::{rest}", base.join("::"));
        }
        target.to_string()
    }
}
