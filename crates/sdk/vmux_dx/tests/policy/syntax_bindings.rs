use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use syn::Type;
use syn::ext::IdentExt;
use syn::visit::Visit;
use syn::visit_mut::{self, VisitMut};

impl Namespace {
    pub(super) fn of(path: &str, scope: &[String]) -> Self {
        let parts = path.split('/').collect::<Vec<_>>();
        let mut module = Vec::new();
        if let Some(source) = parts.iter().position(|part| *part == "src") {
            let package = if parts[0] == "crates" {
                parts[2]
            } else if source > 0 {
                parts[source - 1]
            } else {
                parts[0]
            };
            let package = if package == "website" {
                "vmux_website"
            } else {
                package
            };
            let mut package = package.split("-0.").next().unwrap().replace('-', "_");
            if parts[source + 1..] == ["main.rs"] {
                package.push_str("__bin");
            } else if parts.get(source + 1) == Some(&"bin")
                && let Some(binary) = parts.get(source + 2)
            {
                package.push_str("__bin_");
                package.push_str(binary.trim_end_matches(".rs"));
            }
            module.push(package);
            let start = if parts.get(source + 1) == Some(&"bin") {
                source + 3
            } else {
                source + 1
            };
            for part in &parts[start..] {
                let name = part.trim_end_matches(".rs");
                if !matches!(name, "lib" | "main" | "mod") {
                    module.push(name.into());
                }
            }
        } else {
            module.push(
                path.trim_end_matches(".rs")
                    .replace('/', "::")
                    .replace('-', "_"),
            );
        }
        for part in scope {
            if !part.starts_with("fn ") && !part.starts_with("impl ") {
                module.push(part.strip_prefix("r#").unwrap_or(part).to_string());
            }
        }
        Self(module.join("::"))
    }
}

impl<'ast> Visit<'ast> for JobOutputs<'_> {
    fn visit_type(&mut self, value: &'ast Type) {
        match value {
            Type::Reference(value) => {
                let direct = self.direct;
                self.direct = self.inside;
                self.visit_type(&value.elem);
                self.direct = direct;
            }
            Type::Paren(value) => self.visit_type(&value.elem),
            Type::Group(value) => self.visit_type(&value.elem),
            Type::Tuple(value) => {
                for value in &value.elems {
                    self.visit_type(value);
                }
            }
            Type::Path(value) => self.visit_type_path(value),
            _ => {}
        }
    }

    fn visit_type_path(&mut self, value: &'ast syn::TypePath) {
        if value.qself.is_some() {
            return;
        }
        let name = References::path(&value.path);
        if let Some(owner) = self
            .inventory
            .resolve(self.namespace, &name, &mut BTreeSet::new())
        {
            if matches!(
                owner.key.as_str(),
                "crates/sdk/vmux_job/src/lib.rs||struct:JobResult"
                    | "crates/sdk/vmux_ecs/src/jobs.rs||struct:JobResult"
            ) {
                if !self.inside || !self.direct {
                    return;
                }
                let arguments = References::arguments(&value.path);
                if arguments.len() == 1
                    && let Ok(Type::Path(job)) = syn::parse_str::<Type>(&arguments[0])
                    && let Some((key, concrete)) = self.inventory.concrete_job(
                        self.namespace,
                        &Type::Path(job),
                        &mut BTreeSet::new(),
                    )
                {
                    self.jobs
                        .insert((key, concrete.to_token_stream().to_string()));
                }
            } else if (matches!(owner.kind, Kind::Alias)
                || owner.parameter
                    && owner.parameter_path.as_deref().is_some_and(|path| {
                        self.inventory
                            .framework_handle(&owner.namespace, path, &mut BTreeSet::new())
                            .is_some_and(|kind| {
                                matches!(kind.as_str(), "SystemParam" | "QueryData")
                            })
                    }))
                && owner.production
                && self.inventory.used(owner)
                && self.visited.insert(owner.key.clone())
            {
                let arguments = References::arguments(&value.path);
                if let Some(bindings) = self.inventory.type_bindings(
                    self.namespace,
                    &owner.generic_parameters,
                    &owner.generic_bindings,
                    &arguments,
                    &BTreeMap::new(),
                ) {
                    let fields: Vec<_> = owner
                        .field_types
                        .iter()
                        .map(|field| {
                            Bindings::apply(self.inventory, &owner.namespace, &bindings, field)
                        })
                        .collect();
                    let mut nested = JobOutputs {
                        inventory: self.inventory,
                        namespace: &owner.namespace,
                        jobs: BTreeSet::new(),
                        visited: self.visited.clone(),
                        inside: self.inside,
                        direct: self.direct,
                    };
                    for field in &fields {
                        nested.visit_type(field);
                    }
                    self.jobs.extend(nested.jobs);
                }
                self.visited.remove(&owner.key);
            }
            return;
        }
        let Some(handle) =
            self.inventory
                .framework_handle(self.namespace, &name, &mut BTreeSet::new())
        else {
            return;
        };
        let inside = match handle.as_str() {
            "Query"
            | "Single"
            | "Populated"
            | "Res"
            | "ResMut"
            | "NonSend"
            | "NonSendMut"
            | "On"
            | "SystemState"
            | "MessageReader"
            | "PopulatedMessageReader"
            | "MessageWriter"
            | "MessageMutator" => true,
            "Ref" | "Mut" | "ContiguousRef" | "ContiguousMut" | "Option" | "If" => self.inside,
            "ParamSet" => false,
            _ => return,
        };
        if !inside && handle != "ParamSet" {
            return;
        }
        let direct = if matches!(handle.as_str(), "Option" | "If") {
            self.direct
        } else {
            !matches!(
                handle.as_str(),
                "Query" | "Single" | "Populated" | "ParamSet" | "SystemState"
            )
        };
        let previous = (self.inside, self.direct);
        self.inside = inside;
        self.direct = direct;
        if let Some(segment) = value.path.segments.last()
            && let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments
        {
            for argument in &arguments.args {
                if let syn::GenericArgument::Type(value) = argument {
                    self.visit_type(value);
                    if matches!(handle.as_str(), "Query" | "Single" | "Populated") {
                        break;
                    }
                }
            }
        }
        (self.inside, self.direct) = previous;
    }
}

