use super::*;
use std::collections::BTreeSet;
use syn::Type;
use syn::ext::IdentExt;
use syn::visit::{self, Visit};

impl Inventory {
    pub(super) fn automatic_owned_value(&self, entry: &Declaration) -> bool {
        if !entry.production {
            return false;
        }
        self.ensure_owned_values();
        self.owned_values
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn ensure_owned_values(&self) {
        if self.owned_values.borrow().is_some() {
            return;
        }
        let mut owned = BTreeSet::new();
        for entry in self.entries.values() {
            if !entry.production
                || !matches!(entry.kind, Kind::Struct)
                || !entry.ecs
                || !self.used(entry)
                || entry.local
                || entry.dynamic
                || entry.opaque
                || entry.projection
            {
                continue;
            }
            let mut paths = BTreeSet::new();
            for ty in &entry.field_types {
                Self::collect_non_collection_types(ty, &mut paths);
            }
            for path in paths {
                let Some(target) = self.resolve(&entry.namespace, &path, &mut BTreeSet::new())
                else {
                    continue;
                };
                if target.key != entry.key && self.plain_value_candidate(target) {
                    owned.insert(target.key.clone());
                }
            }
        }
        let mut const_names: BTreeSet<String> = self
            .entries
            .values()
            .filter(|entry| self.owned_const_candidate(entry))
            .map(|entry| entry.name.clone())
            .collect();
        let mut alias_names: BTreeSet<String> = self
            .entries
            .values()
            .filter(|entry| self.owned_alias_candidate(entry))
            .map(|entry| entry.name.clone())
            .collect();
        if !const_names.is_empty() || !alias_names.is_empty() {
            loop {
                let before = const_names.len() + alias_names.len();
                for imports in self.imports.values() {
                    for (alias, target) in &imports.aliases {
                        let tail = target.rsplit("::").next().unwrap_or(target);
                        if const_names.contains(tail) {
                            const_names.insert(alias.clone());
                        }
                        if alias_names.contains(tail) {
                            alias_names.insert(alias.clone());
                        }
                    }
                }
                if const_names.len() + alias_names.len() == before {
                    break;
                }
            }
            let mut queue = Vec::new();
            for entry in self.entries.values() {
                if !entry.production || entry.local || entry.dynamic || entry.opaque {
                    continue;
                }
                let valid_owner =
                    (entry.ecs || entry.bundle_derive.is_some() || entry.query_derive.is_some())
                        && self.used(entry)
                        || matches!(entry.kind, Kind::Function) && self.registered(entry)
                        || self.automatic_boundary(entry);
                if !valid_owner {
                    continue;
                }
                let mut sources = vec![entry];
                if matches!(entry.kind, Kind::Struct | Kind::Enum) {
                    for implementation in self.implementations(entry) {
                        if implementation.production
                            && !implementation.local
                            && !implementation.dynamic
                            && !implementation.opaque
                        {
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
                        let tail = path.rsplit("::").next().unwrap_or(path);
                        let is_const = const_names.contains(tail);
                        let is_alias = alias_names.contains(tail);
                        if !is_const && !is_alias {
                            continue;
                        }
                        let Some(target) =
                            self.resolve(&source.namespace, path, &mut BTreeSet::new())
                        else {
                            continue;
                        };
                        if target.key != entry.key
                            && (is_const && self.owned_const_candidate(target)
                                || is_alias && self.owned_alias_candidate(target))
                            && owned.insert(target.key.clone())
                        {
                            queue.push(target.key.clone());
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
                    let tail = path.rsplit("::").next().unwrap_or(path);
                    let is_const = const_names.contains(tail);
                    let is_alias = alias_names.contains(tail);
                    if !is_const && !is_alias {
                        continue;
                    }
                    let Some(target) = self.resolve(&source.namespace, path, &mut BTreeSet::new())
                    else {
                        continue;
                    };
                    if target.key != source.key
                        && (is_const && self.owned_const_candidate(target)
                            || is_alias && self.owned_alias_candidate(target))
                        && owned.insert(target.key.clone())
                    {
                        queue.push(target.key.clone());
                    }
                }
            }
        }
        *self.owned_values.borrow_mut() = Some(owned);
    }

    pub(super) fn owned_alias_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Alias)
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || entry.field_paths.is_empty()
            || self.has_bevy_runtime_access(entry)
        {
            return false;
        }
        let mut saw_valid_or_external = false;
        for path in &entry.field_paths {
            if let Some(target) = self.resolve(&entry.namespace, path, &mut BTreeSet::new()) {
                if target.key == entry.key || matches!(target.kind, Kind::Alias) {
                    return false;
                }
                let allowed = target.contract
                    || self.automatic_boundary(target)
                    || self.plain_value_candidate(target);
                if target.local || target.dynamic || target.opaque || target.ecs || !allowed {
                    return false;
                }
                saw_valid_or_external = true;
            } else if self
                .external_path(&entry.namespace, path, &mut BTreeSet::new())
                .is_some()
                || matches!(
                    path.as_str(),
                    "Result"
                        | "Option"
                        | "Box"
                        | "Vec"
                        | "String"
                        | "Arc"
                        | "Rc"
                        | "Pin"
                        | "Mutex"
                        | "RwLock"
                        | "HashMap"
                        | "BTreeMap"
                        | "HashSet"
                        | "BTreeSet"
                        | "VecDeque"
                )
            {
                saw_valid_or_external = true;
            }
        }
        saw_valid_or_external
    }

    pub(super) fn owned_const_candidate(&self, entry: &Declaration) -> bool {
        if !entry.production
            || !matches!(entry.kind, Kind::Const)
            || entry.local
            || entry.dynamic
            || entry.opaque
            || entry.projection
            || self.has_bevy_runtime_access(entry)
        {
            return false;
        }
        for path in &entry.field_paths {
            let Some(target) = self.resolve(&entry.namespace, path, &mut BTreeSet::new()) else {
                continue;
            };
            if target.key == entry.key {
                continue;
            }
            let allowed = target.contract
                || (target.ecs && self.used(target))
                || self.automatic_boundary(target)
                || self.plain_value_candidate(target);
            if target.local || target.dynamic || target.opaque || !allowed {
                return false;
            }
        }
        true
    }

    pub(super) fn collect_non_collection_types(ty: &Type, paths: &mut BTreeSet<String>) {
        match ty {
            Type::Path(path) if path.qself.is_none() => {
                let Some(segment) = path.path.segments.last() else {
                    return;
                };
                let name = segment.ident.unraw().to_string();
                if matches!(
                    name.as_str(),
                    "Vec" | "VecDeque" | "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet"
                ) {
                    return;
                }
                paths.insert(References::path(&path.path));
                if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
                    for argument in &arguments.args {
                        if let syn::GenericArgument::Type(inner) = argument {
                            Self::collect_non_collection_types(inner, paths);
                        }
                    }
                }
            }
            Type::Reference(value) => Self::collect_non_collection_types(&value.elem, paths),
            Type::Paren(value) => Self::collect_non_collection_types(&value.elem, paths),
            Type::Group(value) => Self::collect_non_collection_types(&value.elem, paths),
            Type::Tuple(value) => {
                for element in &value.elems {
                    Self::collect_non_collection_types(element, paths);
                }
            }
            _ => {}
        }
    }

    pub(super) fn plain_value_candidate(&self, entry: &Declaration) -> bool {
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
            Kind::Enum => {
                entry
                    .enum_shape
                    .as_ref()
                    .is_some_and(|shape| shape.payloads == 0 && !shape.component && !shape.signal)
                    && !self.enum_job(entry)
                    && self.value_impls_clean(entry)
            }
            Kind::Struct => {
                let derives_reflect = entry.derive_paths.iter().any(|path| {
                    self.framework_handle(&entry.namespace, path, &mut BTreeSet::new())
                        .as_deref()
                        == Some("Reflect")
                });
                derives_reflect
                    && !self.renderer_helper_forbidden_field(entry)
                    && self.value_impls_clean(entry)
            }
            _ => false,
        }
    }

