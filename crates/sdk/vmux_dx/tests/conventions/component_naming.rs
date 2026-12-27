use std::collections::BTreeSet;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Fields, File, ImplItem, Item, ItemEnum, ItemFn, ItemMod, ItemStruct, Meta,
    Path as SynPath, Token, TraitItem,
};

use super::support::ast::{
    cfg_requires_test, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs,
    trait_item_attrs,
};
use super::support::ratchet::{
    assert_set_baseline_not_grown_vs_merge_base, evaluate_set_baseline_growth,
    parse_sorted_entries, read_baseline_file,
};
use super::support::workspace_index;

const VMUX_UI_SRC_PREFIX: &str = "crates/sdk/vmux_ui/src/";
const VMUX_ECS_SRC_PREFIX: &str = "crates/sdk/vmux_ecs/src/";
const DUPLICATE_ECS_MARKERS_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/duplicate_ecs_markers.baseline";

const DUPLICATE_MARKER_PREFIXES: &[&str] =
    &["Active", "Selected", "Archived", "Pinned", "Collapsed"];
const CANONICAL_VMUX_ECS_MARKERS: &[&str] = &[
    "Active",
    "Selected",
    "Archived",
    "Pinned",
    "Collapsed",
    "Dirty",
];

const RULE_MARKER: &str = "component_marker";
const RULE_FLAG: &str = "component_flag";
const RULE_RESULT: &str = "component_result";
const RULE_REQUEST: &str = "component_request";
const RULE_VMUX_UI_DOMAIN: &str = "vmux_ui_product_domain";

const FORBIDDEN_COMPONENT_SUFFIXES: &[(&str, &str)] = &[
    ("Marker", RULE_MARKER),
    ("Flag", RULE_FLAG),
    ("Result", RULE_RESULT),
    ("Request", RULE_REQUEST),
];

const FORBIDDEN_VMUX_UI_PREFIXES: &[&str] = &["Acp", "Agent", "Branch", "Browser"];

