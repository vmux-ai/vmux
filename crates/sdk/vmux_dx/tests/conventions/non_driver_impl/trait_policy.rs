use std::collections::BTreeSet;
use std::path::Path;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprLit, Field, FieldValue, File, ImplItem, Item, ItemTrait, Lit, Meta,
    Stmt, Token, TraitItem, Variant,
};

use crate::support::ast::{
    cfg_requires_test, expr_attrs, has_test_attr, impl_item_attrs, is_platform_path,
    is_test_only_cfg, item_attrs, stmt_attrs, trait_item_attrs,
};
use crate::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/trait_policy.baseline";

const ALLOWLISTED_TRAITS: &[(&str, &str)] = &[
    (
        "crates/product/feature/vmux_extension/src/host/method.rs",
        "ExtensionMethod",
    ),
    (
        "crates/sdk/vmux_api/src/bin_event.rs",
        "AgentRequestContract",
    ),
    ("crates/sdk/vmux_api/src/bin_event.rs", "BinEvent"),
    ("crates/sdk/vmux_api/src/bin_event.rs", "HostEvent"),
    ("crates/sdk/vmux_api/src/bin_event.rs", "UiEvent"),
    ("crates/sdk/vmux_api/src/bin_event.rs", "UiEventRegistrar"),
    ("crates/sdk/vmux_api/src/bin_event.rs", "UiEventSet"),
    (
        "crates/sdk/vmux_api/src/service.rs",
        "ServiceMessageVariant",
    ),
    ("crates/sdk/vmux_api/src/ui_state.rs", "UiState"),
    ("crates/sdk/vmux_api/src/ui_state.rs", "UiStatePatch"),
    ("crates/sdk/vmux_api/src/ui_state.rs", "UiStateProjection"),
    ("crates/sdk/vmux_api/src/ui_state.rs", "UiStateRegistrar"),
    ("crates/sdk/vmux_api/src/ui_state.rs", "UiStateSet"),
    ("crates/sdk/vmux_ecs/src/types.rs", "Schema"),
    ("crates/sdk/vmux_feature/src/settings.rs", "SettingsSection"),
    ("crates/sdk/vmux_sdk/src/prelude.rs", "EcsComponent"),
    ("crates/sdk/vmux_sdk/src/prelude.rs", "EcsData"),
    ("crates/sdk/vmux_sdk/src/prelude.rs", "EcsKey"),
    ("crates/sdk/vmux_sdk/src/prelude.rs", "EcsResource"),
    ("crates/sdk/vmux_sdk/src/prelude.rs", "EcsValue"),
    (
        "crates/sdk/vmux_store/src/file_store/types.rs",
        "FileStoreCodec",
    ),
    ("crates/sdk/vmux_store/src/schema.rs", "Schema"),
    ("crates/sdk/vmux_tool/src/registry.rs", "ToolInput"),
];

