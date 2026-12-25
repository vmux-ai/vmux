use std::collections::BTreeMap;
use std::path::Path;

#[cfg(any(feature = "ci-syntax", test))]
use syn::parse::Parser;
#[cfg(any(feature = "ci-syntax", test))]
use syn::punctuated::Punctuated;
#[cfg(any(feature = "ci-syntax", test))]
use syn::visit::{self, Visit};
#[cfg(any(feature = "ci-syntax", test))]
use syn::{
    Arm, Attribute, Expr, ExprLit, Field, File, ImplItem, Item, Lit, Macro, Meta, Stmt, Token,
    TraitItem, Variant,
};

use crate::Result;

use super::spec::{ForbidCfgFeaturesRule, LayerSpec, PathScope};
#[cfg(any(feature = "ci-syntax", test))]
use super::syntax::CfgTestCheck;
use super::walk::WorkspaceWalker;

pub struct ForbidCfgFeaturesScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    rule: &'a ForbidCfgFeaturesRule,
}

impl<'a> ForbidCfgFeaturesScanner<'a> {
    pub fn new(
        root: &'a Path,
        layers: &'a LayerSpec,
        rule: &'a ForbidCfgFeaturesRule,
    ) -> Result<Self> {
        let scope = PathScope::new(layers, &rule.crate_globs, &rule.layers, &rule.exclude_globs)?;
        Ok(Self { root, scope, rule })
    }

    pub fn scan(&self) -> Result<BTreeMap<String, usize>> {
        let mut counts = BTreeMap::new();
        if self.rule.checks_manifests() {
            let manifests = WorkspaceWalker::new(self.root).collect_manifests();
            for path in manifests {
                let rel = WorkspaceWalker::new(self.root).rel_path(&path);
                if !self.scope.matches(&rel) {
                    continue;
                }
                let Ok(content) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                    &path,
                    16 * 1024 * 1024,
                ) else {
                    continue;
                };
                if self.scan_manifest(&content) {
                    counts.insert(rel, 1);
                }
            }
        }
        if self.rule.checks_sources() {
            self.scan_workspace_sources(&mut counts)?;
        }
        Ok(counts)
    }

    pub fn scan_manifest(&self, content: &str) -> bool {
        let checker = ManifestFeatureChecker {
            forbid_features: &self.rule.forbid_features,
            include_auxiliary_deps: true,
        };
        checker.enables_forbidden_feature(content)
    }

    #[cfg(any(feature = "ci-syntax", test))]
    pub fn scan_source(&self, source: &str) -> usize {
        let Ok(file) = syn::parse_file(source) else {
            return 0;
        };
        self.count_file_cfgs(&file)
    }

    #[cfg(any(feature = "ci-syntax", test))]
    fn scan_workspace_sources(&self, counts: &mut BTreeMap<String, usize>) -> Result<()> {
        let sources = WorkspaceWalker::new(self.root).collect_production_sources(self.root, false);
        for path in sources {
            let rel = WorkspaceWalker::new(self.root).rel_path(&path);
            if !self.scope.matches(&rel) {
                continue;
            }
            let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            else {
                continue;
            };
            let count = self.scan_source(&source);
            if count > 0 {
                counts.insert(rel, count);
            }
        }
        Ok(())
    }

    #[cfg(not(any(feature = "ci-syntax", test)))]
    fn scan_workspace_sources(&self, _counts: &mut BTreeMap<String, usize>) -> Result<()> {
        Err(
            "ForbidCfgFeatures source scanning requires the `ci-syntax` feature on `vmux_ci`"
                .into(),
        )
    }

    #[cfg(any(feature = "ci-syntax", test))]
    fn count_file_cfgs(&self, file: &File) -> usize {
        let mut visitor = FeatureCfgVisitor {
            forbid_features: &self.rule.forbid_features,
            count: 0,
        };
        visitor.visit_file(file);
        visitor.count
    }
}

struct ManifestFeatureChecker<'a> {
    forbid_features: &'a [String],
    include_auxiliary_deps: bool,
}

