#![deny(warnings)]

use compiler_inputs::{CurrentCompilerInputs, InputOwner};
use module_layout::audit_module_layout;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use syn::{Attribute, Expr};

#[path = "conventions/app_facade.rs"]
mod app_facade;
#[path = "conventions/app_world_wrapper.rs"]
mod app_world_wrapper;
#[path = "conventions/blocking_io.rs"]
mod blocking_io;
#[path = "conventions/browser_boundaries.rs"]
mod browser_boundaries;
#[path = "conventions/cargo_capability_gates.rs"]
mod cargo_capability_gates;
#[path = "conventions/cli_isolation.rs"]
mod cli_isolation;
#[path = "conventions/clippy_dead_code_allows.rs"]
mod clippy_dead_code_allows;
#[path = "../src/compiler_inputs.rs"]
mod compiler_inputs;
#[path = "conventions/component_naming.rs"]
mod component_naming;
#[path = "conventions/crate_boundaries.rs"]
mod crate_boundaries;
#[path = "conventions/dag_boundaries.rs"]
mod dag_boundaries;
#[path = "conventions/dependency_hygiene.rs"]
mod dependency_hygiene;
#[path = "conventions/diff_boundary.rs"]
mod diff_boundary;
#[path = "conventions/driver_purity.rs"]
mod driver_purity;
#[path = "conventions/drop_handle_purity.rs"]
mod drop_handle_purity;
#[path = "conventions/dx_isolation.rs"]
mod dx_isolation;
#[path = "conventions/ecs_product_purity.rs"]
mod ecs_product_purity;
#[path = "conventions/entity_relationships.rs"]
mod entity_relationships;
#[path = "conventions/env_var.rs"]
mod env_var;
#[path = "conventions/feature_crate_layout.rs"]
mod feature_crate_layout;
#[path = "conventions/feature_sibling_deps.rs"]
mod feature_sibling_deps;
#[path = "conventions/feature_ui_gating.rs"]
mod feature_ui_gating;
#[path = "conventions/file_size.rs"]
mod file_size;
#[path = "conventions/flag_manifests.rs"]
mod flag_manifests;
#[path = "conventions/free_fn_debt.rs"]
mod free_fn_debt;
#[path = "conventions/function_scope.rs"]
mod function_scope;
#[path = "conventions/global_state.rs"]
mod global_state;
#[path = "conventions/import_hygiene.rs"]
mod import_hygiene;
#[path = "conventions/inventory_registries.rs"]
mod inventory_registries;
#[path = "conventions/job_trait.rs"]
mod job_trait;
#[path = "conventions/layout_boundaries.rs"]
mod layout_boundaries;
#[path = "conventions/long_chain.rs"]
mod long_chain;
#[path = "conventions/lsp_boundaries.rs"]
mod lsp_boundaries;
#[path = "conventions/micro_plugins.rs"]
mod micro_plugins;
#[path = "conventions/module_layout.rs"]
mod module_layout;
#[path = "conventions/non_driver_impl.rs"]
mod non_driver_impl;
#[path = "conventions/platform_isolation.rs"]
mod platform_isolation;
#[path = "conventions/platform_purity.rs"]
mod platform_purity;
#[path = "conventions/plugin_bootstrap.rs"]
mod plugin_bootstrap;
#[path = "conventions/plugin_structure.rs"]
mod plugin_structure;
#[path = "conventions/product_panic_safety.rs"]
mod product_panic_safety;
#[path = "conventions/pure_data_debt.rs"]
mod pure_data_debt;
#[path = "conventions/query_type_alias.rs"]
mod query_type_alias;
#[path = "conventions/ratchet_baseline.rs"]
mod ratchet_baseline;
#[path = "conventions/resource_discipline.rs"]
mod resource_discipline;
#[path = "conventions/resource_hygiene.rs"]
mod resource_hygiene;
#[path = "conventions/safety_guards.rs"]
mod safety_guards;
#[path = "conventions/sdk_api_tier1.rs"]
mod sdk_api_tier1;
#[path = "conventions/sdk_api_tier2.rs"]
mod sdk_api_tier2;
#[path = "conventions/sdk_api_visibility.rs"]
mod sdk_api_visibility;
#[path = "conventions/sdk_product_gating.rs"]
mod sdk_product_gating;
#[path = "conventions/sdk_publish.rs"]
mod sdk_publish;
#[path = "conventions/sdk_result_string.rs"]
mod sdk_result_string;
#[path = "conventions/sdk_unwrap_used.rs"]
mod sdk_unwrap_used;
#[path = "conventions/shared_lock.rs"]
mod shared_lock;
#[path = "conventions/storage_layout.rs"]
mod storage_layout;
#[path = "conventions/support.rs"]
mod support;
#[path = "conventions/system_composability.rs"]
mod system_composability;
#[path = "conventions/system_param_arity.rs"]
mod system_param_arity;
#[path = "conventions/system_set_boundaries.rs"]
mod system_set_boundaries;
#[path = "conventions/tui_boundaries.rs"]
mod tui_boundaries;
#[path = "conventions/ui_events.rs"]
mod ui_events;
#[path = "conventions/ui_state.rs"]
mod ui_state;
#[path = "conventions/ui_tokens.rs"]
mod ui_tokens;
#[path = "conventions/unused_deps.rs"]
mod unused_deps;
#[path = "conventions/vague_system_verbs.rs"]
mod vague_system_verbs;
#[path = "conventions/vmux_lint_allows.rs"]
mod vmux_lint_allows;

