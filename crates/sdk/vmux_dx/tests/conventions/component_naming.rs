use std::collections::BTreeSet;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, File, ImplItem, Item, ItemEnum, ItemFn, ItemMod, ItemStruct, Meta, Path as SynPath,
    Token, TraitItem,
};

use super::support::ast::{
    cfg_requires_test, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs,
    trait_item_attrs,
};
use super::support::workspace_index;

const VMUX_UI_SRC_PREFIX: &str = "crates/sdk/vmux_ui/src/";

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
