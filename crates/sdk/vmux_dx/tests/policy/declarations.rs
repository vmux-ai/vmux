use std::collections::BTreeSet;
use std::path::Path;

use quote::ToTokens;
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, Ident, Item, Meta, Path as SynPath, Token, Visibility};

use super::{BodyShape, Configuration, Declaration, Declarations, Kind, Namespace, Usage};

impl Declaration {
    pub(super) fn query_attributes(attributes: &[Attribute]) -> Option<bool> {
        let mut mutable = false;
        for attribute in Declarations::metadata(attributes, false) {
            if !attribute.path().is_ident("query_data") {
                continue;
            }
            let Meta::List(list) = attribute else {
                return None;
            };
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            for option in parser.parse2(list.tokens).ok()? {
                match option {
                    Meta::Path(path) if path.is_ident("mutable") => mutable = true,
                    Meta::List(list) if list.path.is_ident("derive") => {
                        let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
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

    pub(super) fn fingerprint(source: &str) -> String {
        let mut hash = 0xcbf29ce484222325u64;
        for byte in source.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        format!("{hash:016x}")
    }
}

impl Declarations<'_> {
    pub(super) fn is_test_attribute(meta: &Meta) -> bool {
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

    pub(super) fn metadata(attributes: &[Attribute], possible: bool) -> Vec<Meta> {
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
            let Meta::List(list) = meta else {
                continue;
            };
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            let Ok(items) = parser.parse2(list.tokens) else {
                continue;
            };
            let Some(condition) = items.first() else {
                continue;
            };
            let Ok(expression) = syn::parse2::<Expr>(condition.to_token_stream()) else {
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

    fn path_override(meta: &Meta) -> bool {
        if meta.path().segments.len() == 1 && meta.path().segments[0].ident.unraw() == "path" {
            return true;
        }
        let Meta::List(list) = meta else {
            return false;
        };
        if list.path.segments.len() != 1 || list.path.segments[0].ident.unraw() != "cfg_attr" {
            return false;
        }
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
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

    fn add(&mut self, name: String, kind: Kind, item: &Item, attrs: &[Attribute]) {
        let plugin_path = match item {
            Item::Impl(implementation) => implementation.trait_.as_ref().map(|(_, path, _)| {
                path.segments
                    .iter()
                    .map(|segment| segment.ident.unraw().to_string())
                    .collect::<Vec<_>>()
                    .join("::")
            }),
            _ => None,
        };
        let mut derive_paths = BTreeSet::new();
        let mut contract_paths = BTreeSet::new();
        let test = Self::metadata(attrs, false)
            .iter()
            .any(Self::is_test_attribute);
        let expanded_attrs = Self::metadata(attrs, true);
        let is_proc_macro_attribute = expanded_attrs
            .iter()
            .any(|attr| attr.path().is_ident("proc_macro_attribute"));
        for attr in &expanded_attrs {
            let mut attribute = Vec::new();
            for segment in &attr.path().segments {
                attribute.push(segment.ident.unraw().to_string());
            }
            contract_paths.insert(attribute.join("::"));
            if attr.path().is_ident("derive") {
                let Meta::List(list) = attr else {
                    continue;
                };
                let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
                let Ok(paths) = parser.parse2(list.tokens.clone()) else {
                    continue;
                };
                for path in paths {
                    derive_paths.insert(path.to_token_stream().to_string().replace(' ', ""));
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
        };
        let base = format!("{}|{}|{label}:{name}", self.path, self.scope.join("::"));
        let mut key = base.clone();
        let mut ordinal = 2;
        while self.inventory.entries.contains_key(&key) {
            key = format!("{base}#{ordinal}");
            ordinal += 1;
        }
        let syntax = matches!(kind, Kind::Struct).then(|| item.clone());
        let declaration = Declaration {
            syntax,
            key: key.clone(),
            path: self.path.into(),
            namespace: self.inventory.namespace(self.path, &self.scope).0,
            name,
            kind,
            bodies: BodyShape::items(&key, Some(item)),
            plugin_path,
            derive_paths,
            contract_paths,
            test,
            production: self.production && !Usage::test_only(attrs),
            renderer: matches!(kind, Kind::Function)
                && expanded_attrs
                    .iter()
                    .any(|attribute| attribute.path().is_ident("component")),
            query_options: match item {
                Item::Struct(value) => Declaration::query_attributes(&value.attrs),
                _ => None,
            },
            is_proc_macro_attribute,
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
                let is_pub = !matches!(value.vis, Visibility::Inherited);
                self.inventory
                    .imports
                    .entry(namespace)
                    .or_default()
                    .add_with_vis(&value.tree, "", is_pub);
            }
            Item::Struct(value) => {
                self.add(value.ident.to_string(), Kind::Struct, item, &value.attrs);
            }
            Item::Enum(value) => {
                self.add(value.ident.to_string(), Kind::Enum, item, &value.attrs);
            }
            Item::Type(value) => {
                self.add(value.ident.to_string(), Kind::Alias, item, &value.attrs);
            }
            Item::Trait(value) => {
                self.add(value.ident.to_string(), Kind::Trait, item, &value.attrs);
            }
            Item::Static(value) => {
                self.add(value.ident.to_string(), Kind::Static, item, &value.attrs);
            }
            Item::Const(value) => {
                let name = if value.ident == "_" {
                    format!("_{}", value.expr.to_token_stream())
                } else {
                    value.ident.to_string()
                };
                self.add(name, Kind::Const, item, &value.attrs);
            }
            Item::Macro(value) => self.add(
                value.ident.as_ref().map_or_else(
                    || value.mac.path.to_token_stream().to_string(),
                    ToString::to_string,
                ),
                Kind::Macro,
                item,
                &value.attrs,
            ),
            Item::Fn(value) => {
                self.add(
                    value.sig.ident.to_string(),
                    Kind::Function,
                    item,
                    &value.attrs,
                );
                self.scope.push(format!("fn {}", value.sig.ident));
                visit::visit_item(self, item);
                self.scope.pop();
                return;
            }
            Item::Impl(value) => {
                let owner = value.self_ty.to_token_stream().to_string();
                let name = match &value.trait_ {
                    Some((_, path, _)) => format!("{} for {owner}", path.to_token_stream()),
                    None => owner,
                };
                self.add(name.clone(), Kind::Impl, item, &value.attrs);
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
                        if let Ok(name) = syn::parse_str::<Ident>(scope) {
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
