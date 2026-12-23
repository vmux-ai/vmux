use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, File, ImplItem, Item, ItemTrait, Meta, Stmt, Token, TraitItem};

use super::{Workspace, walk_production_sources};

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
    ("crates/sdk/vmux_api/src/ui_state.rs", "UiState"),
    ("crates/sdk/vmux_api/src/ui_state.rs", "UiStatePatch"),
    ("crates/sdk/vmux_api/src/ui_state.rs", "UiStateProjection"),
    ("crates/sdk/vmux_ecs/src/types.rs", "Schema"),
    ("crates/sdk/vmux_feature/src/settings.rs", "SettingsSection"),
    (
        "crates/sdk/vmux_store/src/file_store/types.rs",
        "FileStoreCodec",
    ),
    ("crates/sdk/vmux_store/src/schema.rs", "Schema"),
    ("crates/sdk/vmux_tool/src/registry.rs", "ToolInput"),
];

#[test]
fn production_sources_do_not_add_or_retain_stale_non_allowlisted_traits() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let baseline = parse_baseline(&baseline_text).expect("valid trait_policy.baseline");
    let current = collect_workspace_non_allowlisted_traits(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "production sources in crates/**/src/ must not add non-allowlisted `trait` declarations or retain stale entries in {BASELINE_REL_PATH} (VMX-999); use canonical ECS components, messages, and OS-gated plugins instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn trait_policy_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let current = parse_baseline(&current_text).expect("valid trait_policy.baseline");

    for pair in ALLOWLISTED_TRAITS.windows(2) {
        assert!(
            pair[0] < pair[1],
            "ALLOWLISTED_TRAITS must be strictly sorted and deduplicated: {:?} before {:?}",
            pair[0],
            pair[1]
        );
    }

    let all_workspace_traits = collect_workspace_all_traits(&root);
    for &(rel, trait_name) in ALLOWLISTED_TRAITS {
        assert!(
            all_workspace_traits.contains(&(rel.to_string(), trait_name.to_string())),
            "stale allowlisted trait `{rel}::{trait_name}` no longer exists in workspace"
        );
    }

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base trait_policy.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add entries to {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn trait_policy_allows_metadata_codecs_rejects_backend_ports_and_ignores_tests() {
    let allowlisted_bin = syn::parse_file(
        r#"
        pub trait BinEvent: 'static {
            const ID: &'static str;
        }
        pub trait HostEvent: BinEvent {}
        pub trait UiEvent: BinEvent {}
        pub trait AgentRequestContract: BinEvent {}
        "#,
    )
    .expect("parse allowlisted bin_event");
    assert!(
        collect_non_allowlisted_traits("crates/sdk/vmux_api/src/bin_event.rs", &allowlisted_bin)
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
fn trait_policy_ratchet_rejects_new_stale_and_baseline_growth_and_allows_shrink_and_promotion() {
    let baseline = parse_baseline(
        "crates/product/vmux_a/src/backend.rs::StoragePort\n\
         crates/sdk/vmux_b/src/platform.rs::DemoPlatform\n",
    )
    .expect("valid baseline");

    assert!(evaluate_source_ratchet(&baseline, &baseline).is_empty());

    let mut with_new = baseline.clone();
    with_new.insert((
        "crates/sdk/vmux_c/src/lib.rs".to_string(),
        "NewBackend".to_string(),
    ));
    let new_violations = evaluate_source_ratchet(&with_new, &baseline);
    assert_eq!(new_violations.len(), 1);
    assert!(new_violations[0].contains("crates/sdk/vmux_c/src/lib.rs::NewBackend"));

    let shrunk_source = BTreeSet::from([(
        "crates/product/vmux_a/src/backend.rs".to_string(),
        "StoragePort".to_string(),
    )]);
    let stale_violations = evaluate_source_ratchet(&shrunk_source, &baseline);
    assert_eq!(stale_violations.len(), 1);
    assert!(stale_violations[0].contains("stale"));
    assert!(stale_violations[0].contains("crates/sdk/vmux_b/src/platform.rs::DemoPlatform"));

    let shrunk_baseline = parse_baseline("crates/product/vmux_a/src/backend.rs::StoragePort\n")
        .expect("valid shrunk baseline");
    assert!(evaluate_source_ratchet(&shrunk_source, &shrunk_baseline).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/product/vmux_a/src/backend.rs::StoragePort\n\
         crates/sdk/vmux_b/src/platform.rs::DemoPlatform\n\
         crates/sdk/vmux_c/src/lib.rs::NewBackend\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        1
    );

    let promoted = parse_baseline(
        "crates/sdk/vmux_a/src/backend.rs::StoragePort\n\
         crates/sdk/vmux_b/src/platform.rs::DemoPlatform\n",
    )
    .expect("valid promoted");
    assert!(evaluate_baseline_growth(&promoted, &baseline).is_empty());

    let promoted_duplicated = parse_baseline(
        "crates/product/vmux_a/src/backend.rs::StoragePort\n\
         crates/sdk/vmux_a/src/backend.rs::StoragePort\n\
         crates/sdk/vmux_b/src/platform.rs::DemoPlatform\n",
    )
    .expect("valid promoted duplicated");
    assert_eq!(
        evaluate_baseline_growth(&promoted_duplicated, &baseline).len(),
        1
    );
}

#[test]
fn trait_policy_baseline_parser_rejects_invalid_unsorted_and_allowlisted_entries() {
    assert!(
        parse_baseline(
            "crates/sdk/vmux_b/src/a.rs::Foo\n\
             crates/sdk/vmux_a/src/a.rs::Foo\n"
        )
        .is_err()
    );
    assert!(
        parse_baseline(
            "crates/sdk/vmux_a/src/a.rs::Foo\n\
             crates/sdk/vmux_a/src/a.rs::Foo\n"
        )
        .is_err()
    );
    assert!(parse_baseline("crates/sdk/vmux_api/src/bin_event.rs::BinEvent\n").is_err());
    assert!(parse_baseline("website/src/a.rs::Foo\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/tests/a.rs::Foo\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs::Foo::Bar\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs::123Bad\n").is_err());
}

fn collect_workspace_all_traits(root: &Path) -> BTreeSet<(String, String)> {
    let mut traits = BTreeSet::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        if !has_src_component(rel_path) {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        for trait_name in collect_file_traits(&file) {
            traits.insert((rel.clone(), trait_name));
        }
    });
    traits
}

fn collect_workspace_non_allowlisted_traits(root: &Path) -> BTreeSet<(String, String)> {
    collect_workspace_all_traits(root)
        .into_iter()
        .filter(|(rel, trait_name)| !is_allowlisted_trait(rel, trait_name))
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

fn has_src_component(rel: &Path) -> bool {
    rel.components()
        .any(|component| component.as_os_str() == "src")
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
        let attrs = match stmt {
            Stmt::Local(local) => local.attrs.as_slice(),
            Stmt::Macro(stmt_macro) => stmt_macro.attrs.as_slice(),
            Stmt::Expr(expr, _) => expr_attrs(expr),
            Stmt::Item(_) => &[],
        };
        if is_test_only_cfg(attrs) {
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if is_test_only_cfg(expr_attrs(expr)) {
            return;
        }
        visit::visit_expr(self, expr);
    }
}

fn evaluate_source_ratchet(
    current: &BTreeSet<(String, String)>,
    baseline: &BTreeSet<(String, String)>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for entry in current {
        if !baseline.contains(entry) {
            violations.push(format!(
                "{}::{}: new non-allowlisted production trait (not in {BASELINE_REL_PATH})",
                entry.0, entry.1
            ));
        }
    }
    for entry in baseline {
        if !current.contains(entry) {
            violations.push(format!(
                "{}::{}: stale baseline entry (trait removed from source); remove from {BASELINE_REL_PATH}",
                entry.0, entry.1
            ));
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeSet<(String, String)>,
    base: &BTreeSet<(String, String)>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for entry in current {
        if !lookup_base_entry(entry, current, base) {
            violations.push(format!("{}::{}: new baseline entry", entry.0, entry.1));
        }
    }
    violations
}

fn lookup_base_entry(
    key: &(String, String),
    current: &BTreeSet<(String, String)>,
    base: &BTreeSet<(String, String)>,
) -> bool {
    if base.contains(key) {
        return true;
    }
    let Some(rest) = key.0.strip_prefix("crates/sdk/") else {
        return false;
    };
    for old_prefix in ["crates/product/", "crates/product/feature/"] {
        let old_key = (format!("{old_prefix}{rest}"), key.1.clone());
        if !current.contains(&old_key) && base.contains(&old_key) {
            return true;
        }
    }
    false
}

fn parse_baseline(content: &str) -> Result<BTreeSet<(String, String)>, String> {
    let mut entries = BTreeSet::new();
    let mut previous: Option<(&str, &str)> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let line_no = index + 1;
        let Some((path, trait_name)) = line.split_once("::") else {
            return Err(format!(
                "line {line_no}: invalid baseline entry `{line}` (expected `<crates/.../src/.../*.rs>::<TraitName>`)"
            ));
        };
        if !path.starts_with("crates/")
            || !path.contains("/src/")
            || !path.ends_with(".rs")
            || !is_valid_ident(trait_name)
        {
            return Err(format!(
                "line {line_no}: invalid baseline entry `{line}` (expected `<crates/.../src/.../*.rs>::<TraitName>`)"
            ));
        }
        if is_allowlisted_trait(path, trait_name) {
            return Err(format!(
                "line {line_no}: allowlisted trait `{line}` must not appear in {BASELINE_REL_PATH}"
            ));
        }
        let order_key = (path, trait_name);
        if let Some(prev) = previous
            && order_key <= prev
        {
            return Err(format!(
                "line {line_no}: baseline must be strictly sorted and deduplicated (`{}::{}` after `{}::{}`)",
                path, trait_name, prev.0, prev.1
            ));
        }
        previous = Some(order_key);
        entries.insert((path.to_string(), trait_name.to_string()));
    }
    Ok(entries)
}

fn is_valid_ident(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).ok())
        .flatten()
}

fn resolve_base_ref(root: &Path) -> String {
    Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"))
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
        Expr::Array(node) => &node.attrs,
        Expr::Assign(node) => &node.attrs,
        Expr::Async(node) => &node.attrs,
        Expr::Await(node) => &node.attrs,
        Expr::Binary(node) => &node.attrs,
        Expr::Block(node) => &node.attrs,
        Expr::Break(node) => &node.attrs,
        Expr::Call(node) => &node.attrs,
        Expr::Cast(node) => &node.attrs,
        Expr::Closure(node) => &node.attrs,
        Expr::Const(node) => &node.attrs,
        Expr::Continue(node) => &node.attrs,
        Expr::Field(node) => &node.attrs,
        Expr::ForLoop(node) => &node.attrs,
        Expr::Group(node) => &node.attrs,
        Expr::If(node) => &node.attrs,
        Expr::Index(node) => &node.attrs,
        Expr::Let(node) => &node.attrs,
        Expr::Lit(node) => &node.attrs,
        Expr::Loop(node) => &node.attrs,
        Expr::Macro(node) => &node.attrs,
        Expr::Match(node) => &node.attrs,
        Expr::MethodCall(node) => &node.attrs,
        Expr::Paren(node) => &node.attrs,
        Expr::Path(node) => &node.attrs,
        Expr::Range(node) => &node.attrs,
        Expr::Reference(node) => &node.attrs,
        Expr::Repeat(node) => &node.attrs,
        Expr::Return(node) => &node.attrs,
        Expr::Struct(node) => &node.attrs,
        Expr::Try(node) => &node.attrs,
        Expr::TryBlock(node) => &node.attrs,
        Expr::Tuple(node) => &node.attrs,
        Expr::Unary(node) => &node.attrs,
        Expr::Unsafe(node) => &node.attrs,
        Expr::While(node) => &node.attrs,
        Expr::Yield(node) => &node.attrs,
        _ => &[],
    }
}

fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "test")
    })
}

fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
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
        items.len() == 1 && cfg_requires_test(&items[0])
    })
}

fn cfg_requires_test(meta: &Meta) -> bool {
    if meta.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if list.path.is_ident("not") {
        return false;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("all") {
        return items.iter().any(cfg_requires_test);
    }
    if list.path.is_ident("any") {
        return !items.is_empty() && items.iter().all(cfg_requires_test);
    }
    false
}
