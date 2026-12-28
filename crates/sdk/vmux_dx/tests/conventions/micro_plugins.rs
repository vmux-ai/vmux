use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprMethodCall, FieldValue, Fields, File, ForeignItem, ImplItem, Item,
    ItemImpl, Meta, Stmt, Token, TraitItem, Type,
};

use super::support::ast::{
    expr_attrs, foreign_item_attrs, impl_item_attrs, is_platform_or_ffi_path, is_test_only_cfg,
    is_test_only_cfg_or_test, item_attrs, stmt_attrs, trait_item_attrs,
};
use super::support::ratchet::{
    assert_set_baseline_not_grown_vs_merge_base, evaluate_set_baseline_growth,
    parse_sorted_entries, read_baseline_file,
};
use super::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/micro_plugins.baseline";

#[derive(Clone, Copy, Default)]
struct PluginTypeInfo {
    has_fields: bool,
    has_platform_cfg: bool,
}

#[test]
fn production_plugins_do_not_add_or_retain_stale_micro_plugins() {
    let baseline = parse_sorted_entries(
        &read_baseline_file(BASELINE_REL_PATH),
        false,
        validate_micro_plugin_entry,
    )
    .expect("valid micro_plugins.baseline");
    let current = collect_workspace_micro_plugins();
    let (added, stale) = evaluate_micro_plugin_ratchet(&current, &baseline);

    assert!(
        added.is_empty(),
        "new <= 1-system unit-struct micro-plugin(s) detected (shrink-only baseline in {BASELINE_REL_PATH}); register single systems directly in the owning parent plugin as private `fn` systems instead of creating wrapper plugins:\n{}",
        added.join("\n")
    );
    assert!(
        stale.is_empty(),
        "stale entries in {BASELINE_REL_PATH}; remove collapsed/deleted micro-plugins so the shrink-only baseline strictly shrinks:\n{}",
        stale.join("\n")
    );
}

#[test]
fn micro_plugins_baseline_is_sorted_valid_and_does_not_grow() {
    assert_set_baseline_not_grown_vs_merge_base(
        BASELINE_REL_PATH,
        false,
        true,
        validate_micro_plugin_entry,
    );
}

