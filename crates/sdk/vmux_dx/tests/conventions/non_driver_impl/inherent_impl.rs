use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, File, ImplItem, Item, ItemEnum, ItemImpl, ItemStruct, ItemType, ItemUnion,
    Meta, Stmt, Token, TraitItem,
};

use super::cross_file::resolve_owner_file;
use super::{impl_type_target, is_driver_source};
use crate::support::ast::{
    cfg_requires_test, expr_attrs, impl_item_attrs, is_test_only_cfg_or_test, item_attrs,
    stmt_attrs, trait_item_attrs,
};
use crate::support::ratchet::{
    assert_count_baseline_not_grown_vs_merge_base, evaluate_count_baseline_growth,
    evaluate_count_ratchet, parse_sorted_counts, read_baseline_file,
};
use crate::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/inherent_impl.baseline";

#[derive(Default)]
struct ParsedInherentFile {
    is_driver: bool,
    defined_types: BTreeSet<String>,
    exempt_defined_types: BTreeSet<String>,
    plugin_impls: BTreeSet<(String, bool)>,
    inherent_methods: BTreeMap<(String, bool), usize>,
}

#[test]
fn production_non_system_param_inherent_impls_do_not_exceed_baseline() {
    let baseline = parse_sorted_counts(
        &read_baseline_file(BASELINE_REL_PATH),
        false,
        validate_inherent_impl_key,
    )
    .expect("valid inherent_impl.baseline");
    let current = collect_workspace_inherent_impls();
    let violations =
        evaluate_count_ratchet(&current, &baseline, "inherent method(s)", BASELINE_REL_PATH);

    assert!(
        violations.is_empty(),
        "inherent impl methods on non-SystemParam/non-Plugin types are banned by default; model state as pure ECS Components/Resources/Messages and move behavior into private Bevy systems/observers (or standard traits like From/TryFrom/Default/Plugin) (shrink-only baseline in {BASELINE_REL_PATH}):\n{}",
        violations.join("\n")
    );
}

#[test]
fn inherent_impl_baseline_is_sorted_valid_and_does_not_grow() {
    assert_count_baseline_not_grown_vs_merge_base(
        BASELINE_REL_PATH,
        false,
        true,
        validate_inherent_impl_key,
    );
}

#[test]
fn inherent_impl_audit_rejects_methods_and_allows_traits_consts_tests_and_system_params() {
    let fixture = parse_fixture_crate(&[
        (
            "crates/demo/src/service.rs",
            r#"
            struct Foo {
                value: u32,
            }

            impl Foo {
                const X: usize = 1;

                fn do_work(&self) -> u32 {
                    self.value
                }

                #[cfg(test)]
                fn test_only(&self) {}
            }

            struct ConstOnly;
            impl ConstOnly {
                const TAG: &'static str = "ok";
            }

            struct FooPlugin {
                enabled: bool,
            }
            impl FooPlugin {
                fn memory() -> Self {
                    Self { enabled: false }
                }
            }
            impl Plugin for FooPlugin {
                fn build(&self, _app: &mut App) {}
            }

            #[vmux_ecs::plugin(configure)]
            struct MacroPlugin;
            impl MacroPlugin {
                fn configure(&self, _app: &mut App) {}
            }

            struct DemoPlugins {
                headless: bool,
            }
            impl DemoPlugins {
                fn headless() -> Self {
                    Self { headless: true }
                }
            }
            impl bevy_app::PluginGroup for DemoPlugins {
                fn build(self) -> PluginGroupBuilder {
                    PluginGroupBuilder::start::<Self>()
                }
            }

            struct Source(u32);
            struct Target(u32);
            impl From<Source> for Target {
                fn from(value: Source) -> Self {
                    Self(value.0)
                }
            }

            #[derive(SystemParam)]
            struct Bar<'w, 's> {
                query: Query<'w, 's, &'static Foo>,
                res: Res<'w, Target>,
            }

            impl Bar<'_, '_> {
                fn get(&self) -> usize {
                    self.query.iter().count()
                }
            }

            #[cfg_attr(not(test), derive(bevy_ecs::system::SystemParam))]
            struct QualifiedParam<'w, 's> {
                query: Query<'w, 's, &'static Foo>,
                res: Res<'w, Target>,
            }

            impl QualifiedParam<'_, '_> {
                fn count(&self) -> usize {
                    self.query.iter().count()
                }
            }

            #[cfg(test)]
            mod tests {
                struct TestType;
                impl TestType {
                    fn helper() {}
                }
            }
            "#,
        ),
        (
            "crates/demo/src/service_ext.rs",
            r#"
            impl FooPlugin {
                fn with_ui(mut self) -> Self {
                    self.enabled = true;
                    self
                }
            }
            "#,
        ),
        (
            "crates/demo/src/driver/legacy.rs",
            r#"
            struct LegacyDriver;
            impl LegacyDriver {
                fn run(&self) {}
            }
            "#,
        ),
        (
            "crates/demo/src/test_only.rs",
            r#"
            #![cfg(test)]
            struct WholeFileTest;
            impl WholeFileTest {
                fn helper() {}
            }
            "#,
        ),
    ]);

    let current = collect_crate_inherent_impls("crates/demo", &fixture);
    assert_eq!(
        current,
        BTreeMap::from([("crates/demo/src/service.rs|Foo".to_string(), 1)])
    );

    let empty_baseline = BTreeMap::new();
    let rejected = evaluate_count_ratchet(
        &current,
        &empty_baseline,
        "inherent method(s)",
        BASELINE_REL_PATH,
    );
    assert_eq!(rejected.len(), 1);
    assert!(rejected[0].contains("crates/demo/src/service.rs|Foo"));

    let base_baseline = parse_sorted_counts(
        "crates/demo/src/legacy.rs|Legacy|3\ncrates/demo/src/service.rs|Foo|2\n",
        false,
        validate_inherent_impl_key,
    )
    .expect("valid base baseline");

    let stale = evaluate_count_ratchet(
        &current,
        &base_baseline,
        "inherent method(s)",
        BASELINE_REL_PATH,
    );
    assert_eq!(stale.len(), 2);
    assert!(stale.iter().all(|msg| msg.contains("stale")));

    let shrunk_baseline = parse_sorted_counts(
        "crates/demo/src/service.rs|Foo|1\n",
        false,
        validate_inherent_impl_key,
    )
    .expect("valid shrunk baseline");
    assert!(
        evaluate_count_ratchet(
            &current,
            &shrunk_baseline,
            "inherent method(s)",
            BASELINE_REL_PATH
        )
        .is_empty()
    );
    assert!(evaluate_count_baseline_growth(&shrunk_baseline, &base_baseline, true).is_empty());

    let grown_baseline = parse_sorted_counts(
        "crates/demo/src/legacy.rs|Legacy|3\ncrates/demo/src/service.rs|Foo|3\n",
        false,
        validate_inherent_impl_key,
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_count_baseline_growth(&grown_baseline, &base_baseline, true).len(),
        1
    );
}

