use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};

use syn::visit::Visit;
use syn::{GenericArgument, Item, PathArguments, Type};

use crate::Result;

use super::scope::{PathScope, PathScopeMatch};
use super::spec::{LayerSpec, ResourceHygieneRule};
use super::syntax::{CfgTestCheck, DeriveCheck};
use super::walk::{RelativePath, WorkspaceWalker};

pub struct ResourceHygieneScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    allowlist: &'a [String],
}

impl<'a> TryFrom<(&'a Path, &'a LayerSpec, &'a ResourceHygieneRule)>
    for ResourceHygieneScanner<'a>
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, layers, rule): (&'a Path, &'a LayerSpec, &'a ResourceHygieneRule),
    ) -> Result<Self> {
        let scope = PathScope::try_from((
            layers,
            rule.crate_globs.as_slice(),
            rule.layers.as_slice(),
            rule.exclude_globs.as_slice(),
        ))?;
        Ok(Self {
            root,
            scope,
            allowlist: &rule.allowlist,
        })
    }
}

impl From<&ResourceHygieneScanner<'_>> for BTreeSet<String> {
    fn from(scanner: &ResourceHygieneScanner<'_>) -> Self {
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
            let mut auditor = ResourceStructAuditor {
                rel_path: &rel,
                allowlist: scanner.allowlist,
                sites: &mut sites,
            };
            auditor.visit_file(&file);
        }
        sites
    }
}

struct ResourceStructAuditor<'a> {
    rel_path: &'a str,
    allowlist: &'a [String],
    sites: &'a mut BTreeSet<String>,
}

impl<'ast> Visit<'ast> for ResourceStructAuditor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        match item {
            Item::Struct(item_struct)
                if !bool::from(CfgTestCheck::TestOnly(&item_struct.attrs)) =>
            {
                if !bool::from(DeriveCheck::Attrs(&item_struct.attrs, &["Resource"])) {
                    return;
                }
                let has_bad_field = item_struct.fields.iter().any(|field| {
                    !bool::from(CfgTestCheck::TestOnly(&field.attrs))
                        && bool::from(EntityTypeCheck::Collection(&field.ty))
                });
                if !has_bad_field {
                    return;
                }
                let key = format!("{}|{}", self.rel_path, item_struct.ident);
                if !self.allowlist.iter().any(|allowed| allowed == &key) {
                    self.sites.insert(key);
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
enum EntityTypeCheck<'a> {
    Collection(&'a Type),
    Key(&'a Type),
}

impl From<EntityTypeCheck<'_>> for bool {
    fn from(check: EntityTypeCheck<'_>) -> Self {
        match check {
            EntityTypeCheck::Collection(ty) => match ty {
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
                        && bool::from(EntityTypeCheck::Key(key_ty))
                    {
                        return true;
                    }
                    if let PathArguments::AngleBracketed(args) = &segment.arguments {
                        for arg in &args.args {
                            if let GenericArgument::Type(inner) = arg
                                && bool::from(EntityTypeCheck::Collection(inner))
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
                    .any(|elem| bool::from(EntityTypeCheck::Collection(elem))),
                Type::Array(array) => bool::from(EntityTypeCheck::Collection(&array.elem)),
                Type::Slice(slice) => bool::from(EntityTypeCheck::Collection(&slice.elem)),
                Type::Reference(reference) => {
                    bool::from(EntityTypeCheck::Collection(&reference.elem))
                }
                Type::Paren(paren) => bool::from(EntityTypeCheck::Collection(&paren.elem)),
                Type::Group(group) => bool::from(EntityTypeCheck::Collection(&group.elem)),
                _ => false,
            },
            EntityTypeCheck::Key(ty) => match ty {
                Type::Path(type_path) => type_path
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "Entity"),
                Type::Tuple(tuple) => tuple
                    .elems
                    .iter()
                    .any(|elem| bool::from(EntityTypeCheck::Key(elem))),
                Type::Reference(reference) => bool::from(EntityTypeCheck::Key(&reference.elem)),
                Type::Paren(paren) => bool::from(EntityTypeCheck::Key(&paren.elem)),
                Type::Group(group) => bool::from(EntityTypeCheck::Key(&group.elem)),
                _ => false,
            },
        }
    }
}