#[test]
fn production_sources_have_zero_non_allowlisted_traits() {
    let baseline_path = workspace_index().root().join(BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; non-allowlisted production traits are permanently locked at 0 (VMX-999)",
        baseline_path.display()
    );
    let current = collect_workspace_non_allowlisted_traits();
    let violations: Vec<String> = current
        .iter()
        .map(|(rel, trait_name)| format!("{rel}::{trait_name}: non-allowlisted production trait"))
        .collect();

    assert!(
        violations.is_empty(),
        "production sources in crates/**/src/ are permanently locked at 0 non-allowlisted `trait` declarations (VMX-999); only allowlisted open-world metadata/codec/tuple-arity traits and OS-gated `src/platform` boundary contracts are permitted — use canonical ECS components, messages, and OS-gated plugins instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn trait_policy_allowlist_is_sorted_disjoint_and_non_stale() {
    for pair in ALLOWLISTED_TRAITS.windows(2) {
        assert!(
            pair[0] < pair[1],
            "ALLOWLISTED_TRAITS must be strictly sorted and deduplicated: {:?} before {:?}",
            pair[0],
            pair[1]
        );
    }

    let all_workspace_traits = collect_workspace_all_traits();
    for &(rel, trait_name) in ALLOWLISTED_TRAITS {
        assert!(
            !is_platform_path(Path::new(rel)),
            "ALLOWLISTED_TRAITS must not contain platform path `{rel}::{trait_name}`"
        );
        assert!(
            all_workspace_traits.contains(&(rel.to_string(), trait_name.to_string())),
            "stale allowlisted trait `{rel}::{trait_name}` no longer exists in workspace"
        );
    }
}

#[test]
fn trait_policy_allows_metadata_codecs_and_os_platform_boundaries_and_rejects_others() {
    let allowlisted_bin = syn::parse_file(
        r#"
        pub trait BinEvent: 'static {
            const ID: &'static str;
        }
        pub trait HostEvent: BinEvent {}
        pub trait UiEvent: BinEvent {}
        pub trait UiEventRegistrar {}
        pub trait UiEventSet: 'static {}
        pub trait AgentRequestContract: BinEvent {}
        "#,
    )
    .expect("parse allowlisted bin_event");
    assert!(
        collect_non_allowlisted_traits("crates/sdk/vmux_api/src/bin_event.rs", &allowlisted_bin)
            .is_empty()
    );

    let allowlisted_ui_state = syn::parse_file(
        r#"
        pub trait UiState: 'static {}
        pub trait UiStateProjection<P>: Default {}
        pub trait UiStatePatch<T>: 'static {}
        pub trait UiStateRegistrar {}
        pub trait UiStateSet: 'static {}
        "#,
    )
    .expect("parse allowlisted ui_state");
    assert!(
        collect_non_allowlisted_traits(
            "crates/sdk/vmux_api/src/ui_state.rs",
            &allowlisted_ui_state
        )
        .is_empty()
    );

    let allowlisted_service = syn::parse_file(
        r#"
        #[cfg(feature = "bevy")]
        pub trait ServiceMessageVariant: Sized {}
        "#,
    )
    .expect("parse allowlisted service");
    assert!(
        collect_non_allowlisted_traits("crates/sdk/vmux_api/src/service.rs", &allowlisted_service)
            .is_empty()
    );

    let allowlisted_codec = syn::parse_file(
        r#"
        pub trait FileStoreCodec: Send + Sync + 'static {
            type Snapshot;
        }
        "#,
    )
    .expect("parse allowlisted codec");
    assert!(
        collect_non_allowlisted_traits(
            "crates/sdk/vmux_store/src/file_store/types.rs",
            &allowlisted_codec
        )
        .is_empty()
    );

    let os_platform_root = syn::parse_file(
        r#"
        #[cfg(target_os = "macos")]
        mod macos;
        #[cfg(not(target_os = "macos"))]
        mod fallback;

        pub(crate) trait DemoPlatform {
            fn supported() -> bool;
        }
        "#,
    )
    .expect("parse os platform root");
    assert!(
        collect_non_allowlisted_traits("crates/sdk/vmux_demo/src/platform.rs", &os_platform_root)
            .is_empty()
    );

    let os_platform_child = syn::parse_file(
        r#"
        #[cfg(unix)]
        mod unix;
        #[cfg(windows)]
        mod windows;

        pub(crate) trait ClipboardPlatform {
            fn read_text() -> Option<String>;
        }
        "#,
    )
    .expect("parse os platform child");
    assert!(
        collect_non_allowlisted_traits(
            "crates/sdk/vmux_demo/src/platform/clipboard.rs",
            &os_platform_child
        )
        .is_empty()
    );

    let non_os_platform = syn::parse_file(
        r#"
        pub(crate) trait FakePlatform {
            fn run();
        }

        #[cfg(all(test, target_os = "macos"))]
        mod tests {}
        "#,
    )
    .expect("parse non-os platform");
    assert_eq!(
        collect_non_allowlisted_traits("crates/sdk/vmux_demo/src/platform.rs", &non_os_platform),
        BTreeSet::from(["FakePlatform".to_string()])
    );

    let os_outside_platform = syn::parse_file(
        r#"
        #[cfg(target_os = "macos")]
        pub trait MacosBackend {
            fn run();
        }
        "#,
    )
    .expect("parse os outside platform");
    assert_eq!(
        collect_non_allowlisted_traits("crates/sdk/vmux_demo/src/backend.rs", &os_outside_platform),
        BTreeSet::from(["MacosBackend".to_string()])
    );

    let flagged = syn::parse_file(
        r#"
        pub trait BinEvent {}
        pub trait StorageBackend {
            fn load(&self);
        }
        pub(crate) trait FooPlatform {
            fn run();
        }
        pub trait UiEventExt {
            fn emit(&self);
        }

        mod nested {
            pub(super) trait NestedPort {}
        }

        fn helper() {
            trait LocalBehavior {}
        }

        #[cfg(test)]
        trait TestOnlyTrait {}

        #[cfg(all(test, unix))]
        trait UnixTestTrait {}

        #[test]
        fn unit_test() {
            trait InsideTestFn {}
        }

        #[cfg(test)]
        mod tests {
            pub trait MockBackend {}
        }
        "#,
    )
    .expect("parse flagged fixture");
    assert_eq!(
        collect_non_allowlisted_traits("crates/product/vmux_demo/src/lib.rs", &flagged),
        BTreeSet::from([
            "BinEvent".to_string(),
            "FooPlatform".to_string(),
            "LocalBehavior".to_string(),
            "NestedPort".to_string(),
            "StorageBackend".to_string(),
            "UiEventExt".to_string(),
        ])
    );

    let whole_file_test = syn::parse_file(
        r#"
        #![cfg(test)]
        pub trait WholeFileTestPort {}
        "#,
    )
    .expect("parse test-only file");
    assert!(
        collect_non_allowlisted_traits("crates/sdk/vmux_demo/src/lib.rs", &whole_file_test)
            .is_empty()
    );
}

