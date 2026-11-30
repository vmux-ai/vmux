use super::compiler_inputs::CompilerInputs;
use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::{Attribute, Item, Type};

impl Upstream {
    pub(super) fn digest(&self) -> String {
        let mut source = format!(
            "{}\0{}\0{}",
            self.package, self.version, self.archive_sha256
        );
        for (key, fingerprint) in &self.entries {
            source.push_str(key);
            source.push('\0');
            source.push_str(fingerprint);
            source.push('\0');
        }
        Declaration::fingerprint(&source)
    }
}

impl Boundary {
    pub(super) fn valid(&self) -> bool {
        for value in [
            &self.interface,
            &self.input,
            &self.output,
            &self.lifetime,
            &self.architecture,
            &self.bounds,
            &self.teardown,
        ] {
            if value.trim().is_empty() || value.contains('*') {
                return false;
            }
        }
        self.architecture == "ECS ownership boundaries"
    }

    pub(super) fn references(&self, inventory: &Inventory) -> bool {
        self.references_from(inventory, &Policy::default(), &mut BTreeSet::new())
    }

    pub(super) fn references_from(
        &self,
        inventory: &Inventory,
        policy: &Policy,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if !visiting.insert(self.key.clone()) {
            return false;
        }
        let Some(mut adapter) = inventory.entries.get(&self.key) else {
            return false;
        };
        let production = adapter.production;
        if self.interface == "Rust compiler input data" {
            let path = Workspace::current()
                .0
                .join(self.key.split('|').next().unwrap());
            return self.input.starts_with("pre-world: ")
                && self.output.starts_with("pre-world: ")
                && self.owner.is_some()
                && CompilerInputs::current().owner(&path) == self.owner.as_deref();
        }
        let mut canonical_owner = None;
        if let Some(owner) = &self.owner {
            let Some(parent) = inventory.entries.get(owner) else {
                return false;
            };
            if adapter.production
                && !parent.production
                && (!matches!(adapter.kind, Kind::Script)
                    || inventory.entries.values().any(|candidate| {
                        candidate.production
                            && !candidate.included_sources.is_empty()
                            && inventory.owner_references(candidate, adapter)
                    }))
            {
                return false;
            }
            let value = match &adapter.owner {
                Some(path) => inventory.resolve(&adapter.namespace, path, &mut BTreeSet::new()),
                None => Some(adapter),
            };
            let Some(value) = value else {
                return false;
            };
            let referenced = inventory.owner_references(parent, value)
                || parent.plugin
                    && inventory.boundary_references(parent, value, &mut BTreeSet::new());
            if !referenced {
                return false;
            }
            let mut current = owner.as_str();
            let mut owners = BTreeSet::new();
            loop {
                if !owners.insert(current.to_string()) {
                    return false;
                }
                let Some(parent) = inventory.entries.get(current) else {
                    return false;
                };
                let contract = policy
                    .boundaries
                    .iter()
                    .find(|boundary| boundary.key == current);
                let Some(contract) = contract else {
                    if let Some(value) = policy.values.iter().find(|value| value.key == current) {
                        let Some(owner) = inventory.entries.get(&value.owner) else {
                            return false;
                        };
                        if value.lifetime.trim().is_empty()
                            || !inventory.owner_references(owner, parent)
                            || !inventory.value_root(owner, policy, &mut BTreeSet::new())
                        {
                            return false;
                        }
                        current = &value.owner;
                        continue;
                    }
                    if !inventory.automatic_boundary(parent)
                        && !inventory.automatic_owned_value(parent)
                        && !inventory.fixture_bootstrap(parent)
                        && !inventory.automatic_test_fixture(parent)
                        && !inventory.canonical(parent, policy, &mut BTreeSet::new())
                    {
                        return false;
                    }
                    canonical_owner = Some(parent.key.clone());
                    adapter = parent;
                    break;
                };
                if !contract.valid()
                    || !inventory.matches(&contract.key, &contract.fingerprint)
                    || !contract.references_from(inventory, policy, &mut visiting.clone())
                {
                    return false;
                }
                adapter = parent;
                match contract.owner.as_deref() {
                    Some(next) => current = next,
                    None => break,
                }
            }
        }
        let mut canonical = false;
        let mut pre_world = 0;
        for endpoint in [&self.input, &self.output] {
            if let Some(key) = endpoint.strip_prefix("ECS: ") {
                let Some(entry) = inventory.entries.get(key) else {
                    return false;
                };
                if production && !entry.production {
                    return false;
                }
                let owned_value = policy.values.iter().any(|value| {
                    value.key == entry.key
                        && !value.lifetime.trim().is_empty()
                        && inventory.entries.get(&value.owner).is_some_and(|owner| {
                            inventory.value_root(owner, policy, &mut BTreeSet::new())
                                && inventory.owner_references(owner, entry)
                                && inventory.canonical(owner, policy, &mut BTreeSet::new())
                        })
                });
                if !(entry.contract
                    || entry.ecs && inventory.used(entry)
                    || owned_value
                    || inventory.automatic_boundary(entry))
                {
                    return false;
                }
                if canonical_owner.as_deref() != Some(entry.key.as_str())
                    && !inventory.boundary_references(adapter, entry, &mut BTreeSet::new())
                    && !self.fixture_reference(adapter, endpoint, inventory, policy, visiting)
                {
                    return false;
                }
                canonical = true;
            } else if endpoint.starts_with("pre-world: ") {
                pre_world += 1;
            } else if !endpoint.starts_with("external: ") {
                return false;
            }
        }
        if canonical {
            return pre_world == 0;
        }
        if pre_world != 2 {
            return false;
        }
        let path = self.key.split('|').next().unwrap();
        (self.interface == "Rust compiler callback and Cargo regression interface"
            && inventory.compiler_boundary(adapter))
            || (!adapter.production
                && self.interface == "Dioxus VirtualDom fixture"
                && !adapter.local
                && !adapter.dynamic
                && !adapter.opaque
                && ((adapter.renderer
                    && adapter.rendered.iter().any(|path| {
                        inventory
                            .resolve(&adapter.namespace, path, &mut BTreeSet::new())
                            .is_some_and(|child| child.production && child.renderer)
                    }))
                    || adapter.test && inventory.fixture_dom_mount(adapter)))
            || inventory.manifest_source(adapter)
            || inventory.fixture_lock(adapter)
            || path == "fixture.rs"
            || path.starts_with("crates/util/vmux_macro/")
            || path == "crates/feature/vmux_dx/tests/policy.rs"
            || path.starts_with("crates/feature/vmux_dx/tests/policy/")
            || path == "crates/feature/vmux_dx/tests/conventions.rs"
            || path.starts_with("crates/feature/vmux_dx/tests/conventions/")
            || matches!(
                path,
                "crates/feature/vmux_dx/build.rs"
                    | "crates/feature/vmux_dx/src/source.rs"
                    | "crates/app/vmux_cli/tests/dx.rs"
            )
            || !adapter.production && path == "crates/feature/vmux_dx/src/repository.rs"
            || path.starts_with("scripts/")
            || path.starts_with("website/")
            || path.starts_with("patches/cargo-packager/")
            || matches!(
                path,
                "crates/build_cfg.rs"
                    | "crates/build_cfg_git.rs"
                    | "crates/build_git_env.rs"
                    | "crates/build_platform_cfg.rs"
                    | "crates/build_product.rs"
                    | "crates/build_cfg_product.rs"
            )
    }