#[test]
fn micro_plugins_detector_flags_single_system_unit_plugins_and_allows_exemptions() {
    let source = r#"
        pub struct SingleSystemPlugin;

        impl Plugin for SingleSystemPlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync.in_set(Step::Sync));
            }
        }

        pub struct SingleObserverPlugin;

        impl Plugin for SingleObserverPlugin {
            fn build(&self, app: &mut App) {
                app.add_observer(on_event);
            }
        }

        pub struct EmptyPlugin;

        impl Plugin for EmptyPlugin {
            fn build(&self, app: &mut App) {
                app.init_resource::<MyState>();
            }
        }

        pub struct MultiSystemTuplePlugin;

        impl Plugin for MultiSystemTuplePlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, (load, sync).chain());
            }
        }

        pub struct TwoCallsPlugin;

        impl Plugin for TwoCallsPlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, load)
                    .add_observer(on_event);
            }
        }

        pub struct ComposerPlugin;

        impl Plugin for ComposerPlugin {
            fn build(&self, app: &mut App) {
                app.add_plugins(ChildPlugin)
                    .add_systems(Update, sync);
            }
        }

        pub struct ConfigurableStructPlugin {
            pub enabled: bool,
        }

        impl Plugin for ConfigurableStructPlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }
        }

        pub struct ConfigurableTuplePlugin(pub u32);

        impl Plugin for ConfigurableTuplePlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }
        }

        pub struct FinishLifecyclePlugin;

        impl Plugin for FinishLifecyclePlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }

            fn finish(&self, _app: &mut App) {}
        }

        pub struct ReadyLifecyclePlugin;

        impl Plugin for ReadyLifecyclePlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }

            fn ready(&self, _app: &App) -> bool {
                true
            }
        }

        pub struct CleanupLifecyclePlugin;

        impl Plugin for CleanupLifecyclePlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }

            fn cleanup(&self, _app: &mut App) {}
        }

        #[cfg(target_os = "macos")]
        pub struct MacosPlugin;

        #[cfg(target_os = "macos")]
        impl Plugin for MacosPlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }
        }

        #[cfg(unix)]
        pub struct UnixStructOnlyPlugin;

        impl Plugin for UnixStructOnlyPlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }
        }

        #[cfg(windows)]
        mod windows_only {
            pub struct WindowsModPlugin;

            impl Plugin for WindowsModPlugin {
                fn build(&self, app: &mut App) {
                    app.add_systems(Update, sync);
                }
            }
        }

        #[cfg(test)]
        pub struct TestOnlyPlugin;

        #[cfg(test)]
        impl Plugin for TestOnlyPlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }
        }

        pub struct TestSystemIgnoredPlugin;

        impl Plugin for TestSystemIgnoredPlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, (sync, #[cfg(test)] test_only));
            }
        }
    "#;

    let file = syn::parse_file(source).expect("parse micro_plugins fixture");
    let flagged = collect_file_micro_plugins("crates/sdk/vmux_demo/src/lib.rs", &file);
    assert_eq!(
        flagged,
        BTreeSet::from([
            "crates/sdk/vmux_demo/src/lib.rs|EmptyPlugin".to_string(),
            "crates/sdk/vmux_demo/src/lib.rs|SingleObserverPlugin".to_string(),
            "crates/sdk/vmux_demo/src/lib.rs|SingleSystemPlugin".to_string(),
            "crates/sdk/vmux_demo/src/lib.rs|TestSystemIgnoredPlugin".to_string(),
        ])
    );

    assert!(collect_file_micro_plugins("crates/sdk/vmux_demo/src/platform.rs", &file).is_empty());
    assert!(
        collect_file_micro_plugins("crates/sdk/vmux_demo/src/platform/macos.rs", &file).is_empty()
    );
    assert!(collect_file_micro_plugins("crates/sdk/vmux_demo/src/ffi.rs", &file).is_empty());
    assert!(collect_file_micro_plugins("crates/sdk/vmux_demo/src/ffi/bridge.rs", &file).is_empty());

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        pub struct IgnoredFilePlugin;

        impl Plugin for IgnoredFilePlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, sync);
            }
        }
        "#,
    )
    .expect("parse test-only file");
    assert!(
        collect_file_micro_plugins("crates/sdk/vmux_demo/src/lib.rs", &test_only_file).is_empty()
    );
}

#[test]
fn micro_plugins_ratchet_rejects_growth_and_stale_entries() {
    let baseline = parse_sorted_entries(
        "crates/product/vmux_demo/src/a.rs|AlphaPlugin\ncrates/sdk/vmux_demo/src/b.rs|BetaPlugin\n",
        false,
        validate_micro_plugin_entry,
    )
    .expect("valid baseline");

    let (added, stale) = evaluate_micro_plugin_ratchet(&baseline, &baseline);
    assert!(added.is_empty());
    assert!(stale.is_empty());

    let grown = BTreeSet::from([
        "crates/product/vmux_demo/src/a.rs|AlphaPlugin".to_string(),
        "crates/sdk/vmux_demo/src/b.rs|BetaPlugin".to_string(),
        "crates/sdk/vmux_demo/src/c.rs|GammaPlugin".to_string(),
    ]);
    let (added, stale) = evaluate_micro_plugin_ratchet(&grown, &baseline);
    assert_eq!(added, vec!["crates/sdk/vmux_demo/src/c.rs|GammaPlugin"]);
    assert!(stale.is_empty());
    assert_eq!(
        evaluate_set_baseline_growth(&grown, &baseline, true).len(),
        1
    );

    let shrunk = BTreeSet::from(["crates/product/vmux_demo/src/a.rs|AlphaPlugin".to_string()]);
    let (added, stale) = evaluate_micro_plugin_ratchet(&shrunk, &baseline);
    assert!(added.is_empty());
    assert_eq!(stale, vec!["crates/sdk/vmux_demo/src/b.rs|BetaPlugin"]);
    assert!(evaluate_set_baseline_growth(&shrunk, &baseline, true).is_empty());
}

