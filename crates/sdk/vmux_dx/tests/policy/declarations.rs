use super::*;
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{Attribute, Item, Type};

impl Declarations<'_> {
    pub(super) fn is_test_attribute(meta: &syn::Meta) -> bool {
        let path = meta.path();
        if path.is_ident("test") {
            return true;
        }
        let segments: Vec<_> = path
            .segments
            .iter()
            .map(|segment| segment.ident.unraw().to_string())
            .collect();
        matches!(segments.as_slice(), [first, second] if first == "tokio" && second == "test")
    }

    pub(super) fn metadata(attributes: &[Attribute], possible: bool) -> Vec<syn::Meta> {
        let mut pending = Vec::new();
        for attribute in attributes {
            pending.push(attribute.meta.clone());
        }
        let mut expanded = Vec::new();
        while let Some(meta) = pending.pop() {
            if !meta.path().is_ident("cfg_attr") {
                expanded.push(meta);
                continue;
            }
            let syn::Meta::List(list) = meta else {
                continue;
            };
            let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            let Ok(items) = parser.parse2(list.tokens) else {
                continue;
            };
            let Some(condition) = items.first() else {
                continue;
            };
            let Ok(expression) = syn::parse2::<syn::Expr>(condition.to_token_stream()) else {
                continue;
            };
            if possible && !Configuration(&expression).production()
                || !possible && Configuration(&expression).definite() != Some(true)
            {
                continue;
            }
            for nested in items.into_iter().skip(1) {
                pending.push(nested);
            }
        }
        expanded
    }

    pub(super) fn path_override(meta: &syn::Meta) -> bool {
        if meta.path().segments.len() == 1 && meta.path().segments[0].ident.unraw() == "path" {
            return true;
        }
        let syn::Meta::List(list) = meta else {
            return false;
        };
        if list.path.segments.len() != 1 || list.path.segments[0].ident.unraw() != "cfg_attr" {
            return false;
        }
        let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
        let Ok(attributes) = parser.parse2(list.tokens.clone()) else {
            return true;
        };
        for attribute in attributes.iter().skip(1) {
            if Self::path_override(attribute) {
                return true;
            }
        }
        false
    }

    pub(super) fn add(
        &mut self,
        name: String,
        kind: Kind,
        node: &impl ToTokens,
        attrs: &[Attribute],
        fields: &[Type],
        owner: Option<String>,
    ) {
        let mut references = References {
            include_tests: !self.production || Usage::test_only(attrs),
            ..Default::default()
        };
        let tokens = node.to_token_stream();
        let mut generic_bindings = BTreeSet::new();
        let mut generic_parameters = Vec::new();
        let mut plugin_parameters = Vec::new();
        let mut component_bindings = BTreeMap::new();
        let mut plugin = false;
        let mut plugin_path = None;
        let mut parameter_path = None;
        if let Ok(file) = syn::parse2::<syn::File>(tokens.clone()) {
            references.visit_file(&file);
            for item in &file.items {
                if let Item::Impl(implementation) = item {
                    if let Type::Path(owner) = implementation.self_ty.as_ref() {
                        plugin_parameters = References::arguments(&owner.path);
                    }
                    plugin_path = implementation.trait_.as_ref().map(|(_, path, _)| {
                        path.segments
                            .iter()
                            .map(|segment| segment.ident.unraw().to_string())
                            .collect::<Vec<_>>()
                            .join("::")
                    });
                    plugin = implementation.trait_.as_ref().is_some_and(|(_, path, _)| {
                        path.segments.last().is_some_and(|segment| {
                            matches!(segment.ident.to_string().as_str(), "Plugin" | "BevyPlugin")
                        })
                    });
                }
                let generics = match item {
                    Item::Struct(value) => &value.generics,
                    Item::Enum(value) => &value.generics,
                    Item::Type(value) => &value.generics,
                    Item::Fn(value) => &value.sig.generics,
                    Item::Impl(value) => &value.generics,
                    _ => continue,
                };
                for parameter in &generics.params {
                    match parameter {
                        syn::GenericParam::Type(value) => {
                            generic_bindings.insert(value.ident.unraw().to_string());
                            generic_parameters.push(value.ident.unraw().to_string());
                            for bound in &value.bounds {
                                let syn::TypeParamBound::Trait(bound) = bound else {
                                    continue;
                                };
                                if bound.path.segments.last().is_some_and(|segment| {
                                    matches!(
                                        segment.ident.to_string().as_str(),
                                        "Component" | "Resource" | "SystemParam"
                                    )
                                }) {
                                    let mut path = Vec::new();
                                    for segment in &bound.path.segments {
                                        path.push(segment.ident.unraw().to_string());
                                    }
                                    component_bindings
                                        .insert(value.ident.unraw().to_string(), path.join("::"));
                                }
                            }
                        }
                        syn::GenericParam::Const(value) => {
                            generic_bindings.insert(value.ident.unraw().to_string());
                            generic_parameters.push(value.ident.unraw().to_string());
                        }
                        syn::GenericParam::Lifetime(_) => {}
                    }
                }
            }
        }
        let mut field_names = References::default();
        for field in fields {
            field_names.visit_type(field);
        }
        let mut ecs = false;
        let mut parameter = false;
        let mut relation_target = None;
        let mut relation_source = None;
        let mut component_hooks = BTreeSet::new();
        let mut component_path = None;
        let mut derive_paths = BTreeSet::new();
        let mut required_components = BTreeSet::new();
        let mut contract_paths = BTreeSet::new();
        let test = Self::metadata(attrs, false)
            .iter()
            .any(Self::is_test_attribute);
        for attr in Self::metadata(attrs, true) {
            let mut attribute = Vec::new();
            for segment in &attr.path().segments {
                attribute.push(segment.ident.unraw().to_string());
            }
            contract_paths.insert(attribute.join("::"));
            if attr.path().is_ident("require")
                && let syn::Meta::List(list) = &attr
            {
                let parser =
                    syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
                if let Ok(inputs) = parser.parse2(list.tokens.clone()) {
                    for input in inputs {
                        let path = match input {
                            syn::Expr::Path(path) => path,
                            syn::Expr::Assign(value) => {
                                let syn::Expr::Path(path) = *value.left else {
                                    continue;
                                };
                                path
                            }
                            _ => continue,
                        };
                        required_components
                            .insert(path.path.to_token_stream().to_string().replace(' ', ""));
                    }
                }
            }
            if attr.path().is_ident("component")
                && let syn::Meta::List(list) = &attr
            {
                let parser =
                    syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
                if let Ok(items) = parser.parse2(list.tokens.clone()) {
                    for item in items {
                        let syn::Meta::NameValue(value) = item else {
                            continue;
                        };
                        if !value.path.get_ident().is_some_and(|name| {
                            matches!(
                                name.to_string().as_str(),
                                "on_add"
                                    | "on_insert"
                                    | "on_discard"
                                    | "on_replace"
                                    | "on_remove"
                                    | "on_despawn"
                            )
                        }) {
                            continue;
                        }
                        let callback = match value.value {
                            syn::Expr::Path(callback) => callback,
                            syn::Expr::Call(call) => {
                                let syn::Expr::Path(callback) = *call.func else {
                                    continue;
                                };
                                callback
                            }
                            _ => continue,
                        };
                        if callback.path.leading_colon.is_some() {
                            continue;
                        }
                        let mut path = Vec::new();
                        for segment in callback.path.segments {
                            path.push(segment.ident.unraw().to_string());
                        }
                        component_hooks.insert(path.join("::"));
                    }
                }
            }
            if (attr.path().is_ident("relationship") || attr.path().is_ident("relationship_target"))
                && let syn::Meta::List(list) = &attr
            {
                let parser =
                    syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
                if let Ok(items) = parser.parse2(list.tokens.clone()) {
                    for item in items {
                        let syn::Meta::NameValue(value) = item else {
                            continue;
                        };
                        let syn::Expr::Path(target) = value.value else {
                            continue;
                        };
                        let name = target.path.to_token_stream().to_string().replace(' ', "");
                        if attr.path().is_ident("relationship")
                            && value.path.is_ident("relationship_target")
                        {
                            relation_target = Some(name);
                        } else if attr.path().is_ident("relationship_target")
                            && value.path.is_ident("relationship")
                        {
                            relation_source = Some(name);
                        }
                    }
                }
            }
            if attr.path().is_ident("derive") {
                let syn::Meta::List(list) = attr else {
                    continue;
                };
                let parser =
                    syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated;
                let Ok(paths) = parser.parse2(list.tokens) else {
                    continue;
                };
                for path in paths {
                    derive_paths.insert(path.to_token_stream().to_string().replace(' ', ""));
                    if path
                        .segments
                        .last()
                        .is_some_and(|segment| segment.ident == "Component")
                    {
                        component_path = Some(path.to_token_stream().to_string().replace(' ', ""));
                    }
                    if path.segments.last().is_some_and(|segment| {
                        matches!(
                            segment.ident.to_string().as_str(),
                            "Component"
                                | "Resource"
                                | "Event"
                                | "EntityEvent"
                                | "Message"
                                | "Bundle"
                                | "SystemParam"
                                | "QueryData"
                                | "SystemSet"
                                | "States"
                                | "SubStates"
                                | "ComputedStates"
                        )
                    }) {
                        ecs = true;
                    }
                    if path.segments.last().is_some_and(|segment| {
                        matches!(
                            segment.ident.to_string().as_str(),
                            "SystemParam" | "QueryData"
                        )
                    }) {
                        parameter = true;
                        parameter_path = Some(
                            path.segments
                                .iter()
                                .map(|segment| segment.ident.unraw().to_string())
                                .collect::<Vec<_>>()
                                .join("::"),
                        );
                    }
                }
            }
        }
        let label = match kind {
            Kind::Struct => "struct",
            Kind::Enum => "enum",
            Kind::Alias => "alias",
            Kind::Trait => "trait",
            Kind::Impl => "impl",
            Kind::Function => "fn",
            Kind::Static => "static",
            Kind::Const => "const",
            Kind::Macro => "macro",
            Kind::Script => "script",
        };
        let base = format!("{}|{}|{label}:{name}", self.path, self.scope.join("::"));
        let mut key = base.clone();
        let mut ordinal = 2;
        while self.inventory.entries.contains_key(&key) {
            key = format!("{base}#{ordinal}");
            ordinal += 1;
        }
        let parsed_item = syn::parse2::<Item>(tokens.to_token_stream()).ok();
        let mut scoped = References {
            include_tests: true,
            scoped_registration: true,
            registration_production: self.production && !Usage::test_only(attrs),
            ..Default::default()
        };
        if let Some(item) = &parsed_item {
            scoped.visit_item(item);
        }
        let mut component_attributes = BTreeSet::new();
        if matches!(&parsed_item, Some(Item::Struct(value)) if matches!(value.fields, syn::Fields::Unit) && value.generics.params.is_empty())
        {
            for attribute in Self::metadata(attrs, true) {
                if matches!(attribute, syn::Meta::Path(_)) {
                    component_attributes.insert(
                        attribute
                            .path()
                            .to_token_stream()
                            .to_string()
                            .replace(' ', ""),
                    );
                }
            }
        }
        let is_routable = derive_paths
            .iter()
            .any(|path| path.rsplit("::").next() == Some("Routable"));
        let declaration = Declaration {
            registrations: scoped.registrations,
            generic_traits: parsed_item
                .as_ref()
                .map(Declaration::generic_traits)
                .unwrap_or_default(),
            syntax: parsed_item.clone(),
            bundle_options: match &parsed_item {
                Some(Item::Struct(value)) => {
                    Declaration::bundle_attributes(&value.attrs, &value.fields)
                }
                _ => None,
            },
            bundle_derive: None,
            key: key.clone(),
            path: self.path.into(),
            namespace: self.inventory.namespace(self.path, &self.scope).0,
            name,
            kind,
            fingerprint: Declaration::fingerprint(&tokens.to_string()),
            enum_shape: match &parsed_item {
                Some(Item::Enum(value)) => Some(EnumShape::of(value)),
                _ => None,
            },
            bodies: BodyShape::items(&key, parsed_item.as_ref()),
            ecs,
            syntax_ecs: ecs,
            parameter,
            plugin,
            plugin_path,
            parameter_path,
            plugin_children: references.plugins,
            plugin_arguments: references.plugin_arguments,
            system_arguments: references.system_arguments,
            registered_systems: references.registered_systems,
            field_types: match &parsed_item {
                Some(Item::Struct(value)) => value
                    .fields
                    .iter()
                    .filter(|field| !Usage::test_only(&field.attrs))
                    .map(|field| field.ty.clone())
                    .collect(),
                Some(Item::Enum(value)) => value
                    .variants
                    .iter()
                    .filter(|variant| !Usage::test_only(&variant.attrs))
                    .flat_map(|variant| variant.fields.iter())
                    .filter(|field| !Usage::test_only(&field.attrs))
                    .map(|field| field.ty.clone())
                    .collect(),
                Some(Item::Type(value)) => vec![*value.ty.clone()],
                Some(Item::Fn(value)) => value
                    .sig
                    .inputs
                    .iter()
                    .filter_map(|argument| match argument {
                        syn::FnArg::Typed(value) if !Usage::test_only(&value.attrs) => {
                            Some(value.ty.as_ref().clone())
                        }
                        _ => None,
                    })
                    .collect(),
                _ => fields.to_vec(),
            },
            implemented_trait: match &parsed_item {
                Some(Item::Impl(value)) => value
                    .trait_
                    .as_ref()
                    .map(|(_, path, _)| References::path(path)),
                _ => None,
            },
            implemented_type: match &parsed_item {
                Some(Item::Impl(value)) => Some(*value.self_ty.clone()),
                _ => None,
            },
            associated_types: match &parsed_item {
                Some(Item::Impl(value)) => value
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        syn::ImplItem::Type(value) if !Usage::test_only(&value.attrs) => {
                            Some((value.ident.to_string(), value.ty.clone()))
                        }
                        _ => None,
                    })
                    .collect(),
                _ => BTreeMap::new(),
            },
            relation_target,
            relation_source,
            declared_hooks: component_hooks.clone(),
            component_hooks,
            component_path,
            derive_paths,
            required_components,
            contract: false,
            contract_paths,
            component_attributes,
            projection: false,
            test,
            production: self.production && !Usage::test_only(attrs),
            private: false,
            has_fields: !fields.is_empty(),
            unit_mutex: fields.len() == 1 && Declaration::unit_mutex(&fields[0]),
            owner,
            reference_paths: references.paths,
            included_sources: references.included_sources,
            page_inputs: references.page_inputs,
            page_components: references.page_components,
            page_input_errors: references.page_input_errors,
            launch_components: references.launch_components,
            routable_components: {
                let mut routable = references.routable_components;
                if let Some(Item::Enum(value)) = &parsed_item
                    && is_routable
                {
                    for variant in &value.variants {
                        routable.insert(variant.ident.to_string());
                    }
                }
                routable
            },
            inventory_inputs: references.inventory_inputs,
            native_class: match &parsed_item {
                Some(Item::Macro(item)) => References::native_class_ivars(item.mac.tokens.clone())
                    .map(|ivars| (References::path(&item.mac.path), ivars)),
                _ => None,
            },
            dom_mounts: references.dom_mounts,
            rendered: references.rendered,
            renderer: matches!(kind, Kind::Function)
                && Self::metadata(attrs, true)
                    .iter()
                    .any(|attribute| attribute.path().is_ident("component")),
            fields: field_names.names,
            field_paths: field_names.paths,
            generic_bindings,
            generic_parameters,
            plugin_parameters,
            component_bindings,
            local: references.local,
            dynamic: references.dynamic,
            opaque: references.opaque,
            query_options: match &parsed_item {
                Some(Item::Struct(value)) => Declaration::query_attributes(&value.attrs),
                _ => None,
            },
            query_derive: None,
            generated_query: None,
        };
        if matches!(
            kind,
            Kind::Struct | Kind::Enum | Kind::Alias | Kind::Trait | Kind::Const | Kind::Static
        ) {
            self.inventory.roots.insert(
                declaration
                    .namespace
                    .split("::")
                    .next()
                    .unwrap()
                    .to_string(),
            );
            self.inventory
                .symbols
                .entry(format!("{}::{}", declaration.namespace, declaration.name))
                .or_default()
                .push(key.clone());
            if !matches!(kind, Kind::Const) {
                self.inventory
                    .names
                    .entry(declaration.name.clone())
                    .or_default()
                    .push(key.clone());
            }
        }
        if matches!(kind, Kind::Function) {
            self.inventory
                .functions
                .entry(format!("{}::{}", declaration.namespace, declaration.name))
                .or_default()
                .push(key.clone());
        }
        self.inventory.entries.insert(key, declaration);
    }
}