    pub(super) fn value_impls_clean(&self, entry: &Declaration) -> bool {
        for implementation in self.implementations(entry) {
            if !implementation.production {
                continue;
            }
            if implementation.local
                || implementation.dynamic
                || implementation.opaque
                || self.has_bevy_runtime_access(implementation)
            {
                return false;
            }
        }
        true
    }

    pub(super) fn test_scope(entry: &Declaration) -> bool {
        !entry.production
            || entry.path.contains("/tests/")
            || entry.path.ends_with("/tests.rs")
            || entry.path.ends_with("_tests.rs")
            || entry.path.ends_with("_test.js")
    }

    pub(super) fn automatic_test_fixture(&self, entry: &Declaration) -> bool {
        if !Self::test_scope(entry) {
            return false;
        }
        self.ensure_test_fixtures();
        self.test_fixtures
            .borrow()
            .as_ref()
            .is_some_and(|keys| keys.contains(&entry.key))
    }

    pub(super) fn ensure_test_fixtures(&self) {
        if self.test_fixtures.borrow().is_some() {
            return;
        }
        let mut fixtures = BTreeSet::new();
        let mut visited_plugins = BTreeSet::new();
        let mut queue = Vec::new();
        for entry in self.entries.values() {
            if Self::test_scope(entry) && entry.test {
                queue.push(entry.key.clone());
            }
        }
        while let Some(source_key) = queue.pop() {
            let source = &self.entries[&source_key];
            let source_crate = source.namespace.split("::").next();
            let mut origins = vec![source];
            if matches!(source.kind, Kind::Struct | Kind::Enum) {
                for implementation in self.implementations(source) {
                    if Self::test_scope(implementation) && !implementation.plugin {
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
                    if target.namespace.split("::").next() != source_crate {
                        continue;
                    }
                    if Self::test_scope(target)
                        && matches!(target.kind, Kind::Struct)
                        && !target.path.starts_with("crates/feature/vmux_dx/lints/")
                        && !self.has_cargo_command(target)
                        && self
                            .implementations(target)
                            .into_iter()
                            .any(|implementation| implementation.plugin)
                    {
                        fixtures.insert(target.key.clone());
                        for implementation in self.implementations(target) {
                            if Self::test_scope(implementation)
                                && implementation.plugin
                                && !self.has_cargo_command(implementation)
                                && visited_plugins.insert(implementation.key.clone())
                            {
                                fixtures.insert(implementation.key.clone());
                                queue.push(implementation.key.clone());
                            }
                        }
                        continue;
                    }
                    if !self.valid_test_fixture_target(target) {
                        if matches!(target.kind, Kind::Struct | Kind::Enum)
                            && target.production
                            && !target.path.starts_with("crates/feature/vmux_dx/lints/")
                        {
                            for implementation in self.implementations(target) {
                                if !implementation.production
                                    && !implementation.plugin
                                    && !self.has_cargo_command(implementation)
                                    && fixtures.insert(implementation.key.clone())
                                {
                                    queue.push(implementation.key.clone());
                                }
                            }
                        }
                        continue;
                    }
                    if fixtures.insert(target.key.clone()) {
                        queue.push(target.key.clone());
                    }
                }
            }
        }
        let mut finalized = fixtures.clone();
        for key in &fixtures {
            let entry = &self.entries[key];
            if matches!(entry.kind, Kind::Struct | Kind::Enum) {
                for implementation in self.implementations(entry) {
                    if Self::test_scope(implementation) && !implementation.plugin {
                        finalized.insert(implementation.key.clone());
                    }
                }
            }
        }
        let mut test_crates = BTreeSet::new();
        for entry in self.entries.values() {
            if !Self::test_scope(entry) {
                continue;
            }
            if entry.test
                && let Some(krate) = entry.namespace.split("::").next()
            {
                test_crates.insert(krate.to_string());
            }
            if entry.test || finalized.contains(&entry.key) {
                for included in &entry.included_sources {
                    if let Some(script_key) = self.resolve_included_script(&entry.path, included) {
                        finalized.insert(script_key);
                    }
                }
            }
        }
        for entry in self.entries.values() {
            if matches!(entry.kind, Kind::Script)
                && entry.path.ends_with("_test.js")
                && Namespace::of(&entry.path, &[])
                    .0
                    .split("::")
                    .next()
                    .is_some_and(|krate| test_crates.contains(krate))
            {
                finalized.insert(entry.key.clone());
            }
        }
        *self.test_fixtures.borrow_mut() = Some(finalized);
    }

    pub(super) fn has_cargo_command(&self, entry: &Declaration) -> bool {
        if !self.has_process_command(entry) {
            return false;
        }
        struct CargoCall(bool);
        impl<'ast> Visit<'ast> for CargoCall {
            fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
                if let syn::Expr::Path(path) = call.func.as_ref()
                    && path
                        .path
                        .segments
                        .last()
                        .is_some_and(|segment| segment.ident == "new")
                    && let Some(syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(program),
                        ..
                    })) = call.args.first()
                    && program.value() == "cargo"
                {
                    self.0 = true;
                }
                visit::visit_expr_call(self, call);
            }
        }
        let mut scan = CargoCall(false);
        let mut visited_any = false;
        let mut sources = vec![entry];
        if matches!(entry.kind, Kind::Struct | Kind::Enum) {
            for implementation in self.implementations(entry) {
                if Self::test_scope(implementation) {
                    sources.push(implementation);
                }
            }
        }
        for source in sources {
            if let Some(item) = &source.syntax {
                visited_any = true;
                scan.visit_item(item);
            }
        }
        if !visited_any {
            let Some(file) = self.parsed_file(&entry.path) else {
                return true;
            };
            scan.visit_file(&file);
        }
        scan.0
    }

    pub(super) fn has_process_command(&self, entry: &Declaration) -> bool {
        let mut sources = vec![entry];
        if matches!(entry.kind, Kind::Struct | Kind::Enum) {
            for implementation in self.implementations(entry) {
                if Self::test_scope(implementation) {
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
                if self
                    .external_path(&source.namespace, path, &mut BTreeSet::new())
                    .is_some_and(|target| {
                        target == "std::process::Command"
                            || target.starts_with("std::process::Command::")
                    })
                {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn valid_test_fixture_target(&self, entry: &Declaration) -> bool {
        if !Self::test_scope(entry)
            || entry.plugin
            || entry.path.starts_with("crates/feature/vmux_dx/lints/")
            || self.has_cargo_command(entry)
        {
            return false;
        }
        if matches!(entry.kind, Kind::Struct)
            && self
                .implementations(entry)
                .into_iter()
                .any(|implementation| implementation.plugin)
        {
            return false;
        }
        matches!(
            entry.kind,
            Kind::Struct
                | Kind::Enum
                | Kind::Function
                | Kind::Const
                | Kind::Static
                | Kind::Alias
                | Kind::Trait
        )
    }
}