impl<'a> Bindings<'a> {
    pub(super) fn argument(
        inventory: &'a Inventory,
        namespace: &'a str,
        values: &'a BTreeMap<String, syn::GenericArgument>,
        value: &syn::GenericArgument,
    ) -> syn::GenericArgument {
        let mut value = value.clone();
        Self {
            inventory,
            namespace,
            values,
        }
        .visit_generic_argument_mut(&mut value);
        value
    }

    pub(super) fn apply(
        inventory: &'a Inventory,
        namespace: &'a str,
        values: &'a BTreeMap<String, syn::GenericArgument>,
        value: &Type,
    ) -> Type {
        let mut value = value.clone();
        Self {
            inventory,
            namespace,
            values,
        }
        .visit_type_mut(&mut value);
        value
    }
}

impl VisitMut for Bindings<'_> {
    fn visit_type_mut(&mut self, value: &mut Type) {
        if let Type::Path(path) = value
            && path.qself.is_none()
            && let Some(name) = path.path.get_ident()
            && let Some(syn::GenericArgument::Type(bound)) =
                self.values.get(&name.unraw().to_string())
        {
            *value = bound.clone();
            return;
        }
        visit_mut::visit_type_mut(self, value);
        let Type::Path(path) = value else {
            return;
        };
        if path.qself.is_some() {
            return;
        }
        let name = References::path(&path.path);
        if let Some(owner) = self
            .inventory
            .resolve(self.namespace, &name, &mut BTreeSet::new())
        {
            let arguments = path.path.segments.last().unwrap().arguments.clone();
            path.path = syn::parse_str(&format!("{}::{}", owner.namespace, owner.name))
                .expect("resolved type path");
            path.path.segments.last_mut().unwrap().arguments = arguments;
        }
    }

    fn visit_generic_argument_mut(&mut self, value: &mut syn::GenericArgument) {
        let name = match value {
            syn::GenericArgument::Type(Type::Path(value)) if value.qself.is_none() => {
                value.path.get_ident()
            }
            syn::GenericArgument::Const(syn::Expr::Path(value)) if value.qself.is_none() => {
                value.path.get_ident()
            }
            _ => None,
        };
        if let Some(name) = name
            && let Some(bound) = self.values.get(&name.unraw().to_string())
        {
            *value = bound.clone();
            return;
        }
        visit_mut::visit_generic_argument_mut(self, value);
    }

    fn visit_expr_mut(&mut self, value: &mut syn::Expr) {
        if let syn::Expr::Path(path) = value
            && path.qself.is_none()
            && let Some(name) = path.path.get_ident()
            && let Some(syn::GenericArgument::Const(bound)) =
                self.values.get(&name.unraw().to_string())
        {
            *value = bound.clone();
            return;
        }
        visit_mut::visit_expr_mut(self, value);
    }
}

impl Imports {
    pub(super) fn bind_alias(&mut self, name: String, target: String) {
        if self
            .aliases
            .get(&name)
            .is_some_and(|previous| *previous != target)
        {
            self.ambiguous.insert(name.clone());
        }
        self.aliases.insert(name, target);
    }

    pub(super) fn add_with_vis(&mut self, tree: &syn::UseTree, prefix: &str, is_pub: bool) {
        match tree {
            syn::UseTree::Path(path) => {
                let prefix = if prefix.is_empty() {
                    path.ident.unraw().to_string()
                } else {
                    format!("{prefix}::{}", path.ident.unraw())
                };
                self.add_with_vis(&path.tree, &prefix, is_pub);
            }
            syn::UseTree::Name(name) => {
                if name.ident == "self" && !prefix.is_empty() {
                    let alias = prefix.rsplit("::").next().unwrap().to_string();
                    self.bind_alias(alias.clone(), prefix.to_string());
                    if is_pub {
                        self.pub_aliases.insert(alias, prefix.to_string());
                    }
                    return;
                }
                let target = if prefix.is_empty() {
                    name.ident.unraw().to_string()
                } else {
                    format!("{prefix}::{}", name.ident.unraw())
                };
                let alias = name.ident.unraw().to_string();
                self.bind_alias(alias.clone(), target.clone());
                if is_pub {
                    self.pub_aliases.insert(alias, target);
                }
            }
            syn::UseTree::Rename(name) => {
                let target = if name.ident == "self" && !prefix.is_empty() {
                    prefix.to_string()
                } else if prefix.is_empty() {
                    name.ident.unraw().to_string()
                } else {
                    format!("{prefix}::{}", name.ident.unraw())
                };
                let alias = name.rename.unraw().to_string();
                self.bind_alias(alias.clone(), target.clone());
                if is_pub {
                    self.pub_aliases.insert(alias, target);
                }
            }
            syn::UseTree::Glob(_) => {
                self.globs.insert(prefix.into());
                if is_pub {
                    self.pub_globs.insert(prefix.into());
                }
            }
            syn::UseTree::Group(group) => {
                for item in &group.items {
                    self.add_with_vis(item, prefix, is_pub);
                }
            }
        }
    }
}
