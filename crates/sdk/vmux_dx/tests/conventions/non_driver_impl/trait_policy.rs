use std::collections::BTreeSet;
use std::path::Path;

use syn::visit::{self, Visit};
use syn::{Expr, File, ImplItem, Item, ItemTrait, Stmt, TraitItem};

use crate::support::ast::{
    expr_attrs, has_test_attr, impl_item_attrs, is_platform_path, is_test_only_cfg, item_attrs,
    stmt_attrs, trait_item_attrs,
};
use crate::support::ratchet::{
    assert_set_baseline_not_grown_vs_merge_base, evaluate_set_baseline_growth,
    parse_sorted_entries, read_baseline_file,
};
use crate::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/trait_policy.baseline";
const PLATFORM_TRAIT_BAGS_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/platform_trait_bags.baseline";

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
    let current = collect_workspace_non_platform_non_allowlisted_traits();
    let violations: Vec<String> = current
        .iter()
        .map(|(rel, trait_name)| format!("{rel}::{trait_name}: non-allowlisted production trait"))
        .collect();

    assert!(
        violations.is_empty(),
        "production sources in crates/**/src/ are permanently locked at 0 non-allowlisted `trait` declarations (VMX-999); only allowlisted open-world metadata/codec/tuple-arity traits are permitted — use canonical ECS components, messages, and OS-gated plugins instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn platform_trait_bags_do_not_exceed_baseline() {
    let baseline = parse_sorted_entries(
        &read_baseline_file(PLATFORM_TRAIT_BAGS_BASELINE_REL_PATH),
        false,
        validate_platform_trait_entry,
    )
    .expect("valid platform_trait_bags.baseline");
    let current = collect_workspace_platform_traits();
    let (added, stale) = evaluate_platform_trait_ratchet(&current, &baseline);

    assert!(
        added.is_empty(),
        "new production `trait` declarations inside src/platform.rs or src/platform/** are banned; replace `trait *Platform` + `struct Platform;` bags with OS-gated `Platform*Plugin` + private Bevy systems (shrink-only baseline in {PLATFORM_TRAIT_BAGS_BASELINE_REL_PATH}):\n{}",
        added.join("\n")
    );
    assert!(
        stale.is_empty(),
        "stale entries in {PLATFORM_TRAIT_BAGS_BASELINE_REL_PATH}; remove deleted/migrated platform traits so the shrink-only baseline strictly shrinks:\n{}",
        stale.join("\n")
    );
}

#[test]
fn platform_trait_bags_baseline_is_sorted_valid_and_does_not_grow() {
    assert_set_baseline_not_grown_vs_merge_base(
        PLATFORM_TRAIT_BAGS_BASELINE_REL_PATH,
        false,
        true,
        validate_platform_trait_entry,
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
fn trait_policy_allows_metadata_codecs_and_rejects_other_non_platform_traits() {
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

#[test]
fn platform_trait_bags_reject_new_platform_traits_flag_stale_entries_and_allow_plugins() {
    let new_platform_trait = syn::parse_file(
        r#"
        #[cfg(target_os = "macos")]
        mod macos;
        #[cfg(not(target_os = "macos"))]
        mod fallback;

        pub(crate) trait FooPlatform {
            fn supported() -> bool;
        }
        "#,
    )
    .expect("parse platform trait");
    let found_new =
        collect_platform_file_traits("crates/sdk/vmux_demo/src/platform.rs", &new_platform_trait);
    assert_eq!(
        found_new,
        BTreeSet::from(["crates/sdk/vmux_demo/src/platform.rs|FooPlatform".to_string()])
    );

    let baseline = parse_sorted_entries(
        "crates/sdk/vmux_demo/src/platform.rs|LegacyPlatform\n",
        false,
        validate_platform_trait_entry,
    )
    .expect("valid baseline");
    let (added, stale) = evaluate_platform_trait_ratchet(&found_new, &baseline);
    assert_eq!(
        added,
        vec!["crates/sdk/vmux_demo/src/platform.rs|FooPlatform".to_string()]
    );
    assert_eq!(
        stale,
        vec!["crates/sdk/vmux_demo/src/platform.rs|LegacyPlatform".to_string()]
    );

    let shrunk_current = BTreeSet::new();
    let shrunk_baseline = BTreeSet::new();
    let (shrunk_added, shrunk_stale) =
        evaluate_platform_trait_ratchet(&shrunk_current, &shrunk_baseline);
    assert!(shrunk_added.is_empty());
    assert!(shrunk_stale.is_empty());
    assert!(evaluate_set_baseline_growth(&shrunk_baseline, &baseline, true).is_empty());

    let grown_baseline = parse_sorted_entries(
        "crates/sdk/vmux_demo/src/platform.rs|FooPlatform\ncrates/sdk/vmux_demo/src/platform.rs|LegacyPlatform\n",
        false,
        validate_platform_trait_entry,
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_set_baseline_growth(&grown_baseline, &baseline, true),
        vec!["crates/sdk/vmux_demo/src/platform.rs|FooPlatform: new baseline entry".to_string()]
    );

    let platform_plugin = syn::parse_file(
        r#"
        pub(crate) struct PlatformFooPlugin;

        impl Plugin for PlatformFooPlugin {
            fn build(&self, _app: &mut App) {}
        }
        "#,
    )
    .expect("parse platform plugin");
    assert!(
        collect_platform_file_traits(
            "crates/sdk/vmux_demo/src/platform/macos.rs",
            &platform_plugin
        )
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

fn collect_workspace_non_platform_non_allowlisted_traits() -> BTreeSet<(String, String)> {
    workspace_index().with_parsed_files(|workspace| {
        let mut traits = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") || is_platform_path(Path::new(&meta.rel_path)) {
                continue;
            }
            for trait_name in collect_non_allowlisted_traits(&meta.rel_path, file) {
                traits.insert((meta.rel_path.clone(), trait_name));
            }
        }
        traits
    })
}

fn collect_workspace_platform_traits() -> BTreeSet<String> {
    workspace_index().with_parsed_files(|workspace| {
        let mut entries = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") || !is_platform_path(Path::new(&meta.rel_path)) {
                continue;
            }
            entries.extend(collect_platform_file_traits(&meta.rel_path, file));
        }
        entries
    })
}

fn collect_platform_file_traits(rel: &str, file: &File) -> BTreeSet<String> {
    collect_non_allowlisted_traits(rel, file)
        .into_iter()
        .map(|trait_name| format!("{rel}|{trait_name}"))
        .collect()
}

fn collect_non_allowlisted_traits(rel: &str, file: &File) -> BTreeSet<String> {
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

fn evaluate_platform_trait_ratchet(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let added = current.difference(baseline).cloned().collect();
    let stale = baseline.difference(current).cloned().collect();
    (added, stale)
}

fn validate_platform_trait_entry(entry: &str) -> Result<(), String> {
    let Some((rel, trait_name)) = entry.split_once('|') else {
        return Err(format!(
            "invalid platform trait entry `{entry}` (expected `<rel_path>|<TraitName>`)"
        ));
    };
    if !rel.starts_with("crates/") || !rel.ends_with(".rs") || !is_platform_path(Path::new(rel)) {
        return Err(format!(
            "invalid platform trait path `{rel}` (expected `crates/**/src/platform*.rs`)"
        ));
    }
    if trait_name.is_empty()
        || trait_name.contains('|')
        || trait_name.chars().any(char::is_whitespace)
    {
        return Err(format!("invalid trait name `{trait_name}` in `{entry}`"));
    }
    Ok(())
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