fn collect_workspace_all_traits() -> BTreeSet<(String, String)> {
    workspace_index().with_parsed_files(|workspace| {
        let mut traits = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            for trait_name in collect_file_traits(file) {
                traits.insert((meta.rel_path.clone(), trait_name));
            }
        }
        traits
    })
}

fn collect_workspace_non_allowlisted_traits() -> BTreeSet<(String, String)> {
    workspace_index().with_parsed_files(|workspace| {
        let mut traits = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            for trait_name in collect_non_allowlisted_traits(&meta.rel_path, file) {
                traits.insert((meta.rel_path.clone(), trait_name));
            }
        }
        traits
    })
}

fn collect_non_allowlisted_traits(rel: &str, file: &File) -> BTreeSet<String> {
    if is_os_platform_boundary_file(rel, file) {
        return BTreeSet::new();
    }
    collect_file_traits(file)
        .into_iter()
        .filter(|trait_name| !is_allowlisted_trait(rel, trait_name))
        .collect()
}

fn collect_file_traits(file: &File) -> BTreeSet<String> {
    let mut visitor = TraitDeclVisitor::default();
    visitor.visit_file(file);
    visitor.traits
}

fn is_os_platform_boundary_file(rel: &str, file: &File) -> bool {
    is_platform_path(Path::new(rel)) && file_has_os_cfg(file)
}

fn file_has_os_cfg(file: &File) -> bool {
    let mut visitor = OsCfgVisitor::default();
    visitor.visit_file(file);
    visitor.has_os_cfg
}

fn is_allowlisted_trait(rel: &str, trait_name: &str) -> bool {
    ALLOWLISTED_TRAITS.contains(&(rel, trait_name))
}

#[derive(Default)]
struct TraitDeclVisitor {
    traits: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for TraitDeclVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if is_test_only_cfg(&file.attrs) {
            return;
        }
        visit::visit_file(self, file);
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_item_trait(&mut self, item_trait: &'ast ItemTrait) {
        if is_test_only_cfg(&item_trait.attrs) || has_test_attr(&item_trait.attrs) {
            return;
        }
        self.traits.insert(item_trait.ident.to_string());
        visit::visit_item_trait(self, item_trait);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_trait_item(self, item);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if !is_test_only_cfg(stmt_attrs(stmt)) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if is_test_only_cfg(expr_attrs(expr)) {
            return;
        }
        visit::visit_expr(self, expr);
    }
}

#[derive(Default)]
struct OsCfgVisitor {
    has_os_cfg: bool,
}

impl<'ast> Visit<'ast> for OsCfgVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if is_test_only_cfg(&file.attrs) {
            return;
        }
        visit::visit_file(self, file);
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_trait_item(self, item);
    }

    fn visit_field(&mut self, field: &'ast Field) {
        if is_test_only_cfg(&field.attrs) {
            return;
        }
        visit::visit_field(self, field);
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        if is_test_only_cfg(&variant.attrs) {
            return;
        }
        visit::visit_variant(self, variant);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if is_test_only_cfg(&arm.attrs) {
            return;
        }
        visit::visit_arm(self, arm);
    }

    fn visit_field_value(&mut self, field_value: &'ast FieldValue) {
        if is_test_only_cfg(&field_value.attrs) {
            return;
        }
        visit::visit_field_value(self, field_value);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if !is_test_only_cfg(stmt_attrs(stmt)) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if is_test_only_cfg(expr_attrs(expr)) {
            return;
        }
        visit::visit_expr(self, expr);
    }

    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if attr_meta_references_os(&attr.meta) {
            self.has_os_cfg = true;
        }
    }
}

fn attr_meta_references_os(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("cfg") {
        if items.len() == 1 && cfg_requires_test(&items[0]) {
            return false;
        }
        return items.iter().any(meta_references_os);
    }
    if list.path.is_ident("cfg_attr") {
        let Some(condition) = items.first() else {
            return false;
        };
        if cfg_requires_test(condition) {
            return false;
        }
        return meta_references_os(condition) || items.iter().skip(1).any(attr_meta_references_os);
    }
    false
}

fn meta_references_os(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("unix") || path.is_ident("windows"),
        Meta::NameValue(nv) => {
            let Expr::Lit(ExprLit {
                lit: Lit::Str(_), ..
            }) = &nv.value
            else {
                return false;
            };
            nv.path.is_ident("target_os") || nv.path.is_ident("target_family")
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
            items.iter().any(meta_references_os)
        }
    }
}