impl ManifestFeatureChecker<'_> {
    fn enables_forbidden_feature(&self, content: &str) -> bool {
        let Ok(table) = toml::from_str::<toml::Table>(content) else {
            return false;
        };
        if let Some(features) = table.get("features").and_then(toml::Value::as_table) {
            for (name, value) in features {
                if self.matches_feature_name(name) {
                    return true;
                }
                if value.as_array().is_some_and(|entries| {
                    entries.iter().any(|item| {
                        item.as_str()
                            .is_some_and(|spec| self.matches_feature_spec(spec))
                    })
                }) {
                    return true;
                }
            }
        }
        if self.table_enables_forbidden_dep(&table) {
            return true;
        }
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            for target_table in targets.values().filter_map(toml::Value::as_table) {
                if self.table_enables_forbidden_dep(target_table) {
                    return true;
                }
            }
        }
        false
    }

    fn matches_feature_name(&self, name: &str) -> bool {
        self.forbid_features.iter().any(|feat| feat == name)
    }

    fn matches_feature_spec(&self, spec: &str) -> bool {
        self.forbid_features.iter().any(|feat| {
            spec == feat
                || spec
                    .rsplit_once('/')
                    .is_some_and(|(_, suffix)| suffix == feat)
        })
    }

    fn table_enables_forbidden_dep(&self, table: &toml::Table) -> bool {
        let sections: &[&str] = if self.include_auxiliary_deps {
            &["dependencies", "dev-dependencies", "build-dependencies"]
        } else {
            &["dependencies"]
        };
        for &section_name in sections {
            let Some(section) = table.get(section_name).and_then(toml::Value::as_table) else {
                continue;
            };
            for value in section.values() {
                if value
                    .as_table()
                    .and_then(|dep| dep.get("features"))
                    .and_then(toml::Value::as_array)
                    .is_some_and(|features| {
                        features.iter().any(|entry| {
                            entry
                                .as_str()
                                .is_some_and(|name| self.matches_feature_name(name))
                        })
                    })
                {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(any(feature = "ci-syntax", test))]
struct FeatureMetaMatcher<'a> {
    forbid_features: &'a [String],
    skip_test_cfg: bool,
}

#[cfg(any(feature = "ci-syntax", test))]
impl FeatureMetaMatcher<'_> {
    fn attr_meta_matches(&self, meta: &Meta) -> bool {
        let Meta::List(list) = meta else {
            return false;
        };
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        if list.path.is_ident("cfg") {
            return items.iter().any(|item| self.meta_matches(item));
        }
        if list.path.is_ident("cfg_attr") {
            let Some(condition) = items.first() else {
                return false;
            };
            if self.skip_test_cfg && CfgTestCheck::meta_requires_test(condition) {
                return false;
            }
            return self.meta_matches(condition)
                || items
                    .iter()
                    .skip(1)
                    .any(|item| self.attr_meta_matches(item));
        }
        false
    }

    fn meta_matches(&self, meta: &Meta) -> bool {
        match meta {
            Meta::NameValue(nv) => {
                if !nv.path.is_ident("feature") {
                    return false;
                }
                matches!(
                    &nv.value,
                    Expr::Lit(ExprLit {
                        lit: Lit::Str(lit),
                        ..
                    }) if self.forbid_features.iter().any(|feat| lit.value() == *feat)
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
                items.iter().any(|item| self.meta_matches(item))
            }
            Meta::Path(_) => false,
        }
    }
}

#[cfg(any(feature = "ci-syntax", test))]
struct FeatureCfgVisitor<'a> {
    forbid_features: &'a [String],
    count: usize,
}

#[cfg(any(feature = "ci-syntax", test))]
impl FeatureCfgVisitor<'_> {
    fn matcher(&self) -> FeatureMetaMatcher<'_> {
        FeatureMetaMatcher {
            forbid_features: self.forbid_features,
            skip_test_cfg: true,
        }
    }

    fn item_attrs(item: &Item) -> &[Attribute] {
        match item {
            Item::Const(node) => &node.attrs,
            Item::Enum(node) => &node.attrs,
            Item::ExternCrate(node) => &node.attrs,
            Item::Fn(node) => &node.attrs,
            Item::ForeignMod(node) => &node.attrs,
            Item::Impl(node) => &node.attrs,
            Item::Macro(node) => &node.attrs,
            Item::Mod(node) => &node.attrs,
            Item::Static(node) => &node.attrs,
            Item::Struct(node) => &node.attrs,
            Item::Trait(node) => &node.attrs,
            Item::TraitAlias(node) => &node.attrs,
            Item::Type(node) => &node.attrs,
            Item::Union(node) => &node.attrs,
            Item::Use(node) => &node.attrs,
            _ => &[],
        }
    }

    fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
        match item {
            ImplItem::Const(node) => &node.attrs,
            ImplItem::Fn(node) => &node.attrs,
            ImplItem::Type(node) => &node.attrs,
            ImplItem::Macro(node) => &node.attrs,
            _ => &[],
        }
    }

    fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
        match item {
            TraitItem::Const(node) => &node.attrs,
            TraitItem::Fn(node) => &node.attrs,
            TraitItem::Type(node) => &node.attrs,
            TraitItem::Macro(node) => &node.attrs,
            _ => &[],
        }
    }

    fn expr_attrs(expr: &Expr) -> &[Attribute] {
        match expr {
            Expr::Block(node) => &node.attrs,
            Expr::Call(node) => &node.attrs,
            Expr::If(node) => &node.attrs,
            Expr::Loop(node) => &node.attrs,
            Expr::Macro(node) => &node.attrs,
            Expr::Match(node) => &node.attrs,
            Expr::MethodCall(node) => &node.attrs,
            Expr::Return(node) => &node.attrs,
            _ => &[],
        }
    }
}

#[cfg(any(feature = "ci-syntax", test))]
impl<'ast> Visit<'ast> for FeatureCfgVisitor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        let check = CfgTestCheck(Self::item_attrs(item));
        if check.is_test_only() || check.has_test_attr() {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let check = CfgTestCheck(Self::impl_item_attrs(item));
        if check.is_test_only() || check.has_test_attr() {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let check = CfgTestCheck(Self::trait_item_attrs(item));
        if check.is_test_only() || check.has_test_attr() {
            return;
        }
        visit::visit_trait_item(self, item);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let attrs = match stmt {
            Stmt::Local(local) => local.attrs.as_slice(),
            Stmt::Macro(stmt_macro) => stmt_macro.attrs.as_slice(),
            Stmt::Expr(expr, _) => Self::expr_attrs(expr),
            Stmt::Item(_) => &[],
        };
        if CfgTestCheck(attrs).is_test_only() {
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_field(&mut self, field: &'ast Field) {
        if CfgTestCheck(&field.attrs).is_test_only() {
            return;
        }
        visit::visit_field(self, field);
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        if CfgTestCheck(&variant.attrs).is_test_only() {
            return;
        }
        visit::visit_variant(self, variant);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if CfgTestCheck(&arm.attrs).is_test_only() {
            return;
        }
        visit::visit_arm(self, arm);
    }

    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if self.matcher().attr_meta_matches(&attr.meta) {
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
                && items.iter().any(|item| self.matcher().meta_matches(item))
            {
                self.count += 1;
            }
        }
    }
}
