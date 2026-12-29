use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};

use syn::visit::Visit;
use syn::{GenericArgument, Item, PathArguments, Type};

use crate::Result;

use super::scope::{PathScope, PathScopeMatch};
use super::spec::{EntityRelationshipRule, LayerSpec};
use super::syntax::{CfgTestCheck, DeriveCheck};
use super::walk::{RelativePath, WorkspaceWalker};

const DEFAULT_FIELD_SUFFIXES: &[&str] = &["_id"];
const DEFAULT_TYPE_NAMES: &[&str] = &["String", "str", "Uuid"];
const DEFAULT_EXEMPT_DERIVES: &[&str] = &["Serialize", "Deserialize"];

pub struct EntityRelationshipsScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    rule: &'a EntityRelationshipRule,
}

impl<'a> TryFrom<(&'a Path, &'a LayerSpec, &'a EntityRelationshipRule)>
    for EntityRelationshipsScanner<'a>
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, layers, rule): (&'a Path, &'a LayerSpec, &'a EntityRelationshipRule),
    ) -> Result<Self> {
        let scope = PathScope::try_from((
            layers,
            rule.crate_globs.as_slice(),
            rule.layers.as_slice(),
            rule.exclude_globs.as_slice(),
        ))?;
        Ok(Self { root, scope, rule })
    }
}

impl From<&EntityRelationshipsScanner<'_>> for BTreeSet<String> {
    fn from(scanner: &EntityRelationshipsScanner<'_>) -> Self {
        let files = Vec::<PathBuf>::from(WorkspaceWalker::ProductionSources {
            dir: scanner.root,
            skip_build_rs: true,
        });
        let mut sites = BTreeSet::new();
        for path in files {
            let rel = String::from(RelativePath(scanner.root, &path));
            if !bool::from(PathScopeMatch(&scanner.scope, &rel)) {
                continue;
            }
            let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            else {
                continue;
            };
            let Ok(file) = syn::parse_file(&source) else {
                continue;
            };
            let mut auditor = StructForeignKeyAuditor {
                rel_path: &rel,
                rule: scanner.rule,
                sites: &mut sites,
            };
            auditor.visit_file(&file);
        }
        sites
    }
}

struct StructForeignKeyAuditor<'a> {
    rel_path: &'a str,
    rule: &'a EntityRelationshipRule,
    sites: &'a mut BTreeSet<String>,
}

impl<'ast> Visit<'ast> for StructForeignKeyAuditor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        match item {
            Item::Struct(item_struct)
                if !bool::from(CfgTestCheck::TestOnly(&item_struct.attrs)) =>
            {
                if !bool::from(DeriveCheck::Attrs(&item_struct.attrs, &["Component"])) {
                    return;
                }
                let is_exempt = if self.rule.exempt_derives.is_empty() {
                    bool::from(DeriveCheck::Attrs(
                        &item_struct.attrs,
                        DEFAULT_EXEMPT_DERIVES,
                    ))
                } else {
                    let targets: Vec<&str> = self
                        .rule
                        .exempt_derives
                        .iter()
                        .map(String::as_str)
                        .collect();
                    bool::from(DeriveCheck::Attrs(&item_struct.attrs, &targets))
                };
                if is_exempt {
                    return;
                }
                let struct_name = item_struct.ident.to_string();
                for field in &item_struct.fields {
                    if bool::from(CfgTestCheck::TestOnly(&field.attrs)) {
                        continue;
                    }
                    let Some(ident) = &field.ident else {
                        continue;
                    };
                    let field_name = ident.to_string();
                    let matches_name = if self.rule.forbidden_field_names.is_empty()
                        && self.rule.forbidden_field_suffixes.is_empty()
                    {
                        DEFAULT_FIELD_SUFFIXES
                            .iter()
                            .any(|suffix| field_name.ends_with(suffix))
                    } else {
                        self.rule
                            .forbidden_field_names
                            .iter()
                            .any(|name| name == &field_name)
                            || self
                                .rule
                                .forbidden_field_suffixes
                                .iter()
                                .any(|suffix| field_name.ends_with(suffix))
                    };
                    if matches_name && bool::from(ForeignKeyFieldMatcher(self.rule, &field.ty)) {
                        self.sites
                            .insert(format!("{}|{struct_name}|{field_name}", self.rel_path));
                    }
                }
            }
            Item::Mod(module) if !bool::from(CfgTestCheck::TestOnly(&module.attrs)) => {
                if let Some((_, nested)) = &module.content {
                    for child in nested {
                        self.visit_item(child);
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
struct ForeignKeyFieldMatcher<'a>(&'a EntityRelationshipRule, &'a Type);

impl From<ForeignKeyFieldMatcher<'_>> for bool {
    fn from(ForeignKeyFieldMatcher(rule, ty): ForeignKeyFieldMatcher<'_>) -> Self {
        match ty {
            Type::Path(type_path) => {
                let Some(segment) = type_path.path.segments.last() else {
                    return false;
                };
                let ident = segment.ident.to_string();
                let is_forbidden = if rule.forbidden_type_names.is_empty() {
                    DEFAULT_TYPE_NAMES.contains(&ident.as_str())
                } else {
                    rule.forbidden_type_names.iter().any(|name| name == &ident)
                };
                if is_forbidden {
                    return true;
                }
                if let PathArguments::AngleBracketed(args) = &segment.arguments {
                    for arg in &args.args {
                        if let GenericArgument::Type(inner) = arg
                            && bool::from(ForeignKeyFieldMatcher(rule, inner))
                        {
                            return true;
                        }
                    }
                }
                false
            }
            Type::Tuple(tuple) => tuple
                .elems
                .iter()
                .any(|el| bool::from(ForeignKeyFieldMatcher(rule, el))),
            Type::Array(array) => bool::from(ForeignKeyFieldMatcher(rule, &array.elem)),
            Type::Slice(slice) => bool::from(ForeignKeyFieldMatcher(rule, &slice.elem)),
            Type::Reference(reference) => bool::from(ForeignKeyFieldMatcher(rule, &reference.elem)),
            Type::Paren(paren) => bool::from(ForeignKeyFieldMatcher(rule, &paren.elem)),
            Type::Group(group) => bool::from(ForeignKeyFieldMatcher(rule, &group.elem)),
            _ => false,
        }
    }
}
