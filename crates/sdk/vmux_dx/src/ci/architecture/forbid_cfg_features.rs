use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

#[cfg(any(feature = "ci-syntax", test))]
use syn::parse::Parser;
#[cfg(any(feature = "ci-syntax", test))]
use syn::punctuated::Punctuated;
#[cfg(any(feature = "ci-syntax", test))]
use syn::visit::{self, Visit};
#[cfg(any(feature = "ci-syntax", test))]
use syn::{
    Arm, Attribute, Expr, ExprLit, Field, ImplItem, Item, Lit, Macro, Meta, Stmt, Token, TraitItem,
    Variant,
};

use crate::Result;

use super::scope::PathScopeMatch;
use super::spec::{ForbidCfgFeaturesRule, LayerSpec, PathScope};
#[cfg(any(feature = "ci-syntax", test))]
use super::syntax::{CfgTestCheck, ImplItemAttrs, ItemAttrs};
use super::walk::{RelativePath, WorkspaceWalker};

pub struct ForbidCfgFeaturesScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    rule: &'a ForbidCfgFeaturesRule,
}

impl<'a> TryFrom<(&'a Path, &'a LayerSpec, &'a ForbidCfgFeaturesRule)>
    for ForbidCfgFeaturesScanner<'a>
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, layers, rule): (&'a Path, &'a LayerSpec, &'a ForbidCfgFeaturesRule),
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

impl TryFrom<&ForbidCfgFeaturesScanner<'_>> for BTreeMap<String, usize> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(scanner: &ForbidCfgFeaturesScanner<'_>) -> Result<Self> {
        let mut counts = BTreeMap::new();
        if scanner.rule.check_manifests || !scanner.rule.check_sources {
            for path in Vec::<PathBuf>::from(WorkspaceWalker::Manifests(scanner.root)) {
                let rel = String::from(RelativePath(scanner.root, &path));
                if !bool::from(PathScopeMatch(&scanner.scope, &rel)) {
                    continue;
                }
                let Ok(content) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                    &path,
                    16 * 1024 * 1024,
                ) else {
                    continue;
                };
                if bool::from(ManifestFeatureChecker {
                    forbid_features: &scanner.rule.forbid_features,
                    content: &content,
                }) {
                    counts.insert(rel, 1);
                }
            }
        }
        if scanner.rule.check_sources || !scanner.rule.check_manifests {
            #[cfg(any(feature = "ci-syntax", test))]
            {
                let sources = Vec::<PathBuf>::from(WorkspaceWalker::ProductionSources {
                    dir: scanner.root,
                    skip_build_rs: false,
                });
                for path in sources {
                    let rel = String::from(RelativePath(scanner.root, &path));
                    if !bool::from(PathScopeMatch(&scanner.scope, &rel)) {
                        continue;
                    }
                    let Ok(source) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                        &path,
                        16 * 1024 * 1024,
                    ) else {
                        continue;
                    };
                    let Ok(file) = syn::parse_file(&source) else {
                        continue;
                    };
                    let mut visitor = FeatureCfgVisitor {
                        forbid_features: &scanner.rule.forbid_features,
                        count: 0,
                    };
                    visitor.visit_file(&file);
                    if visitor.count > 0 {
                        counts.insert(rel, visitor.count);
                    }
                }
            }
            #[cfg(not(any(feature = "ci-syntax", test)))]
            {
                return Err(
                    "ForbidCfgFeatures source scanning requires the `ci-syntax` feature on `vmux_dx`"
                        .into(),
                );
            }
        }
        Ok(counts)
    }
}

struct ManifestFeatureChecker<'a> {
    forbid_features: &'a [String],
    content: &'a str,
}