fn validate_micro_plugin_entry(entry: &str) -> Result<(), String> {
    let Some((path, plugin)) = entry.split_once('|') else {
        return Err(format!(
            "invalid baseline entry `{entry}` (expected `<rel_path>|<PluginName>`)"
        ));
    };
    if !path.starts_with("crates/") || !path.contains("/src/") || !path.ends_with(".rs") {
        return Err(format!(
            "invalid baseline path `{path}` (expected `crates/.../src/.../*.rs`)"
        ));
    }
    if plugin.is_empty() || plugin.contains('|') {
        return Err(format!("invalid plugin name `{plugin}` in `{entry}`"));
    }
    Ok(())
}

fn evaluate_micro_plugin_ratchet(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let added = current.difference(baseline).cloned().collect();
    let stale = baseline.difference(current).cloned().collect();
    (added, stale)
}

fn collect_workspace_micro_plugins() -> BTreeSet<String> {
    workspace_index().with_parsed_files(|workspace| {
        let mut found = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            found.extend(collect_file_micro_plugins(&meta.rel_path, file));
        }
        found
    })
}

fn collect_file_micro_plugins(rel_path: &str, file: &File) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    if is_platform_or_ffi_path(Path::new(rel_path))
        || is_test_only_cfg_or_test(&file.attrs)
        || has_platform_cfg(&file.attrs)
    {
        return found;
    }
    let inherited = BTreeMap::new();
    collect_module_micro_plugins(rel_path, &file.items, &inherited, &mut found);
    found
}

fn collect_module_micro_plugins(
    rel_path: &str,
    items: &[Item],
    inherited_types: &BTreeMap<String, PluginTypeInfo>,
    found: &mut BTreeSet<String>,
) {
    let mut types = inherited_types.clone();
    for item in items {
        if is_test_only_cfg_or_test(item_attrs(item)) {
            continue;
        }
        match item {
            Item::Struct(item_struct) => {
                types.insert(
                    item_struct.ident.to_string(),
                    PluginTypeInfo {
                        has_fields: !matches!(item_struct.fields, Fields::Unit),
                        has_platform_cfg: has_platform_cfg(&item_struct.attrs),
                    },
                );
            }
            Item::Enum(item_enum) => {
                types.insert(
                    item_enum.ident.to_string(),
                    PluginTypeInfo {
                        has_fields: true,
                        has_platform_cfg: has_platform_cfg(&item_enum.attrs),
                    },
                );
            }
            _ => {}
        }
    }

    for item in items {
        if is_test_only_cfg_or_test(item_attrs(item)) || has_platform_cfg(item_attrs(item)) {
            continue;
        }
        match item {
            Item::Impl(item_impl) => {
                if let Some(plugin_name) = flagged_micro_plugin_name(item_impl, &types) {
                    found.insert(format!("{rel_path}|{plugin_name}"));
                }
            }
            Item::Mod(module) => {
                if let Some((_, nested)) = &module.content {
                    collect_module_micro_plugins(rel_path, nested, &types, found);
                }
            }
            _ => {}
        }
    }
}