impl<'ast> Visit<'ast> for Declarations<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        match item {
            Item::ExternCrate(value) => {
                let name = value.rename.as_ref().map_or(&value.ident, |(_, name)| name);
                self.inventory
                    .imports
                    .entry(self.inventory.namespace(self.path, &self.scope).0)
                    .or_default()
                    .bind_alias(name.unraw().to_string(), value.ident.unraw().to_string());
            }
            Item::Use(value)
                if !self
                    .scope
                    .iter()
                    .any(|scope| scope.starts_with("fn ") || scope.starts_with("impl ")) =>
            {
                let namespace = self.inventory.namespace(self.path, &self.scope).0;
                let is_pub = !matches!(value.vis, syn::Visibility::Inherited);
                self.inventory
                    .imports
                    .entry(namespace)
                    .or_default()
                    .add_with_vis(&value.tree, "", is_pub);
            }
            Item::Struct(value) => {
                let mut fields = Vec::new();
                for field in &value.fields {
                    if !Usage::test_only(&field.attrs) {
                        fields.push(field.ty.clone());
                    }
                }
                self.add(
                    value.ident.to_string(),
                    Kind::Struct,
                    value,
                    &value.attrs,
                    &fields,
                    None,
                );
            }
            Item::Enum(value) => {
                let mut fields = Vec::new();
                for variant in &value.variants {
                    if !Usage::test_only(&variant.attrs) {
                        for field in &variant.fields {
                            if !Usage::test_only(&field.attrs) {
                                fields.push(field.ty.clone());
                            }
                        }
                    }
                }
                self.add(
                    value.ident.to_string(),
                    Kind::Enum,
                    value,
                    &value.attrs,
                    &fields,
                    None,
                );
            }
            Item::Type(value) => self.add(
                value.ident.to_string(),
                Kind::Alias,
                value,
                &value.attrs,
                &[*value.ty.clone()],
                None,
            ),
            Item::Trait(value) => self.add(
                value.ident.to_string(),
                Kind::Trait,
                value,
                &value.attrs,
                &[],
                None,
            ),
            Item::Static(value) => self.add(
                value.ident.to_string(),
                Kind::Static,
                value,
                &value.attrs,
                &[*value.ty.clone()],
                None,
            ),
            Item::Const(value) => {
                let name = if value.ident == "_" {
                    format!("_{}", value.expr.to_token_stream())
                } else {
                    value.ident.to_string()
                };
                self.add(name, Kind::Const, value, &value.attrs, &[], None);
            }
            Item::Macro(value) => self.add(
                value.ident.as_ref().map_or_else(
                    || value.mac.path.to_token_stream().to_string(),
                    ToString::to_string,
                ),
                Kind::Macro,
                value,
                &value.attrs,
                &[],
                None,
            ),
            Item::Fn(value) => {
                let mut fields = Vec::new();
                for argument in &value.sig.inputs {
                    if let syn::FnArg::Typed(argument) = argument
                        && !Usage::test_only(&argument.attrs)
                    {
                        fields.push(*argument.ty.clone());
                    }
                }
                self.add(
                    value.sig.ident.to_string(),
                    Kind::Function,
                    value,
                    &value.attrs,
                    &fields,
                    None,
                );
                let namespace = self.inventory.namespace(self.path, &self.scope).0;
                let symbol = format!("{namespace}::{}", value.sig.ident);
                let key = self.inventory.functions[&symbol].last().unwrap();
                self.inventory.entries.get_mut(key).unwrap().private =
                    matches!(value.vis, syn::Visibility::Inherited);
                self.scope.push(format!("fn {}", value.sig.ident));
                visit::visit_item(self, item);
                self.scope.pop();
                return;
            }
            Item::Impl(value) => {
                let owner = value.self_ty.to_token_stream().to_string();
                let name = match &value.trait_ {
                    Some((_, path, _)) => format!("{} for {owner}", path.to_token_stream()),
                    None => owner.clone(),
                };
                let owner = match value.self_ty.as_ref() {
                    Type::Path(path) if path.qself.is_none() => {
                        let mut segments = Vec::with_capacity(path.path.segments.len());
                        for segment in &path.path.segments {
                            segments.push(segment.ident.unraw().to_string());
                        }
                        Some(segments.join("::"))
                    }
                    _ => None,
                };
                self.add(name.clone(), Kind::Impl, value, &value.attrs, &[], owner);
                self.scope.push(format!("impl {name}"));
                visit::visit_item(self, item);
                self.scope.pop();
                return;
            }
            Item::Mod(value) => {
                let previous = self.production;
                self.production &= !Usage::test_only(&value.attrs);
                if value
                    .attrs
                    .iter()
                    .any(|attribute| Self::path_override(&attribute.meta))
                {
                    self.inventory
                        .imports
                        .entry(self.inventory.namespace(self.path, &self.scope).0)
                        .or_default()
                        .opaque_modules
                        .insert(value.ident.unraw().to_string());
                }
                let namespace = self.inventory.namespace(self.path, &self.scope).0;
                let name = value.ident.unraw().to_string();
                if value.content.is_none()
                    && !value
                        .attrs
                        .iter()
                        .any(|attribute| Self::path_override(&attribute.meta))
                {
                    let file = Path::new(self.path);
                    let mut directory = file.parent().unwrap().to_path_buf();
                    let crate_root =
                        match file.components().position(|part| part.as_os_str() == "src") {
                            Some(root) => {
                                let relative = file
                                    .components()
                                    .skip(root + 1)
                                    .map(|part| part.as_os_str())
                                    .collect::<Vec<_>>();
                                match relative.as_slice() {
                                    [name] => *name == "lib.rs" || *name == "main.rs",
                                    [bin, _] => *bin == "bin",
                                    [bin, _, name] => *bin == "bin" && *name == "main.rs",
                                    _ => false,
                                }
                            }
                            None => false,
                        };
                    let crate_root = crate_root
                        && self.inventory.namespace(self.path, &[]).0
                            == Namespace::of(self.path, &[]).0;
                    let module_root =
                        file.file_name().is_some_and(|name| name == "mod.rs") || crate_root;
                    if !module_root {
                        directory.push(file.file_stem().unwrap());
                    }
                    for scope in &self.scope {
                        if let Ok(name) = syn::parse_str::<syn::Ident>(scope) {
                            directory.push(name.unraw().to_string());
                        }
                    }
                    let paths = [
                        directory.join(format!("{name}.rs")),
                        directory.join(&name).join("mod.rs"),
                    ]
                    .into_iter()
                    .map(|path| path.to_str().unwrap().to_string())
                    .collect::<Vec<_>>();
                    for path in &paths {
                        self.inventory
                            .module_namespaces
                            .entry(path.clone())
                            .or_default()
                            .insert(format!("{namespace}::{name}"));
                    }
                    self.inventory
                        .imports
                        .entry(namespace.clone())
                        .or_default()
                        .module_sources
                        .insert(name.clone(), paths);
                }
                self.inventory
                    .imports
                    .entry(namespace)
                    .or_default()
                    .modules
                    .insert(name);
                self.scope.push(value.ident.to_string());
                self.inventory
                    .imports
                    .entry(self.inventory.namespace(self.path, &self.scope).0)
                    .or_default();
                visit::visit_item(self, item);
                self.scope.pop();
                self.production = previous;
                return;
            }
            _ => {}
        }
        visit::visit_item(self, item);
    }
}
