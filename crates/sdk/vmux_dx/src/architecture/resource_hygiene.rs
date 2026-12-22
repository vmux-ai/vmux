use std::collections::BTreeSet;
use std::path::Path;

use syn::{GenericArgument, Item, ItemStruct, PathArguments, Type};

use crate::Result;

use super::scope::PathScope;
use super::spec::{LayerSpec, ResourceHygieneRule};
use super::syntax::{CfgTestCheck, DeriveCheck};
use super::walk::WorkspaceWalker;

pub struct ResourceHygieneScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    allowlist: &'a [String],
}

impl<'a> ResourceHygieneScanner<'a> {
    pub fn new(
        root: &'a Path,
        layers: &'a LayerSpec,
        rule: &'a ResourceHygieneRule,
    ) -> Result<Self> {
        let scope = PathScope::new(layers, &rule.crate_globs, &rule.layers, &rule.exclude_globs)?;
        Ok(Self {
            root,
            scope,
            allowlist: &rule.allowlist,
        })
    }

    pub fn scan(&self) -> BTreeSet<String> {
        let files = WorkspaceWalker::new(self.root).collect_production_sources(self.root, true);
        let mut sites = BTreeSet::new();
        for path in files {
            let rel = WorkspaceWalker::new(self.root).rel_path(&path);
            if !self.scope.matches(&rel) {
                continue;
            }
            let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            else {
                continue;
            };
            sites.extend(self.scan_source(&rel, &source));
        }
        sites
    }

    pub fn scan_source(&self, rel_path: &str, source: &str) -> BTreeSet<String> {
        let Ok(file) = syn::parse_file(source) else {
            return BTreeSet::new();
        };
        let mut sites = BTreeSet::new();
        let mut auditor = ResourceStructAuditor {
            rel_path,
            allowlist: self.allowlist,
            sites: &mut sites,
        };
        auditor.audit_items(&file.items);
        sites
    }
}

struct ResourceStructAuditor<'a> {
    rel_path: &'a str,
    allowlist: &'a [String],
    sites: &'a mut BTreeSet<String>,
}

impl ResourceStructAuditor<'_> {
    fn audit_items(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Struct(item_struct) if !CfgTestCheck(&item_struct.attrs).is_test_only() => {
                    self.audit_struct(item_struct);
                }
                Item::Mod(module) if !CfgTestCheck(&module.attrs).is_test_only() => {
                    if let Some((_, nested)) = &module.content {
                        self.audit_items(nested);
                    }
                }
                _ => {}
            }
        }
    }

    fn audit_struct(&mut self, item_struct: &ItemStruct) {
        if !DeriveCheck(&item_struct.attrs).derives_any(&["Resource"]) {
            return;
        }
        let has_bad_field = item_struct.fields.iter().any(|field| {
            !CfgTestCheck(&field.attrs).is_test_only() && Self::has_entity_collection(&field.ty)
        });
        if !has_bad_field {
            return;
        }
        let key = format!("{}|{}", self.rel_path, item_struct.ident);
        if !self.allowlist.iter().any(|allowed| allowed == &key) {
            self.sites.insert(key);
        }
    }

    fn has_entity_collection(ty: &Type) -> bool {
        match ty {
            Type::Path(type_path) => {
                let Some(segment) = type_path.path.segments.last() else {
                    return false;
                };
                let ident = segment.ident.to_string();
                if matches!(ident.as_str(), "EntityHashMap" | "EntityHashSet") {
                    return true;
                }
                if matches!(
                    ident.as_str(),
                    "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet"
                ) && let PathArguments::AngleBracketed(args) = &segment.arguments
                    && let Some(GenericArgument::Type(key_ty)) = args.args.first()
                    && Self::key_contains_entity(key_ty)
                {
                    return true;
                }
                if let PathArguments::AngleBracketed(args) = &segment.arguments {
                    for arg in &args.args {
                        if let GenericArgument::Type(inner) = arg
                            && Self::has_entity_collection(inner)
                        {
                            return true;
                        }
                    }
                }
                false
            }
            Type::Tuple(tuple) => tuple.elems.iter().any(Self::has_entity_collection),
            Type::Array(array) => Self::has_entity_collection(&array.elem),
            Type::Slice(slice) => Self::has_entity_collection(&slice.elem),
            Type::Reference(reference) => Self::has_entity_collection(&reference.elem),
            Type::Paren(paren) => Self::has_entity_collection(&paren.elem),
            Type::Group(group) => Self::has_entity_collection(&group.elem),
            _ => false,
        }
    }

    fn key_contains_entity(ty: &Type) -> bool {
        match ty {
            Type::Path(type_path) => type_path
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "Entity"),
            Type::Tuple(tuple) => tuple.elems.iter().any(Self::key_contains_entity),
            Type::Reference(reference) => Self::key_contains_entity(&reference.elem),
            Type::Paren(paren) => Self::key_contains_entity(&paren.elem),
            Type::Group(group) => Self::key_contains_entity(&group.elem),
            _ => false,
        }
    }
}