fn parse_fixture_crate(sources: &[(&str, &str)]) -> BTreeMap<String, ParsedInherentFile> {
    let mut files = BTreeMap::new();
    for (rel, source) in sources {
        let parsed = syn::parse_file(source).expect("parse fixture");
        files.insert(
            (*rel).to_string(),
            parse_inherent_file(&parsed, is_driver_source(Path::new(rel))),
        );
    }
    files
}

fn collect_workspace_inherent_impls() -> BTreeMap<String, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut crates: BTreeMap<String, BTreeMap<String, ParsedInherentFile>> = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            let parsed = parse_inherent_file(file, is_driver_source(Path::new(&meta.rel_path)));
            crates
                .entry(meta.crate_root.clone())
                .or_default()
                .insert(meta.rel_path.clone(), parsed);
        }
        let mut counts = BTreeMap::new();
        for (crate_dir, files) in &crates {
            counts.extend(collect_crate_inherent_impls(crate_dir, files));
        }
        counts
    })
}

fn collect_crate_inherent_impls(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedInherentFile>,
) -> BTreeMap<String, usize> {
    let mut defs_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut exempt_owners: BTreeSet<(String, String)> = BTreeSet::new();

    for (rel, parsed) in files {
        for ty in &parsed.defined_types {
            defs_by_type
                .entry(ty.clone())
                .or_default()
                .insert(rel.clone());
        }
        for exempt in &parsed.exempt_defined_types {
            exempt_owners.insert((rel.clone(), exempt.clone()));
        }
    }

    for (rel, parsed) in files {
        for (type_name, explicit_remote) in &parsed.plugin_impls {
            let owner =
                resolve_owner_file(crate_dir, rel, type_name, *explicit_remote, &defs_by_type);
            exempt_owners.insert((owner, type_name.clone()));
        }
    }

    let mut counts = BTreeMap::new();
    for (rel, parsed) in files {
        if parsed.is_driver {
            continue;
        }
        for ((type_name, explicit_remote), &method_count) in &parsed.inherent_methods {
            if method_count == 0 {
                continue;
            }
            if !explicit_remote && parsed.exempt_defined_types.contains(type_name) {
                continue;
            }
            let owner =
                resolve_owner_file(crate_dir, rel, type_name, *explicit_remote, &defs_by_type);
            if exempt_owners.contains(&(owner, type_name.clone())) {
                continue;
            }
            let key = format!("{rel}|{type_name}");
            *counts.entry(key).or_insert(0) += method_count;
        }
    }
    counts
}

