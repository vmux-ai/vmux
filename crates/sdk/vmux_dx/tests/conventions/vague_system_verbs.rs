use std::collections::{BTreeMap, BTreeSet};

use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprMethodCall, FieldValue, File, FnArg, GenericArgument, ImplItem, Item,
    ItemFn, PathArguments, ReturnType, Stmt, TraitItem, Type,
};

use super::support::ast::{
    expr_attrs, impl_item_attrs, is_test_only_cfg, is_test_only_cfg_or_test, item_attrs,
    stmt_attrs, trait_item_attrs,
};
use super::support::ratchet::{
    assert_set_baseline_not_grown_vs_merge_base, evaluate_set_baseline_growth,
    parse_sorted_entries, read_baseline_file,
};
use super::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/vague_system_verbs.baseline";
const VAGUE_PREFIXES: &[&str] = &["handle_", "dispatch_", "process_"];

#[test]
fn production_systems_do_not_add_or_retain_stale_vague_verbs() {
    let baseline = parse_sorted_entries(
        &read_baseline_file(BASELINE_REL_PATH),
        false,
        validate_vague_verb_entry,
    )
    .expect("valid vague_system_verbs.baseline");
    let current = collect_workspace_vague_system_verbs();
    let (added, stale) = evaluate_vague_verb_ratchet(&current, &baseline);

    assert!(
        added.is_empty(),
        "new Bevy system(s) with vague `handle_` / `dispatch_` / `process_` prefix detected (shrink-only baseline in {BASELINE_REL_PATH}); rename to crisp domain/CRUD operation verbs (`load`, `create`, `update`, `sync`, `apply`, `remove`, `reconcile`, etc.):\n{}",
        added.join("\n")
    );
    assert!(
        stale.is_empty(),
        "stale entries in {BASELINE_REL_PATH}; remove renamed/deleted systems so the shrink-only baseline strictly shrinks:\n{}",
        stale.join("\n")
    );
}

#[test]
fn vague_system_verbs_baseline_is_sorted_valid_and_does_not_grow() {
    assert_set_baseline_not_grown_vs_merge_base(
        BASELINE_REL_PATH,
        false,
        true,
        validate_vague_verb_entry,
    );
}

#[test]
fn vague_system_verbs_flags_vague_systems_and_allows_crisp_verbs_callbacks_and_tests() {
    let source = r#"
        fn register(app: &mut App) {
            app.add_systems(
                Update,
                (load_items, handle_custom_param, dispatch_world),
            )
            .add_observer(process_trigger);
        }

        fn load_items(mut commands: Commands) {}

        fn sync_state(query: Query<&Foo>, res: Res<Bar>) {}

        fn apply_changes(trigger: On<ChangeEvent>, mut commands: Commands) {}

        fn handle_foo(mut commands: Commands, query: Query<&Foo>) {}

        fn dispatch_bar(mut reader: MessageReader<BarEvent>) {}

        fn process_baz(trigger: On<BazEvent>, res: ResMut<BazState>) {}

        fn handle_custom_param(mut custom: CustomSystemParam) {}

        fn dispatch_world(world: &mut World) {}

        fn process_trigger(trigger: On<MyTrigger>) {}

        fn handle_helper(ctx: &Context, value: u32) -> bool {
            let _ = (ctx, value);
            true
        }

        fn process_bytes(data: &[u8]) -> Vec<u8> {
            data.to_vec()
        }

        fn dispatch_unregistered_plain(id: u32) -> u32 {
            id
        }

        __COMP__
        fn handle_ui_component(res: Res<Bar>) -> __EL__ {
            todo!()
        }

        struct WireCallback;

        impl WireCallback {
            fn handle_message(&mut self, msg: u32) {
                let _ = msg;
            }
        }

        trait Handler {
            fn process_event(&self);
        }

        impl Handler for WireCallback {
            fn process_event(&self) {}
        }

        #[cfg(test)]
        fn handle_test_system(mut commands: Commands) {}

        #[test]
        fn dispatch_unit_test() {}

        #[cfg(test)]
        mod tests {
            fn process_in_test_mod(query: Query<&Foo>) {}
        }
    "#;
    let source = source
        .replace("__COMP__", "#[component]")
        .replace("__EL__", "Element");
    let file = syn::parse_file(&source).expect("parse vague_system_verbs fixture");
    let registered = collect_file_registered_systems(&file);
    let found =
        collect_file_vague_system_verbs("crates/sdk/vmux_demo/src/lib.rs", &file, &registered);

    assert_eq!(
        found,
        BTreeSet::from([
            "crates/sdk/vmux_demo/src/lib.rs|dispatch_bar".to_string(),
            "crates/sdk/vmux_demo/src/lib.rs|dispatch_world".to_string(),
            "crates/sdk/vmux_demo/src/lib.rs|handle_custom_param".to_string(),
            "crates/sdk/vmux_demo/src/lib.rs|handle_foo".to_string(),
            "crates/sdk/vmux_demo/src/lib.rs|process_baz".to_string(),
            "crates/sdk/vmux_demo/src/lib.rs|process_trigger".to_string(),
        ])
    );

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        fn handle_whole_file_test(mut commands: Commands) {}
        "#,
    )
    .expect("parse test-only file");
    let empty = BTreeSet::new();
    assert!(
        collect_file_vague_system_verbs("crates/sdk/vmux_demo/src/t.rs", &test_only_file, &empty)
            .is_empty()
    );
}