    pub(super) fn fixture_reference(
        &self,
        adapter: &Declaration,
        endpoint: &str,
        inventory: &Inventory,
        policy: &Policy,
        visiting: &BTreeSet<String>,
    ) -> bool {
        if adapter.production {
            return false;
        }
        if let Some(key) = endpoint.strip_prefix("ECS: ")
            && let Some(entry) = inventory.entries.get(key)
        {
            for parent_key in inventory.automatic_boundary_keys() {
                let Some(parent) = inventory.entries.get(&parent_key) else {
                    continue;
                };
                if inventory.owner_references(adapter, parent)
                    && inventory.boundary_references(parent, entry, &mut BTreeSet::new())
                {
                    return true;
                }
            }
        }
        for boundary in &policy.boundaries {
            if boundary.key == self.key
                || (boundary.input != endpoint && boundary.output != endpoint)
                || !inventory.matches(&boundary.key, &boundary.fingerprint)
                || !boundary.valid()
            {
                continue;
            }
            let Some(parent) = inventory.entries.get(&boundary.key) else {
                continue;
            };
            let parent = match &parent.owner {
                Some(owner) => inventory.resolve(&parent.namespace, owner, &mut BTreeSet::new()),
                None => Some(parent),
            };
            let Some(parent) = parent else {
                continue;
            };
            if inventory.owner_references(adapter, parent)
                && boundary.references_from(inventory, policy, &mut visiting.clone())
            {
                return true;
            }
        }
        false
    }

    pub(super) fn fixture(inventory: &Inventory, name: &str) -> Self {
        let key = inventory.key(name);
        Self {
            owner: None,
            fingerprint: inventory.entries[&key].fingerprint.clone(),
            key,
            interface: "Rust compiler AST / test harness".into(),
            input: "pre-world: synthetic source or framework registration".into(),
            output: "pre-world: diagnostics or installed ECS system".into(),
            lifetime: "one compiler/registration fixture invocation".into(),
            bounds: "one synthetic source tree".into(),
            teardown: "all parsed metadata drops with the fixture".into(),
            architecture: "ECS ownership boundaries".into(),
        }
    }
}