fn flagged_micro_plugin_name(
    item_impl: &ItemImpl,
    types: &BTreeMap<String, PluginTypeInfo>,
) -> Option<String> {
    let (_, trait_path, _) = item_impl.trait_.as_ref()?;
    if trait_path
        .segments
        .last()
        .is_none_or(|segment| segment.ident != "Plugin")
    {
        return None;
    }
    let Type::Path(self_type) = item_impl.self_ty.as_ref() else {
        return None;
    };
    let plugin_name = self_type.path.segments.last()?.ident.to_string();
    if let Some(info) = types.get(&plugin_name)
        && (info.has_fields || info.has_platform_cfg)
    {
        return None;
    }
    let mut visitor = BuildRegistrationVisitor::default();
    for member in &item_impl.items {
        if is_test_only_cfg_or_test(impl_item_attrs(member)) {
            continue;
        }
        let ImplItem::Fn(method) = member else {
            continue;
        };
        let name = method.sig.ident.to_string();
        if matches!(name.as_str(), "finish" | "ready" | "cleanup") {
            return None;
        }
        if name == "build" {
            visitor.visit_block(&method.block);
        }
    }
    if !visitor.has_add_plugins && visitor.system_count <= 1 {
        Some(plugin_name)
    } else {
        None
    }
}

fn has_platform_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        items.iter().any(meta_has_platform_cfg)
    })
}

fn meta_has_platform_cfg(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("unix") || path.is_ident("windows"),
        Meta::NameValue(nv) => {
            nv.path.is_ident("target_os")
                || nv.path.is_ident("target_arch")
                || nv.path.is_ident("target_family")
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
            items.iter().any(meta_has_platform_cfg)
        }
    }
}

#[derive(Default)]
struct BuildRegistrationVisitor {
    has_add_plugins: bool,
    system_count: usize,
}

impl<'ast> Visit<'ast> for BuildRegistrationVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_test_only_cfg_or_test(item_attrs(item)) {
            visit::visit_item(self, item);
        }
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if !is_test_only_cfg_or_test(impl_item_attrs(item)) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        if !is_test_only_cfg_or_test(trait_item_attrs(item)) {
            visit::visit_trait_item(self, item);
        }
    }

    fn visit_foreign_item(&mut self, item: &'ast ForeignItem) {
        if !is_test_only_cfg(foreign_item_attrs(item)) {
            visit::visit_foreign_item(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if !is_test_only_cfg(stmt_attrs(stmt)) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if !is_test_only_cfg(expr_attrs(expr)) {
            visit::visit_expr(self, expr);
        }
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        if !is_test_only_cfg(&field.attrs) {
            visit::visit_field_value(self, field);
        }
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if !is_test_only_cfg(&arm.attrs) {
            visit::visit_arm(self, arm);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        match call.method.to_string().as_str() {
            "add_plugins" => {
                self.has_add_plugins = true;
            }
            "add_systems" => {
                if let Some(systems) = call.args.iter().nth(1) {
                    self.system_count += count_registered_systems(systems);
                }
            }
            "add_observer" => {
                self.system_count += 1;
            }
            _ => {}
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn unwrap_expr(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Group(group) => expr = &group.expr,
            Expr::Paren(paren) => expr = &paren.expr,
            Expr::Reference(reference) => expr = &reference.expr,
            _ => return expr,
        }
    }
}

fn count_registered_systems(expr: &Expr) -> usize {
    if is_test_only_cfg(expr_attrs(expr)) {
        return 0;
    }
    match unwrap_expr(expr) {
        Expr::Tuple(tuple) => tuple.elems.iter().map(count_registered_systems).sum(),
        Expr::MethodCall(call)
            if matches!(
                call.method.to_string().as_str(),
                "chain"
                    | "chain_ignore_deferred"
                    | "in_set"
                    | "before"
                    | "after"
                    | "before_ignore_deferred"
                    | "after_ignore_deferred"
                    | "run_if"
                    | "distributive_run_if"
                    | "ambiguous_with"
                    | "ambiguous_with_all"
                    | "pipe"
                    | "map"
                    | "into_configs"
                    | "after_all"
                    | "before_all"
                    | "on_error"
            ) =>
        {
            count_registered_systems(&call.receiver)
        }
        _ => 1,
    }
}