struct Workspace(PathBuf);

impl Workspace {
    fn current() -> Self {
        let directory = env::current_dir().expect("current test directory");
        for path in directory.ancestors() {
            if path.join("Cargo.toml").is_file() && path.join("crates").is_dir() {
                return Self(path.to_path_buf());
            }
        }
        panic!("source audits must run inside the workspace");
    }
}

fn collect_paths(expression: &Expr, names: &mut BTreeSet<String>) {
    match expression {
        Expr::Array(array) => {
            for element in &array.elems {
                collect_paths(element, names);
            }
        }
        Expr::Call(call) => collect_paths(&call.func, names),
        Expr::Group(group) => collect_paths(&group.expr, names),
        Expr::MethodCall(call) => {
            collect_paths(&call.receiver, names);
            if matches!(
                call.method.to_string().as_str(),
                "run_if" | "distributive_run_if"
            ) {
                for argument in &call.args {
                    collect_paths(argument, names);
                }
            }
        }
        Expr::Paren(paren) => collect_paths(&paren.expr, names),
        Expr::Path(path) => {
            if let Some(segment) = path.path.segments.last() {
                names.insert(segment.ident.to_string());
            }
        }
        Expr::Reference(reference) => collect_paths(&reference.expr, names),
        Expr::Tuple(tuple) => {
            for element in &tuple.elems {
                collect_paths(element, names);
            }
        }
        _ => {}
    }
}

fn walk(dir: &Path, visit: &mut dyn FnMut(&Path, &str)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            walk(&path, visit);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs")
            && InputOwner::from((CurrentCompilerInputs::default().0, path.as_path()))
                .0
                .is_none()
            && let Ok(source) = fs::read_to_string(&path)
        {
            visit(&path, &source);
        }
    }
}

fn cfg_test(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        if !attribute.path().is_ident("cfg") {
            return false;
        }
        let syn::Meta::List(list) = &attribute.meta else {
            return false;
        };
        list.tokens
            .to_string()
            .split(|character: char| !character.is_alphanumeric() && character != '_')
            .any(|segment| segment == "test")
    })
}

fn test_source(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == "tests")
        || path.file_stem().and_then(|name| name.to_str()) == Some("tests")
}