impl Declaration {
    pub(super) fn generic_traits(item: &Item) -> BTreeMap<String, BTreeSet<String>> {
        let generics = match item {
            Item::Fn(value) => &value.sig.generics,
            Item::Struct(value) => &value.generics,
            Item::Impl(value) => &value.generics,
            _ => return BTreeMap::new(),
        };
        let mut result: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for parameter in &generics.params {
            let syn::GenericParam::Type(value) = parameter else {
                continue;
            };
            for bound in &value.bounds {
                if let syn::TypeParamBound::Trait(bound) = bound {
                    result
                        .entry(value.ident.unraw().to_string())
                        .or_default()
                        .insert(References::path(&bound.path));
                }
            }
        }
        if let Some(clause) = &generics.where_clause {
            for predicate in &clause.predicates {
                let syn::WherePredicate::Type(value) = predicate else {
                    continue;
                };
                let Type::Path(path) = &value.bounded_ty else {
                    continue;
                };
                if path.qself.is_some() || path.path.segments.len() != 1 {
                    continue;
                }
                for bound in &value.bounds {
                    if let syn::TypeParamBound::Trait(bound) = bound {
                        result
                            .entry(References::path(&path.path))
                            .or_default()
                            .insert(References::path(&bound.path));
                    }
                }
            }
        }
        result
    }

    pub(super) fn bundle_attributes(
        attributes: &[Attribute],
        fields: &syn::Fields,
    ) -> Option<bool> {
        let mut reconstruction = true;
        for attribute in Declarations::metadata(attributes, false) {
            if !attribute.path().is_ident("bundle") {
                continue;
            }
            let syn::Meta::List(list) = attribute else {
                return None;
            };
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            for option in parser.parse2(list.tokens).ok()? {
                match option {
                    syn::Meta::Path(path) if path.is_ident("ignore_from_components") => {
                        reconstruction = false;
                    }
                    _ => return None,
                }
            }
        }
        for field in fields {
            if Declarations::metadata(&field.attrs, false)
                .iter()
                .any(|attribute| attribute.path().is_ident("bundle"))
            {
                return None;
            }
        }
        Some(reconstruction)
    }

    pub(super) fn query_attributes(attributes: &[Attribute]) -> Option<bool> {
        let mut mutable = false;
        for attribute in Declarations::metadata(attributes, false) {
            if !attribute.path().is_ident("query_data") {
                continue;
            }
            let syn::Meta::List(list) = attribute else {
                return None;
            };
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            for option in parser.parse2(list.tokens).ok()? {
                match option {
                    syn::Meta::Path(path) if path.is_ident("mutable") => mutable = true,
                    syn::Meta::List(list) if list.path.is_ident("derive") => {
                        let parser = syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated;
                        parser.parse2(list.tokens).ok()?;
                    }
                    _ => return None,
                }
            }
        }
        Some(mutable)
    }

    pub(super) fn shape_source(&self) -> bool {
        self.production && !self.test && !self.path.contains("/tests/")
    }

    pub(super) fn unit_mutex(value: &Type) -> bool {
        let Type::Path(value) = value else {
            return false;
        };
        if value.qself.is_some() {
            return false;
        }
        let Some(segment) = value.path.segments.last() else {
            return false;
        };
        if segment.ident != "Mutex" {
            return false;
        }
        let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
            return false;
        };
        arguments.args.len() == 1
            && matches!(arguments.args.first(), Some(syn::GenericArgument::Type(Type::Tuple(unit))) if unit.elems.is_empty())
    }

    pub(super) fn fingerprint(source: &str) -> String {
        let mut hash = 0xcbf29ce484222325u64;
        for byte in source.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        format!("{hash:016x}")
    }
}

impl Instantiations {
    pub(super) fn context(
        key: &str,
        bindings: &BTreeMap<String, syn::GenericArgument>,
    ) -> Instantiation {
        let mut values = Vec::new();
        for (name, value) in bindings {
            values.push((name.clone(), value.to_token_stream().to_string()));
        }
        (key.into(), values)
    }

    pub(super) fn callbacks(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut callbacks: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for systems in self.systems.values() {
            for (function, endpoints) in systems {
                callbacks
                    .entry(function.clone())
                    .or_default()
                    .extend(endpoints.iter().cloned());
            }
        }
        callbacks
    }

    pub(super) fn references(&self, owner: &str, endpoint: &str) -> bool {
        let Some(roots) = self.owners.get(owner) else {
            return false;
        };
        let mut pending: Vec<_> = roots.iter().cloned().collect();
        let mut visited = BTreeSet::new();
        while let Some(context) = pending.pop() {
            if !visited.insert(context.clone()) {
                continue;
            }
            if self
                .systems
                .get(&context)
                .is_some_and(|systems| systems.values().any(|values| values.contains(endpoint)))
            {
                return true;
            }
            if let Some(children) = self.children.get(&context) {
                pending.extend(children.iter().cloned());
            }
        }
        false
    }
}