#[test]
fn ecs_component_naming_does_not_regress() {
    let violations: Vec<String> = workspace_index()
        .with_parsed_files(|workspace| {
            let mut entries = BTreeSet::new();
            for (meta, file) in workspace.production_files() {
                entries.extend(collect_file_component_suffix_violations(
                    &meta.rel_path,
                    file,
                ));
            }
            entries
        })
        .into_iter()
        .collect();

    assert!(
        violations.is_empty(),
        "ECS Component types must omit *Marker/*Flag suffixes, use *Outcome instead of *Result, and reserve *Request for Message/EntityEvent intent:\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_ui_has_no_new_product_domain_components() {
    let violations: Vec<String> = workspace_index()
        .with_parsed_files(|workspace| {
            let mut entries = BTreeSet::new();
            for (meta, file) in workspace.production_files_under(VMUX_UI_SRC_PREFIX) {
                entries.extend(collect_file_vmux_ui_domain_components(&meta.rel_path, file));
            }
            entries
        })
        .into_iter()
        .collect();

    assert!(
        violations.is_empty(),
        "crates/sdk/vmux_ui/src must remain domain-agnostic (no Acp*/Agent*/Branch*/Browser* #[component] functions):\n{}",
        violations.join("\n")
    );
}

#[test]
fn duplicate_ecs_markers_do_not_exceed_baseline() {
    let baseline = parse_sorted_entries(
        &read_baseline_file(DUPLICATE_ECS_MARKERS_BASELINE_REL_PATH),
        false,
        validate_duplicate_ecs_marker_entry,
    )
    .expect("valid duplicate_ecs_markers.baseline");
    let current = collect_workspace_duplicate_ecs_markers();
    let (added, stale) = evaluate_duplicate_ecs_marker_ratchet(&current, &baseline);

    assert!(
        added.is_empty(),
        "new duplicate ECS marker unit structs (Active*/Selected*/Archived*/Pinned*/Collapsed*/*Dirty) or `struct LocalFs` wrappers are banned; reuse canonical `vmux_ecs::{{Active, Selected, Archived, Pinned, Collapsed, Order, Dirty<Tag>}}` and shared storage helpers instead (shrink-only baseline in {DUPLICATE_ECS_MARKERS_BASELINE_REL_PATH}):\n{}",
        added.join("\n")
    );
    assert!(
        stale.is_empty(),
        "stale entries in {DUPLICATE_ECS_MARKERS_BASELINE_REL_PATH}; remove deleted/migrated markers so the shrink-only baseline strictly shrinks:\n{}",
        stale.join("\n")
    );
}

#[test]
fn duplicate_ecs_markers_baseline_is_sorted_valid_and_does_not_grow() {
    assert_set_baseline_not_grown_vs_merge_base(
        DUPLICATE_ECS_MARKERS_BASELINE_REL_PATH,
        false,
        true,
        validate_duplicate_ecs_marker_entry,
    );
}

#[test]
fn duplicate_ecs_markers_rejects_feature_clones_and_local_fs_and_allows_canonical_and_plugins() {
    let source = r#"
        pub(crate) struct LocalFs(std::path::PathBuf);

        #[derive(Component)]
        struct ActiveFoo;

        #[derive(bevy_ecs::prelude::Component)]
        struct SelectedRow;

        #[derive(Component)]
        struct ArchivedItem;

        #[derive(Component)]
        struct PinnedCard;

        #[derive(Component)]
        struct CollapsedNode;

        #[derive(Component)]
        struct FooDirty;

        #[vmux_ecs::component(reflect = "demo", default, copy)]
        struct BarDirty;

        struct ActivePlugin;

        #[derive(Component)]
        struct ActiveData(u32);

        #[derive(Component)]
        struct Focused;

        #[cfg(test)]
        #[derive(Component)]
        struct TestDirty;
    "#;
    let file = syn::parse_file(source).expect("parse duplicate markers fixture");
    let found = collect_file_duplicate_ecs_markers("crates/product/vmux_demo/src/lib.rs", &file);
    assert_eq!(
        found,
        BTreeSet::from([
            "crates/product/vmux_demo/src/lib.rs|ActiveFoo".to_string(),
            "crates/product/vmux_demo/src/lib.rs|ArchivedItem".to_string(),
            "crates/product/vmux_demo/src/lib.rs|BarDirty".to_string(),
            "crates/product/vmux_demo/src/lib.rs|CollapsedNode".to_string(),
            "crates/product/vmux_demo/src/lib.rs|FooDirty".to_string(),
            "crates/product/vmux_demo/src/lib.rs|LocalFs".to_string(),
            "crates/product/vmux_demo/src/lib.rs|PinnedCard".to_string(),
            "crates/product/vmux_demo/src/lib.rs|SelectedRow".to_string(),
        ])
    );

    let canonical = syn::parse_file(
        r#"
        #[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
        pub struct Active;

        #[derive(Component)]
        pub struct Collapsed;
        "#,
    )
    .expect("parse canonical vmux_ecs markers");
    assert!(
        collect_file_duplicate_ecs_markers("crates/sdk/vmux_ecs/src/component.rs", &canonical)
            .is_empty()
    );

    let baseline = parse_sorted_entries(
        "crates/product/vmux_demo/src/lib.rs|ActiveFoo\ncrates/product/vmux_demo/src/lib.rs|OldDirty\n",
        false,
        validate_duplicate_ecs_marker_entry,
    )
    .expect("valid baseline");
    let current = BTreeSet::from(["crates/product/vmux_demo/src/lib.rs|ActiveFoo".to_string()]);
    let (added, stale) = evaluate_duplicate_ecs_marker_ratchet(&current, &baseline);
    assert!(added.is_empty());
    assert_eq!(
        stale,
        vec!["crates/product/vmux_demo/src/lib.rs|OldDirty".to_string()]
    );
    assert!(evaluate_set_baseline_growth(&current, &baseline, true).is_empty());
    assert!(!evaluate_set_baseline_growth(&found, &baseline, true).is_empty());
}

#[test]
fn component_naming_rejects_forbidden_suffixes_and_allows_legitimate_types() {
    let source = r#"
        #[derive(Component)]
        struct PaneMarker;

        #[derive(bevy_ecs::prelude::Component, Clone)]
        struct DirtyFlag(bool);

        #[derive(bevy::prelude::Component)]
        enum SyncResult {
            Ok,
            Failed,
        }

        #[cfg_attr(feature = "ecs", derive(Component))]
        struct PendingFetchRequest;

        #[derive(Component)]
        struct Focused;

        #[derive(Component)]
        struct FetchOutcome;

        #[derive(Component)]
        struct PendingFetch;

        #[derive(Message)]
        struct RefreshRequest;

        #[derive(EntityEvent)]
        struct CloseRequest {
            entity: Entity,
        }

        #[derive(Event)]
        struct ReloadRequest;

        #[derive(Resource)]
        struct ActiveFlag(bool);

        struct PlainMarker;

        #[cfg(test)]
        #[derive(Component)]
        struct TestOnlyMarker;

        #[cfg_attr(test, derive(Component))]
        struct TestDeriveFlag;

        #[cfg(test)]
        mod tests {
            #[derive(Component)]
            struct InTestModRequest;
        }

        #[test]
        fn unit_test() {
            #[derive(Component)]
            struct InTestFnResult;
        }
    "#;
    let file = syn::parse_file(source).expect("parse component fixture");
    let found =
        collect_file_component_suffix_violations("crates/sdk/vmux_sample/src/lib.rs", &file);
    assert_eq!(
        found,
        BTreeSet::from([
            "crates/sdk/vmux_sample/src/lib.rs::DirtyFlag|component_flag".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::PaneMarker|component_marker".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::PendingFetchRequest|component_request".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::SyncResult|component_result".to_string(),
        ])
    );

    let test_only_file =
        syn::parse_file("#![cfg(test)]\n#[derive(Component)]\nstruct FileTestMarker;\n")
            .expect("parse test-only file");
    assert!(
        collect_file_component_suffix_violations(
            "crates/sdk/vmux_sample/src/lib.rs",
            &test_only_file
        )
        .is_empty()
    );
}

#[test]
fn vmux_ui_domain_guard_rejects_product_prefixed_components_and_ignores_generic_and_test_ones() {
    let source = concat!(
        "#[component]\n",
        "pub fn AgentBar() -> Element { todo!() }\n",
        "#[dioxus::prelude::component]\n",
        "fn AcpBadge() -> Element { todo!() }\n",
        "#[cfg_attr(not(test), component)]\n",
        "pub fn BranchSelector() -> Element { todo!() }\n",
        "#[component]\n",
        "fn BrowserFrame() -> Element { todo!() }\n",
        "#[component]\n",
        "pub fn Button() -> Element { todo!() }\n",
        "fn AgentHelper() {}\n",
        "#[cfg(test)]\n",
        "#[component]\n",
        "fn AgentTestFixture() -> Element { todo!() }\n",
        "#[cfg(test)]\n",
        "mod tests {\n",
        "    #[component]\n",
        "    fn BrowserMenu() -> Element { todo!() }\n",
        "}\n",
    );
    let file = syn::parse_file(source).expect("parse vmux_ui fixture");
    let found = collect_file_vmux_ui_domain_components("crates/sdk/vmux_ui/src/bar.rs", &file);
    assert_eq!(
        found,
        BTreeSet::from([
            "crates/sdk/vmux_ui/src/bar.rs::AcpBadge|vmux_ui_product_domain".to_string(),
            "crates/sdk/vmux_ui/src/bar.rs::AgentBar|vmux_ui_product_domain".to_string(),
            "crates/sdk/vmux_ui/src/bar.rs::BranchSelector|vmux_ui_product_domain".to_string(),
            "crates/sdk/vmux_ui/src/bar.rs::BrowserFrame|vmux_ui_product_domain".to_string(),
        ])
    );
}

fn collect_file_component_suffix_violations(rel_path: &str, file: &File) -> BTreeSet<String> {
    let mut visitor = ComponentSuffixVisitor {
        rel_path,
        mod_stack: Vec::new(),
        entries: BTreeSet::new(),
    };
    visitor.visit_file(file);
    visitor.entries
}

fn collect_file_vmux_ui_domain_components(rel_path: &str, file: &File) -> BTreeSet<String> {
    let mut visitor = VmuxUiComponentVisitor {
        rel_path,
        mod_stack: Vec::new(),
        entries: BTreeSet::new(),
    };
    visitor.visit_file(file);
    visitor.entries
}

fn collect_workspace_duplicate_ecs_markers() -> BTreeSet<String> {
    workspace_index().with_parsed_files(|workspace| {
        let mut entries = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            entries.extend(collect_file_duplicate_ecs_markers(&meta.rel_path, file));
        }
        entries
    })
}