#[test]
fn vague_system_verbs_ratchet_rejects_growth_and_stale_entries() {
    let baseline = parse_sorted_entries(
        "crates/product/vmux_demo/src/a.rs|handle_old\ncrates/sdk/vmux_demo/src/b.rs|dispatch_keep\n",
        false,
        validate_vague_verb_entry,
    )
    .expect("valid baseline");

    let grown = BTreeSet::from([
        "crates/product/vmux_demo/src/a.rs|handle_old".to_string(),
        "crates/sdk/vmux_demo/src/b.rs|dispatch_keep".to_string(),
        "crates/sdk/vmux_demo/src/c.rs|process_new".to_string(),
    ]);
    let (added, stale) = evaluate_vague_verb_ratchet(&grown, &baseline);
    assert_eq!(
        added,
        vec!["crates/sdk/vmux_demo/src/c.rs|process_new".to_string()]
    );
    assert!(stale.is_empty());
    assert_eq!(
        evaluate_set_baseline_growth(&grown, &baseline, true).len(),
        1
    );

    let shrunk = BTreeSet::from(["crates/sdk/vmux_demo/src/b.rs|dispatch_keep".to_string()]);
    let (added, stale) = evaluate_vague_verb_ratchet(&shrunk, &baseline);
    assert!(added.is_empty());
    assert_eq!(
        stale,
        vec!["crates/product/vmux_demo/src/a.rs|handle_old".to_string()]
    );
    assert!(evaluate_set_baseline_growth(&shrunk, &baseline, true).is_empty());
}

fn validate_vague_verb_entry(entry: &str) -> Result<(), String> {
    let Some((rel, fn_name)) = entry.split_once('|') else {
        return Err(format!(
            "invalid baseline entry `{entry}` (expected `<rel_path>|<fn_name>`)"
        ));
    };
    if !rel.starts_with("crates/") || !rel.ends_with(".rs") {
        return Err(format!(
            "invalid baseline path `{rel}` (expected `crates/.../*.rs`)"
        ));
    }
    if fn_name.is_empty()
        || fn_name.contains('|')
        || fn_name.chars().any(char::is_whitespace)
        || !VAGUE_PREFIXES
            .iter()
            .any(|prefix| fn_name.starts_with(prefix))
    {
        return Err(format!(
            "invalid vague system name `{fn_name}` in `{entry}`"
        ));
    }
    Ok(())
}

fn evaluate_vague_verb_ratchet(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let added = current.difference(baseline).cloned().collect();
    let stale = baseline.difference(current).cloned().collect();
    (added, stale)
}

fn collect_workspace_vague_system_verbs() -> BTreeSet<String> {
    workspace_index().with_parsed_files(|workspace| {
        let mut registered_by_crate: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            let registered = collect_file_registered_systems(file);
            if !registered.is_empty() {
                registered_by_crate
                    .entry(meta.crate_root.clone())
                    .or_default()
                    .extend(registered);
            }
        }

        let empty = BTreeSet::new();
        let mut entries = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            let registered = registered_by_crate.get(&meta.crate_root).unwrap_or(&empty);
            entries.extend(collect_file_vague_system_verbs(
                &meta.rel_path,
                file,
                registered,
            ));
        }
        entries
    })
}

fn collect_file_registered_systems(file: &File) -> BTreeSet<String> {
    let mut visitor = RegisteredSystemVisitor::default();
    visitor.visit_file(file);
    visitor.names
}

#[derive(Default)]
struct RegisteredSystemVisitor {
    names: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for RegisteredSystemVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if !is_test_only_cfg_or_test(&file.attrs) {
            visit::visit_file(self, file);
        }
    }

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
            "add_systems" => {
                if let Some(systems) = call.args.iter().nth(1) {
                    collect_system_paths(systems, &mut self.names);
                }
            }
            "add_observer" => {
                if let Some(system) = call.args.first() {
                    collect_system_paths(system, &mut self.names);
                }
            }
            _ => {}
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn collect_system_paths(expr: &Expr, names: &mut BTreeSet<String>) {
    if is_test_only_cfg(expr_attrs(expr)) {
        return;
    }
    match expr {
        Expr::Array(array) => {
            for elem in &array.elems {
                collect_system_paths(elem, names);
            }
        }
        Expr::Call(call) => collect_system_paths(&call.func, names),
        Expr::Group(group) => collect_system_paths(&group.expr, names),
        Expr::MethodCall(call) => {
            collect_system_paths(&call.receiver, names);
            if matches!(
                call.method.to_string().as_str(),
                "run_if" | "distributive_run_if"
            ) {
                for arg in &call.args {
                    collect_system_paths(arg, names);
                }
            }
        }
        Expr::Paren(paren) => collect_system_paths(&paren.expr, names),
        Expr::Path(path) => {
            if let Some(segment) = path.path.segments.last() {
                names.insert(segment.ident.to_string());
            }
        }
        Expr::Reference(reference) => collect_system_paths(&reference.expr, names),
        Expr::Tuple(tuple) => {
            for elem in &tuple.elems {
                collect_system_paths(elem, names);
            }
        }
        _ => {}
    }
}