impl From<ManifestFeatureChecker<'_>> for bool {
    fn from(checker: ManifestFeatureChecker<'_>) -> Self {
        let Ok(table) = toml::from_str::<toml::Table>(checker.content) else {
            return false;
        };
        if let Some(features) = table.get("features").and_then(toml::Value::as_table) {
            for (name, value) in features {
                if checker.forbid_features.iter().any(|feat| feat == name) {
                    return true;
                }
                if value.as_array().is_some_and(|entries| {
                    entries.iter().any(|item| {
                        item.as_str().is_some_and(|spec| {
                            checker.forbid_features.iter().any(|feat| {
                                spec == feat
                                    || spec
                                        .rsplit_once('/')
                                        .is_some_and(|(_, suffix)| suffix == feat)
                            })
                        })
                    })
                }) {
                    return true;
                }
            }
        }
        let mut dep_tables = vec![&table];
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            dep_tables.extend(targets.values().filter_map(toml::Value::as_table));
        }
        for dep_table in dep_tables {
            for section_name in ["dependencies", "dev-dependencies", "build-dependencies"] {
                let Some(section) = dep_table.get(section_name).and_then(toml::Value::as_table)
                else {
                    continue;
                };
                for value in section.values() {
                    if value
                        .as_table()
                        .and_then(|dep| dep.get("features"))
                        .and_then(toml::Value::as_array)
                        .is_some_and(|features| {
                            features.iter().any(|entry| {
                                entry.as_str().is_some_and(|name| {
                                    checker.forbid_features.iter().any(|feat| feat == name)
                                })
                            })
                        })
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[cfg(any(feature = "ci-syntax", test))]
#[derive(Clone, Copy)]
enum FeatureMetaMatcher<'a> {
    Attr(&'a [String], &'a Meta),
    Meta(&'a [String], &'a Meta),
}

#[cfg(any(feature = "ci-syntax", test))]
impl From<FeatureMetaMatcher<'_>> for bool {
    fn from(matcher: FeatureMetaMatcher<'_>) -> Self {
        match matcher {
            FeatureMetaMatcher::Attr(forbid_features, meta) => {
                let Meta::List(list) = meta else {
                    return false;
                };
                let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
                let Ok(items) = parser.parse2(list.tokens.clone()) else {
                    return false;
                };
                if list.path.is_ident("cfg") {
                    return items
                        .iter()
                        .any(|item| bool::from(FeatureMetaMatcher::Meta(forbid_features, item)));
                }
                if list.path.is_ident("cfg_attr") {
                    let Some(condition) = items.first() else {
                        return false;
                    };
                    if bool::from(CfgTestCheck::MetaRequiresTest(condition)) {
                        return false;
                    }
                    return bool::from(FeatureMetaMatcher::Meta(forbid_features, condition))
                        || items.iter().skip(1).any(|item| {
                            bool::from(FeatureMetaMatcher::Attr(forbid_features, item))
                        });
                }
                false
            }
            FeatureMetaMatcher::Meta(forbid_features, meta) => match meta {
                Meta::NameValue(nv) => {
                    if !nv.path.is_ident("feature") {
                        return false;
                    }
                    matches!(
                        &nv.value,
                        Expr::Lit(ExprLit {
                            lit: Lit::Str(lit),
                            ..
                        }) if forbid_features.iter().any(|feat| lit.value() == *feat)
                    )
                }
                Meta::List(list) => {
                    if !list.path.is_ident("all")
                        && !list.path.is_ident("any")
                        && !list.path.is_ident("not")
                    {
                        return false;
                    }
                    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
                    let Ok(items) = parser.parse2(list.tokens.clone()) else {
                        return false;
                    };
                    items
                        .iter()
                        .any(|item| bool::from(FeatureMetaMatcher::Meta(forbid_features, item)))
                }
                Meta::Path(_) => false,
            },
        }
    }
}

#[cfg(any(feature = "ci-syntax", test))]
struct FeatureCfgVisitor<'a> {
    forbid_features: &'a [String],
    count: usize,
}

#[cfg(any(feature = "ci-syntax", test))]
impl<'ast> Visit<'ast> for FeatureCfgVisitor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        let attrs: &[Attribute] = ItemAttrs(item).into();
        if bool::from(CfgTestCheck::TestOnly(attrs)) || bool::from(CfgTestCheck::TestAttr(attrs)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs: &[Attribute] = ImplItemAttrs(item).into();
        if bool::from(CfgTestCheck::TestOnly(attrs)) || bool::from(CfgTestCheck::TestAttr(attrs)) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs: &[Attribute] = match item {
            TraitItem::Const(node) => &node.attrs,
            TraitItem::Fn(node) => &node.attrs,
            TraitItem::Type(node) => &node.attrs,
            TraitItem::Macro(node) => &node.attrs,
            _ => &[],
        };
        if bool::from(CfgTestCheck::TestOnly(attrs)) || bool::from(CfgTestCheck::TestAttr(attrs)) {
            return;
        }
        visit::visit_trait_item(self, item);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let attrs: &[Attribute] = match stmt {
            Stmt::Local(local) => local.attrs.as_slice(),
            Stmt::Macro(stmt_macro) => stmt_macro.attrs.as_slice(),
            Stmt::Expr(expr, _) => match expr {
                Expr::Block(node) => &node.attrs,
                Expr::Call(node) => &node.attrs,
                Expr::If(node) => &node.attrs,
                Expr::Loop(node) => &node.attrs,
                Expr::Macro(node) => &node.attrs,
                Expr::Match(node) => &node.attrs,
                Expr::MethodCall(node) => &node.attrs,
                Expr::Return(node) => &node.attrs,
                _ => &[],
            },
            Stmt::Item(_) => &[],
        };
        if bool::from(CfgTestCheck::TestOnly(attrs)) {
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_field(&mut self, field: &'ast Field) {
        if bool::from(CfgTestCheck::TestOnly(&field.attrs)) {
            return;
        }
        visit::visit_field(self, field);
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        if bool::from(CfgTestCheck::TestOnly(&variant.attrs)) {
            return;
        }
        visit::visit_variant(self, variant);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if bool::from(CfgTestCheck::TestOnly(&arm.attrs)) {
            return;
        }
        visit::visit_arm(self, arm);
    }

    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if bool::from(FeatureMetaMatcher::Attr(self.forbid_features, &attr.meta)) {
            self.count += 1;
        }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "cfg")
        {
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            if let Ok(items) = parser.parse2(mac.tokens.clone())
                && items
                    .iter()
                    .any(|item| bool::from(FeatureMetaMatcher::Meta(self.forbid_features, item)))
            {
                self.count += 1;
            }
        }
    }
}