fn collect_file_duplicate_ecs_markers(rel_path: &str, file: &File) -> BTreeSet<String> {
    let mut visitor = DuplicateEcsMarkerVisitor {
        rel_path,
        entries: BTreeSet::new(),
    };
    visitor.visit_file(file);
    visitor.entries
}

fn evaluate_duplicate_ecs_marker_ratchet(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let added = current.difference(baseline).cloned().collect();
    let stale = baseline.difference(current).cloned().collect();
    (added, stale)
}

fn validate_duplicate_ecs_marker_entry(entry: &str) -> Result<(), String> {
    let Some((rel, type_name)) = entry.split_once('|') else {
        return Err(format!(
            "invalid duplicate ECS marker entry `{entry}` (expected `<rel_path>|<TypeName>`)"
        ));
    };
    if !rel.starts_with("crates/") || !rel.ends_with(".rs") {
        return Err(format!(
            "invalid duplicate ECS marker path `{rel}` (expected `crates/**/*.rs`)"
        ));
    }
    if type_name.is_empty() || type_name.contains('|') || type_name.chars().any(char::is_whitespace)
    {
        return Err(format!(
            "invalid duplicate ECS marker type `{type_name}` in `{entry}`"
        ));
    }
    Ok(())
}

struct DuplicateEcsMarkerVisitor<'a> {
    rel_path: &'a str,
    entries: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for DuplicateEcsMarkerVisitor<'_> {
    fn visit_file(&mut self, file: &'ast File) {
        if !is_test_only_cfg(&file.attrs) {
            visit::visit_file(self, file);
        }
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if is_test_only_cfg(&module.attrs) || has_test_attr(&module.attrs) {
            return;
        }
        if module.content.is_some() {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        let name = item.ident.to_string();
        let is_local_fs = name == "LocalFs";
        let is_canonical = self.rel_path.starts_with(VMUX_ECS_SRC_PREFIX)
            && CANONICAL_VMUX_ECS_MARKERS.contains(&name.as_str());
        let is_duplicate_marker = !is_canonical
            && matches!(item.fields, Fields::Unit)
            && (derives_component(&item.attrs) || has_component_attr(&item.attrs))
            && (DUPLICATE_MARKER_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
                || name.ends_with("Dirty"));
        if is_local_fs || is_duplicate_marker {
            self.entries.insert(format!("{}|{name}", self.rel_path));
        }
        visit::visit_item_struct(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_trait_item(self, item);
        }
    }
}

