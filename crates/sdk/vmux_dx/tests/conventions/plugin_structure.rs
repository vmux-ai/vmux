use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{Attribute, ExprMethodCall, ImplItem, Item, Type, Visibility};

use super::collect_paths;
use super::support::workspace_index;

#[test]
fn private_plugins_are_not_single_system_wrappers() {
    let violations = workspace_index().with_parsed_files(|workspace| {
        let mut violations = Vec::new();
        for entry in workspace.crates_walk_files() {
            if let Ok(file) = entry.parsed {
                audit_plugin_sizes(&entry.meta.abs_path, &file.items, "crate", &mut violations);
            }
        }
        violations
    });

    assert!(
        violations.is_empty(),
        "private plugins with one system belong in their owning plugin:\n{}",
        violations.join("\n")
    );
}

#[test]
fn component_lifecycle_hooks_are_registered_framework_entries() {
    let source = syn::parse_file(
        r#"
        #[component(on_insert = bind::<T>, on_discard = retain, on_remove = cleanup)]
        struct Pending<T>(T);
        #[unrelated(on_insert = ignored)]
        struct Other;
        #[cfg_attr(not(test), component(on_discard = production()))]
        struct Active;
        #[cfg_attr(test, component(on_discard = test_only))]
        struct TestOnly;
        #[cfg_attr(all(not(test), feature = "native"), component(on_remove = optional))]
        struct Optional;
        #[cfg_attr(all(test, feature = "native"), component(on_remove = disabled))]
        struct Disabled;
    "#,
    )
    .unwrap();
    let mut registered = RegisteredSystems::default();
    registered.visit_file(&source);
    assert_eq!(
        registered.0,
        BTreeSet::from([
            "bind".to_string(),
            "cleanup".to_string(),
            "retain".to_string(),
            "production".to_string(),
            "optional".to_string(),
        ])
    );
}

fn audit_plugin_sizes(path: &Path, items: &[Item], scope: &str, violations: &mut Vec<String>) {
    let visibility = items
        .iter()
        .filter_map(|item| {
            let Item::Struct(item) = item else {
                return None;
            };
            Some((item.ident.to_string(), &item.vis))
        })
        .collect::<BTreeMap<_, _>>();

    for item in items {
        let Item::Impl(item) = item else {
            continue;
        };
        let Some((_, trait_path, _)) = &item.trait_ else {
            continue;
        };
        if trait_path
            .segments
            .last()
            .is_none_or(|segment| segment.ident != "Plugin")
        {
            continue;
        }
        let Type::Path(self_type) = item.self_ty.as_ref() else {
            continue;
        };
        let Some(name) = self_type.path.segments.last() else {
            continue;
        };
        let Some(plugin_visibility) = visibility.get(&name.ident.to_string()) else {
            continue;
        };
        if !matches!(plugin_visibility, Visibility::Inherited) {
            continue;
        }
        let mut systems = RegisteredSystems::default();
        let mut composition = PluginComposition::default();
        for member in &item.items {
            let ImplItem::Fn(method) = member else {
                continue;
            };
            systems.visit_block(&method.block);
            composition.visit_block(&method.block);
        }
        if systems.0.len() == 1 && !composition.found {
            violations.push(format!("{} ({scope}): {}", path.display(), name.ident));
        }
    }

    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };
        let Some((_, nested)) = &module.content else {
            continue;
        };
        let nested_scope = format!("{scope}::{}", module.ident);
        audit_plugin_sizes(path, nested, &nested_scope, violations);
    }
}

#[derive(Default)]
struct PluginComposition {
    found: bool,
}

impl<'ast> Visit<'ast> for PluginComposition {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        self.found |= matches!(
            call.method.to_string().as_str(),
            "add_plugins" | "set_runner"
        );
        visit::visit_expr_method_call(self, call);
    }
}

#[derive(Default)]
struct RegisteredSystems(BTreeSet<String>);

impl RegisteredSystems {
    fn component_metadata(&mut self, metadata: &syn::Meta) {
        let syn::Meta::List(list) = metadata else {
            return;
        };
        let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return;
        };
        if list.path.is_ident("cfg_attr") {
            let Some(condition) = items.first() else {
                return;
            };
            if Self::configuration(condition) == Some(false) {
                return;
            }
            for nested in items.iter().skip(1) {
                self.component_metadata(nested);
            }
            return;
        }
        if !list.path.is_ident("component") {
            return;
        }
        for item in items {
            let syn::Meta::NameValue(item) = item else {
                continue;
            };
            if item.path.get_ident().is_some_and(|name| {
                matches!(
                    name.to_string().as_str(),
                    "on_add"
                        | "on_insert"
                        | "on_discard"
                        | "on_replace"
                        | "on_remove"
                        | "on_despawn"
                )
            }) {
                collect_paths(&item.value, &mut self.0);
            }
        }
    }

    fn configuration(metadata: &syn::Meta) -> Option<bool> {
        if metadata.path().is_ident("test") {
            return Some(false);
        }
        let syn::Meta::List(list) = metadata else {
            return None;
        };
        let parser = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
        let Ok(arguments) = parser.parse2(list.tokens.clone()) else {
            return None;
        };
        if list.path.is_ident("not") && arguments.len() == 1 {
            return Self::configuration(arguments.first().unwrap()).map(|value| !value);
        }
        let all = list.path.is_ident("all");
        if !all && !list.path.is_ident("any") {
            return None;
        }
        let mut unknown = false;
        for argument in arguments {
            match Self::configuration(&argument) {
                Some(value) if value != all => return Some(!all),
                Some(_) => {}
                None => unknown = true,
            }
        }
        if unknown { None } else { Some(all) }
    }
}

impl<'ast> Visit<'ast> for RegisteredSystems {
    fn visit_attribute(&mut self, attribute: &'ast Attribute) {
        self.component_metadata(&attribute.meta);
        visit::visit_attribute(self, attribute);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        match call.method.to_string().as_str() {
            "add_systems" => {
                if let Some(systems) = call.args.iter().nth(1) {
                    collect_paths(systems, &mut self.0);
                }
            }
            "add_observer" | "run_system_once" => {
                if let Some(system) = call.args.first() {
                    collect_paths(system, &mut self.0);
                }
            }
            _ => {}
        }
        visit::visit_expr_method_call(self, call);
    }
}