fn collect_file_vague_system_verbs(
    rel_path: &str,
    file: &File,
    registered: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut entries = BTreeSet::new();
    if is_test_only_cfg_or_test(&file.attrs) {
        return entries;
    }
    collect_module_vague_systems(rel_path, &file.items, registered, &mut entries);
    entries
}

fn collect_module_vague_systems(
    rel_path: &str,
    items: &[Item],
    registered: &BTreeSet<String>,
    entries: &mut BTreeSet<String>,
) {
    for item in items {
        match item {
            Item::Fn(func) => {
                if is_vague_bevy_system(func, registered) {
                    entries.insert(format!("{rel_path}|{}", func.sig.ident));
                }
            }
            Item::Mod(module) if !is_test_only_cfg_or_test(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_module_vague_systems(rel_path, nested, registered, entries);
                }
            }
            _ => {}
        }
    }
}

fn is_vague_bevy_system(func: &ItemFn, registered: &BTreeSet<String>) -> bool {
    if is_test_only_cfg_or_test(&func.attrs)
        || func.sig.asyncness.is_some()
        || returns_element(&func.sig.output)
        || has_component_attr(&func.attrs)
    {
        return false;
    }
    let name = func.sig.ident.to_string();
    if !VAGUE_PREFIXES.iter().any(|prefix| name.starts_with(prefix)) {
        return false;
    }

    let mut has_bevy_param = false;
    for arg in &func.sig.inputs {
        match arg {
            FnArg::Receiver(_) => return false,
            FnArg::Typed(pat_type) => {
                if is_test_only_cfg(&pat_type.attrs) {
                    continue;
                }
                if is_non_world_reference_type(&pat_type.ty) {
                    return false;
                }
                if type_has_bevy_system_param(&pat_type.ty) {
                    has_bevy_param = true;
                }
            }
        }
    }

    has_bevy_param || registered.contains(&name)
}

fn returns_element(output: &ReturnType) -> bool {
    let ReturnType::Type(_, ty) = output else {
        return false;
    };
    match ty.as_ref() {
        Type::Path(type_path) => type_path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "Element"),
        _ => false,
    }
}

fn has_component_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "component")
    })
}

fn is_non_world_reference_type(ty: &Type) -> bool {
    match ty {
        Type::Reference(reference) => !is_world_type(&reference.elem),
        Type::Group(group) => is_non_world_reference_type(&group.elem),
        Type::Paren(paren) => is_non_world_reference_type(&paren.elem),
        _ => false,
    }
}

fn is_world_type(ty: &Type) -> bool {
    match ty {
        Type::Group(group) => is_world_type(&group.elem),
        Type::Paren(paren) => is_world_type(&paren.elem),
        Type::Path(type_path) => type_path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "World"),
        _ => false,
    }
}

fn type_has_bevy_system_param(ty: &Type) -> bool {
    match ty {
        Type::Group(group) => type_has_bevy_system_param(&group.elem),
        Type::Paren(paren) => type_has_bevy_system_param(&paren.elem),
        Type::Tuple(tuple) => tuple.elems.iter().any(type_has_bevy_system_param),
        Type::Path(type_path) => {
            let Some(segment) = type_path.path.segments.last() else {
                return false;
            };
            if matches!(
                segment.ident.to_string().as_str(),
                "Query"
                    | "Single"
                    | "Populated"
                    | "Commands"
                    | "Res"
                    | "ResMut"
                    | "MessageReader"
                    | "PopulatedMessageReader"
                    | "MessageWriter"
                    | "MessageMutator"
                    | "EventReader"
                    | "EventWriter"
                    | "Local"
                    | "NonSend"
                    | "NonSendMut"
            ) {
                return true;
            }
            if matches!(segment.ident.to_string().as_str(), "On" | "In")
                && matches!(segment.arguments, PathArguments::AngleBracketed(_))
            {
                return true;
            }
            if matches!(
                segment.ident.to_string().as_str(),
                "Option" | "ParamSet" | "If" | "StaticSystemParam"
            ) && let PathArguments::AngleBracketed(args) = &segment.arguments
            {
                return args.args.iter().any(|arg| match arg {
                    GenericArgument::Type(inner) => type_has_bevy_system_param(inner),
                    _ => false,
                });
            }
            false
        }
        _ => false,
    }
}