struct ComponentSuffixVisitor<'a> {
    rel_path: &'a str,
    mod_stack: Vec<String>,
    entries: BTreeSet<String>,
}

impl ComponentSuffixVisitor<'_> {
    fn record_if_forbidden(&mut self, attrs: &[Attribute], ident: &syn::Ident) {
        if !derives_component(attrs) {
            return;
        }
        let name = ident.to_string();
        for &(suffix, rule) in FORBIDDEN_COMPONENT_SUFFIXES {
            if name.ends_with(suffix) {
                self.entries
                    .insert(format_entry(self.rel_path, &self.mod_stack, &name, rule));
                return;
            }
        }
    }
}

impl<'ast> Visit<'ast> for ComponentSuffixVisitor<'_> {
    fn visit_file(&mut self, file: &'ast File) {
        if !is_test_only_cfg(&file.attrs) {
            visit::visit_file(self, file);
        }
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if is_test_only_cfg(&module.attrs) || has_test_attr(&module.attrs) {
            return;
        }
        if module.content.is_some() {
            self.mod_stack.push(module.ident.to_string());
            visit::visit_item_mod(self, module);
            self.mod_stack.pop();
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        self.record_if_forbidden(&item.attrs, &item.ident);
        visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        self.record_if_forbidden(&item.attrs, &item.ident);
        visit::visit_item_enum(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_trait_item(self, item);
        }
    }
}

struct VmuxUiComponentVisitor<'a> {
    rel_path: &'a str,
    mod_stack: Vec<String>,
    entries: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for VmuxUiComponentVisitor<'_> {
    fn visit_file(&mut self, file: &'ast File) {
        if !is_test_only_cfg(&file.attrs) {
            visit::visit_file(self, file);
        }
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if is_test_only_cfg(&module.attrs) || has_test_attr(&module.attrs) {
            return;
        }
        if module.content.is_some() {
            self.mod_stack.push(module.ident.to_string());
            visit::visit_item_mod(self, module);
            self.mod_stack.pop();
        }
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        if has_component_attr(&item.attrs) {
            let name = item.sig.ident.to_string();
            if FORBIDDEN_VMUX_UI_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                self.entries.insert(format_entry(
                    self.rel_path,
                    &self.mod_stack,
                    &name,
                    RULE_VMUX_UI_DOMAIN,
                ));
            }
        }
        visit::visit_item_fn(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_trait_item(self, item);
        }
    }
}

fn format_entry(rel_path: &str, mod_stack: &[String], name: &str, rule: &str) -> String {
    if mod_stack.is_empty() {
        format!("{rel_path}::{name}|{rule}")
    } else {
        format!("{rel_path}::{}::{name}|{rule}", mod_stack.join("::"))
    }
}

fn derives_component(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| meta_derives_component(&attr.meta))
}

fn meta_derives_component(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    if list.path.is_ident("cfg_attr") {
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        let Some(condition) = items.first() else {
            return false;
        };
        if cfg_requires_test(condition) {
            return false;
        }
        return items.iter().skip(1).any(meta_derives_component);
    }
    if !list.path.is_ident("derive") {
        return false;
    }
    let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
    let Ok(paths) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    paths.iter().any(|path| {
        path.segments
            .last()
            .is_some_and(|segment| segment.ident == "Component")
    })
}

fn has_component_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| meta_is_component_attr(&attr.meta))
}

fn meta_is_component_attr(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "component"),
        Meta::List(list) => {
            if list.path.is_ident("cfg_attr") {
                let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
                let Ok(items) = parser.parse2(list.tokens.clone()) else {
                    return false;
                };
                let Some(condition) = items.first() else {
                    return false;
                };
                if cfg_requires_test(condition) {
                    return false;
                }
                return items.iter().skip(1).any(meta_is_component_attr);
            }
            list.path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "component")
        }
        Meta::NameValue(_) => false,
    }
}
