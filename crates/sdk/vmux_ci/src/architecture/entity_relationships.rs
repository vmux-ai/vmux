use std::collections::BTreeSet;
use std::path::Path;

use syn::{Attribute, GenericArgument, Item, ItemStruct, PathArguments, Type};

use crate::Result;

use super::scope::PathScope;
use super::spec::{EntityRelationshipRule, LayerSpec};
use super::syntax::{CfgTestCheck, DeriveCheck};
use super::walk::WorkspaceWalker;

const DEFAULT_FIELD_SUFFIXES: &[&str] = &["_id"];
const DEFAULT_TYPE_NAMES: &[&str] = &["String", "str", "Uuid"];
const DEFAULT_EXEMPT_DERIVES: &[&str] = &["Serialize", "Deserialize"];

pub struct EntityRelationshipsScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    rule: &'a EntityRelationshipRule,
}

impl<'a> EntityRelationshipsScanner<'a> {
    pub fn new(
        root: &'a Path,
        layers: &'a LayerSpec,
        rule: &'a EntityRelationshipRule,
    ) -> Result<Self> {
        let scope = PathScope::new(layers, &rule.crate_globs, &rule.layers, &rule.exclude_globs)?;
        Ok(Self { root, scope, rule })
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
        let mut auditor = StructForeignKeyAuditor {
            rel_path,
            rule: self.rule,
            sites: &mut sites,
        };
        auditor.audit_items(&file.items);
        sites
    }
}

struct StructForeignKeyAuditor<'a> {
    rel_path: &'a str,
    rule: &'a EntityRelationshipRule,
    sites: &'a mut BTreeSet<String>,
}

impl StructForeignKeyAuditor<'_> {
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
        if !DeriveCheck(&item_struct.attrs).derives_any(&["Component"]) {
            return;
        }
        if self.is_exempt_struct(&item_struct.attrs) {
            return;
        }
        let matcher = ForeignKeyFieldMatcher(self.rule);
        let struct_name = item_struct.ident.to_string();
        for field in &item_struct.fields {
            if CfgTestCheck(&field.attrs).is_test_only() {
                continue;
            }
            let Some(ident) = &field.ident else {
                continue;
            };
            let field_name = ident.to_string();
            if matcher.matches_field_name(&field_name) && matcher.matches_forbidden_type(&field.ty)
            {
                self.sites
                    .insert(format!("{}|{struct_name}|{field_name}", self.rel_path));
            }
        }
    }

    fn is_exempt_struct(&self, attrs: &[Attribute]) -> bool {
        let check = DeriveCheck(attrs);
        if self.rule.exempt_derives.is_empty() {
            check.derives_any(DEFAULT_EXEMPT_DERIVES)
        } else {
            let targets: Vec<&str> = self
                .rule
                .exempt_derives
                .iter()
                .map(String::as_str)
                .collect();
            check.derives_any(&targets)
        }
    }
}

struct ForeignKeyFieldMatcher<'a>(&'a EntityRelationshipRule);

impl ForeignKeyFieldMatcher<'_> {
    fn matches_field_name(&self, field_name: &str) -> bool {
        if self.0.forbidden_field_names.is_empty() && self.0.forbidden_field_suffixes.is_empty() {
            return DEFAULT_FIELD_SUFFIXES
                .iter()
                .any(|suffix| field_name.ends_with(suffix));
        }
        self.0
            .forbidden_field_names
            .iter()
            .any(|name| name == field_name)
            || self
                .0
                .forbidden_field_suffixes
                .iter()
                .any(|suffix| field_name.ends_with(suffix))
    }

    fn matches_forbidden_type(&self, ty: &Type) -> bool {
        match ty {
            Type::Path(type_path) => {
                let Some(segment) = type_path.path.segments.last() else {
                    return false;
                };
                let ident = segment.ident.to_string();
                if self.is_forbidden_type_ident(&ident) {
                    return true;
                }
                if let PathArguments::AngleBracketed(args) = &segment.arguments {
                    for arg in &args.args {
                        if let GenericArgument::Type(inner) = arg
                            && self.matches_forbidden_type(inner)
                        {
                            return true;
                        }
                    }
                }
                false
            }
            Type::Tuple(tuple) => tuple.elems.iter().any(|el| self.matches_forbidden_type(el)),
            Type::Array(array) => self.matches_forbidden_type(&array.elem),
            Type::Slice(slice) => self.matches_forbidden_type(&slice.elem),
            Type::Reference(reference) => self.matches_forbidden_type(&reference.elem),
            Type::Paren(paren) => self.matches_forbidden_type(&paren.elem),
            Type::Group(group) => self.matches_forbidden_type(&group.elem),
            _ => false,
        }
    }

    fn is_forbidden_type_ident(&self, ident: &str) -> bool {
        if self.0.forbidden_type_names.is_empty() {
            DEFAULT_TYPE_NAMES.contains(&ident)
        } else {
            self.0.forbidden_type_names.iter().any(|name| name == ident)
        }
    }
}