fn validate_inherent_impl_key(key: &str) -> Result<(), String> {
    let Some((rel, type_name)) = key.split_once('|') else {
        return Err(format!(
            "invalid inherent impl key `{key}` (expected `<rel_path>|<TypeName>`)"
        ));
    };
    if !rel.starts_with("crates/") || !rel.ends_with(".rs") || rel.contains('|') {
        return Err(format!(
            "invalid inherent impl path `{rel}` (expected `crates/**/*.rs`)"
        ));
    }
    if type_name.is_empty() || type_name.contains('|') || type_name.chars().any(char::is_whitespace)
    {
        return Err(format!(
            "invalid inherent impl type `{type_name}` in `{key}`"
        ));
    }
    Ok(())
}

fn parse_inherent_file(file: &File, is_driver: bool) -> ParsedInherentFile {
    let mut visitor = InherentImplVisitor {
        parsed: ParsedInherentFile {
            is_driver,
            ..Default::default()
        },
    };
    visitor.visit_file(file);
    visitor.parsed
}

struct InherentImplVisitor {
    parsed: ParsedInherentFile,
}

impl<'ast> Visit<'ast> for InherentImplVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if is_test_only_cfg_or_test(&file.attrs) {
            return;
        }
        visit::visit_file(self, file);
    }

    fn visit_item(&mut self, item: &'ast Item) {
        if is_test_only_cfg_or_test(item_attrs(item)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_item_struct(&mut self, node: &'ast ItemStruct) {
        if is_test_only_cfg_or_test(&node.attrs) {
            return;
        }
        let name = node.ident.to_string();
        if has_system_param_derive(&node.attrs) || has_plugin_attr(&node.attrs) {
            self.parsed.exempt_defined_types.insert(name.clone());
        }
        self.parsed.defined_types.insert(name);
        visit::visit_item_struct(self, node);
    }

    fn visit_item_enum(&mut self, node: &'ast ItemEnum) {
        if is_test_only_cfg_or_test(&node.attrs) {
            return;
        }
        self.parsed.defined_types.insert(node.ident.to_string());
        visit::visit_item_enum(self, node);
    }

    fn visit_item_union(&mut self, node: &'ast ItemUnion) {
        if is_test_only_cfg_or_test(&node.attrs) {
            return;
        }
        self.parsed.defined_types.insert(node.ident.to_string());
        visit::visit_item_union(self, node);
    }

    fn visit_item_type(&mut self, node: &'ast ItemType) {
        if is_test_only_cfg_or_test(&node.attrs) {
            return;
        }
        self.parsed.defined_types.insert(node.ident.to_string());
        visit::visit_item_type(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if is_test_only_cfg_or_test(&node.attrs) {
            return;
        }
        if let Some((_, trait_path, _)) = &node.trait_ {
            if is_plugin_trait_path(trait_path)
                && let Some((type_name, remote)) = impl_type_target(&node.self_ty)
            {
                self.parsed.plugin_impls.insert((type_name, remote));
            }
        } else if !self.parsed.is_driver {
            let method_count = node
                .items
                .iter()
                .filter(|member| {
                    matches!(
                        member,
                        ImplItem::Fn(func) if !is_test_only_cfg_or_test(&func.attrs)
                    )
                })
                .count();
            if method_count > 0
                && let Some((type_name, remote)) = impl_type_target(&node.self_ty)
            {
                *self
                    .parsed
                    .inherent_methods
                    .entry((type_name, remote))
                    .or_insert(0) += method_count;
            }
        }
        visit::visit_item_impl(self, node);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if is_test_only_cfg_or_test(impl_item_attrs(item)) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        if is_test_only_cfg_or_test(trait_item_attrs(item)) {
            return;
        }
        visit::visit_trait_item(self, item);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if !is_test_only_cfg_or_test(stmt_attrs(stmt)) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if !is_test_only_cfg_or_test(expr_attrs(expr)) {
            visit::visit_expr(self, expr);
        }
    }
}

fn is_plugin_trait_path(path: &syn::Path) -> bool {
    path.segments
        .last()
        .is_some_and(|segment| segment.ident == "Plugin" || segment.ident == "PluginGroup")
}

fn has_plugin_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let mut segments = attr.path().segments.iter().map(|s| s.ident.to_string());
        matches!(
            (
                segments.next().as_deref(),
                segments.next().as_deref(),
                segments.next()
            ),
            (Some("vmux_ecs" | "vmux_macro"), Some("plugin"), None)
        )
    })
}

fn has_system_param_derive(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .any(|attr| meta_derives_system_param(&attr.meta))
}

fn meta_derives_system_param(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("derive") {
        return items.iter().any(|item| {
            item.path()
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "SystemParam")
        });
    }
    if list.path.is_ident("cfg_attr") {
        let Some(condition) = items.first() else {
            return false;
        };
        if cfg_requires_test(condition) {
            return false;
        }
        return items.iter().skip(1).any(meta_derives_system_param);
    }
    false
}
