use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Block, Expr, ExprCall, FieldValue, File, GenericArgument, ImplItem, Item, ItemMod, Macro,
    PathArguments, Stmt, Token, TraitItem, Type, UseTree,
};

use super::support::ast::{
    expr_attrs, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs, trait_item_attrs,
};
use super::support::ratchet::{
    assert_count_baseline_not_grown_vs_merge_base, evaluate_count_ratchet, parse_sorted_counts,
    read_baseline_file,
};
use super::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/shared_lock.baseline";

#[test]
fn production_sources_do_not_add_or_retain_stale_shared_locks() {
    let baseline = parse_sorted_counts(
        &read_baseline_file(BASELINE_REL_PATH),
        false,
        validate_crates_rs_path,
    )
    .expect("valid shared_lock.baseline");
    let current = collect_workspace_shared_locks();
    let violations = evaluate_count_ratchet(
        &current,
        &baseline,
        "production `Arc<Mutex/RwLock>` site(s)",
        BASELINE_REL_PATH,
    );
    assert!(
        violations.is_empty(),
        "production sources must not add new ad-hoc `Arc<Mutex<...>>` / `Arc<RwLock<...>>` domain state or retain stale entries in {BASELINE_REL_PATH} (VMX-1006); use canonical ECS components/resources or `ChannelSender<T>` / `AsyncChannel<T>`:\n{}",
        violations.join("\n")
    );
}

#[test]
fn shared_lock_baseline_is_sorted_valid_and_does_not_grow() {
    assert_count_baseline_not_grown_vs_merge_base(
        BASELINE_REL_PATH,
        false,
        true,
        validate_crates_rs_path,
    );
}

#[test]
fn shared_lock_detects_types_constructors_qualified_paths_and_ignores_tests() {
    let source = r#"
        use std::sync::{Arc, Mutex, RwLock};
        struct State {
            a: Arc<Mutex<u32>>,
            b: Arc<RwLock<String>>,
            c: std::sync::Arc<std::sync::Mutex<u32>>,
            d: Arc<tokio::sync::Mutex<u32>>,
            e: Arc<tokio::sync::RwLock<u32>>,
            f: Arc<parking_lot::Mutex<u32>>,
            g: Arc<parking_lot::RwLock<u32>>,
            h: Arc<std::sync::atomic::AtomicBool>,
        }
        fn make() {
            let _ = Arc::new(Mutex::new(1u32));
            let _ = Arc::new(RwLock::new(2u32));
            let _ = std::sync::Arc::new(tokio::sync::Mutex::new(3u32));
            let _ = Arc::new(parking_lot::RwLock::new(4u32));
            let _ = Arc::new(Mutex::<u32>::default());
            let _ = Arc::<Mutex<u32>>::new(Mutex::new(5u32));
            let _ = vec![Arc::new(Mutex::new(6u32))];
            let _ = format!("Arc<Mutex<u32>> Arc::new(Mutex::new(0))");
        }
        #[cfg(test)]
        fn cfg_test_fn() { let _: Arc<Mutex<u32>> = Arc::new(Mutex::new(0)); }
        #[test]
        fn unit_test_fn() { let _: Arc<RwLock<u32>> = Arc::new(RwLock::new(0)); }
        #[cfg(test)]
        mod tests {
            use std::sync::{Arc, Mutex, RwLock};
            struct TestState(Arc<Mutex<Vec<u32>>>, Arc<RwLock<u32>>);
            fn make_test() { let _ = Arc::new(Mutex::new(Vec::<u32>::new())); }
        }
    "#;
    assert_eq!(count_shared_locks(&syn::parse_file(source).unwrap()), 14);
    let test_only = "#![cfg(test)]\nuse std::sync::{Arc, Mutex};\nfn t() { let _: Arc<Mutex<u32>> = Arc::new(Mutex::new(1)); }";
    assert_eq!(count_shared_locks(&syn::parse_file(test_only).unwrap()), 0);
}

#[test]
fn shared_lock_tracks_aliases_and_shadowing_without_false_positives() {
    let aliased = r#"
        use std::sync::{Arc as Shared, Mutex as SyncLock};
        use tokio::sync::RwLock as AsyncRw;
        struct Aliased { a: Shared<SyncLock<u32>>, b: Shared<AsyncRw<u32>> }
        fn build() { let _ = Shared::new(SyncLock::new(1u32)); }
    "#;
    assert_eq!(count_shared_locks(&syn::parse_file(aliased).unwrap()), 3);
    let clean = r#"
        use std::sync::{Arc, Mutex};
        struct LocalMutex<T>(T);
        mod shadowed {
            use std::sync::Arc;
            struct Mutex<T>(T);
            struct Local(Arc<Mutex<u32>>);
        }
        struct Plain { a: Mutex<u32>, b: Arc<String>, c: Arc<LocalMutex<u32>> }
        fn make() { let _ = Arc::new(String::new()); let _ = Mutex::new(1u32); }
    "#;
    assert_eq!(count_shared_locks(&syn::parse_file(clean).unwrap()), 0);
}

fn validate_crates_rs_path(path: &str) -> Result<(), String> {
    if !path.starts_with("crates/") || !path.ends_with(".rs") {
        return Err(format!(
            "invalid baseline path `{path}` (expected `<crates/.../*.rs>`)"
        ));
    }
    Ok(())
}

fn collect_workspace_shared_locks() -> BTreeMap<String, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            let count = count_shared_locks(file);
            if count > 0 {
                counts.insert(meta.rel_path.clone(), count);
            }
        }
        counts
    })
}

fn count_shared_locks(file: &File) -> usize {
    let mut visitor = SharedLockVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Clone, Default)]
struct LockImports {
    arc_names: BTreeSet<String>,
    lock_names: BTreeSet<String>,
    shadowed_arc: bool,
    shadowed_mutex: bool,
    shadowed_rwlock: bool,
    sync_modules: BTreeSet<String>,
}

#[derive(Default)]
struct SharedLockVisitor {
    scopes: Vec<LockImports>,
    count: usize,
}

impl SharedLockVisitor {
    fn current_scope(&self) -> Option<&LockImports> {
        self.scopes.last()
    }
}

impl<'ast> Visit<'ast> for SharedLockVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if is_test_only_cfg(&file.attrs) {
            return;
        }
        self.scopes.push(collect_module_imports(&file.items, None));
        visit::visit_file(self, file);
        self.scopes.pop();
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
        if let Some((_, items)) = &module.content {
            let scope = collect_module_imports(items, self.current_scope());
            self.scopes.push(scope);
            visit::visit_item_mod(self, module);
            self.scopes.pop();
        }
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

    fn visit_block(&mut self, block: &'ast Block) {
        let has_local_use = block.stmts.iter().any(|stmt| {
            matches!(stmt, Stmt::Item(Item::Use(item_use)) if !is_test_only_cfg(&item_use.attrs))
        });
        if !has_local_use {
            visit::visit_block(self, block);
            return;
        }
        let mut scope = self.current_scope().cloned().unwrap_or_default();
        let parent = self.current_scope();
        for stmt in &block.stmts {
            if let Stmt::Item(Item::Use(item_use)) = stmt
                && !is_test_only_cfg(&item_use.attrs)
            {
                let mut prefix = Vec::new();
                collect_use_tree(&mut prefix, &item_use.tree, &mut scope, parent);
            }
        }
        self.scopes.push(scope);
        visit::visit_block(self, block);
        self.scopes.pop();
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let attrs = match stmt {
            Stmt::Local(local) => local.attrs.as_slice(),
            Stmt::Macro(stmt_macro) => stmt_macro.attrs.as_slice(),
            Stmt::Expr(expr, _) => expr_attrs(expr),
            Stmt::Item(_) => &[],
        };
        if !is_test_only_cfg(attrs) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if !is_test_only_cfg(expr_attrs(expr)) {
            visit::visit_expr(self, expr);
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if let Some(scope) = self.current_scope()
            && path_has_arc_lock(path, scope)
        {
            self.count += 1;
        }
        visit::visit_path(self, path);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Some(scope) = self.current_scope()
            && is_arc_lock_constructor(call, scope)
        {
            self.count += 1;
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let parser = Punctuated::<Expr, Token![,]>::parse_terminated;
        if let Ok(exprs) = parser.parse2(mac.tokens.clone()) {
            for expr in &exprs {
                self.visit_expr(expr);
            }
            return;
        }
        if let Some(scope) = self.current_scope() {
            self.count += count_locks_in_tokens(mac.tokens.clone(), scope);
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
}

fn collect_module_imports(items: &[Item], parent: Option<&LockImports>) -> LockImports {
    let mut scope = LockImports::default();
    for item in items {
        if let Item::Use(item_use) = item
            && !is_test_only_cfg(&item_use.attrs)
        {
            let mut prefix = Vec::new();
            collect_use_tree(&mut prefix, &item_use.tree, &mut scope, parent);
        }
    }
    for item in items {
        let name = match item {
            Item::Struct(node) if !is_test_only_cfg(&node.attrs) => Some(node.ident.to_string()),
            Item::Enum(node) if !is_test_only_cfg(&node.attrs) => Some(node.ident.to_string()),
            Item::Type(node) if !is_test_only_cfg(&node.attrs) => Some(node.ident.to_string()),
            _ => None,
        };
        if let Some(name) = name {
            shadow_local_type(&mut scope, &name);
        }
    }
    scope
}

fn shadow_local_type(scope: &mut LockImports, name: &str) {
    scope.arc_names.remove(name);
    scope.lock_names.remove(name);
    match name {
        "Arc" => scope.shadowed_arc = true,
        "Mutex" => scope.shadowed_mutex = true,
        "RwLock" => scope.shadowed_rwlock = true,
        _ => {}
    }
}

fn collect_use_tree(
    prefix: &mut Vec<String>,
    tree: &UseTree,
    scope: &mut LockImports,
    parent: Option<&LockImports>,
) {
    match tree {
        UseTree::Path(node) => {
            prefix.push(node.ident.to_string());
            collect_use_tree(prefix, &node.tree, scope, parent);
            prefix.pop();
        }
        UseTree::Group(group) => {
            for item in &group.items {
                collect_use_tree(prefix, item, scope, parent);
            }
        }
        UseTree::Name(name) => {
            record_use_binding(prefix, &name.ident.to_string(), None, scope, parent);
        }
        UseTree::Rename(rename) => {
            let alias = rename.rename.to_string();
            if alias != "_" {
                record_use_binding(
                    prefix,
                    &rename.ident.to_string(),
                    Some(&alias),
                    scope,
                    parent,
                );
            }
        }
        UseTree::Glob(_) => record_glob_binding(prefix, scope, parent),
    }
}

fn record_glob_binding(prefix: &[String], scope: &mut LockImports, parent: Option<&LockImports>) {
    if is_arc_module_prefix(prefix) {
        scope.arc_names.insert("Arc".to_string());
        scope.shadowed_arc = false;
    }
    if is_lock_module_prefix(prefix) {
        scope
            .lock_names
            .extend(["Mutex", "RwLock"].map(str::to_string));
        scope.shadowed_mutex = false;
        scope.shadowed_rwlock = false;
    }
    if prefix == ["super"]
        && let Some(parent) = parent
    {
        scope.arc_names.extend(parent.arc_names.iter().cloned());
        scope.lock_names.extend(parent.lock_names.iter().cloned());
        scope
            .sync_modules
            .extend(parent.sync_modules.iter().cloned());
        scope.shadowed_arc |= parent.shadowed_arc && !scope.arc_names.contains("Arc");
        scope.shadowed_mutex |= parent.shadowed_mutex && !scope.lock_names.contains("Mutex");
        scope.shadowed_rwlock |= parent.shadowed_rwlock && !scope.lock_names.contains("RwLock");
    }
}

fn record_use_binding(
    prefix: &[String],
    orig: &str,
    alias: Option<&str>,
    scope: &mut LockImports,
    parent: Option<&LockImports>,
) {
    let bound = alias.unwrap_or(orig);
    if is_arc_module_prefix(prefix) && orig == "Arc" {
        scope.arc_names.insert(bound.to_string());
        if bound == "Arc" {
            scope.shadowed_arc = false;
        }
        return;
    }
    if is_lock_module_prefix(prefix) && matches!(orig, "Mutex" | "RwLock") {
        scope.lock_names.insert(bound.to_string());
        if bound == "Mutex" {
            scope.shadowed_mutex = false;
        } else if bound == "RwLock" {
            scope.shadowed_rwlock = false;
        }
        return;
    }
    if (is_lock_module_prefix(prefix) && orig == "self")
        || matches!(prefix, [root] if matches!(root.as_str(), "std" | "alloc" | "tokio") && orig == "sync")
    {
        let module = if orig == "self" {
            alias.unwrap_or_else(|| prefix.last().map(String::as_str).unwrap_or("sync"))
        } else {
            bound
        };
        scope.sync_modules.insert(module.to_string());
        return;
    }
    if prefix == ["super"]
        && let Some(parent) = parent
    {
        if parent.arc_names.contains(orig) {
            scope.arc_names.insert(bound.to_string());
        }
        if parent.lock_names.contains(orig) {
            scope.lock_names.insert(bound.to_string());
        }
        if parent.sync_modules.contains(orig) {
            scope.sync_modules.insert(bound.to_string());
        }
        return;
    }
    shadow_local_type(scope, bound);
}

fn is_arc_module_prefix(prefix: &[String]) -> bool {
    let parts: Vec<&str> = prefix.iter().map(String::as_str).collect();
    matches!(
        parts.as_slice(),
        ["std", "sync"] | ["alloc", "sync"] | ["sync"]
    )
}

fn is_lock_module_prefix(prefix: &[String]) -> bool {
    let parts: Vec<&str> = prefix.iter().map(String::as_str).collect();
    matches!(
        parts.as_slice(),
        ["std", "sync"] | ["tokio", "sync"] | ["parking_lot"] | ["async_lock"] | ["sync"]
    )
}

fn path_has_arc_lock(path: &syn::Path, scope: &LockImports) -> bool {
    for (index, segment) in path.segments.iter().enumerate() {
        let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
            continue;
        };
        let prefix: Vec<String> = path
            .segments
            .iter()
            .take(index + 1)
            .map(|part| part.ident.to_string())
            .collect();
        if !is_arc_path(&prefix, path.leading_colon.is_some(), scope) {
            continue;
        }
        if let Some(GenericArgument::Type(inner)) = arguments.args.first()
            && is_lock_type(inner, scope)
        {
            return true;
        }
    }
    false
}

fn is_lock_type(ty: &Type, scope: &LockImports) -> bool {
    let Type::Path(type_path) = unwrap_type(ty) else {
        return false;
    };
    if type_path.qself.is_some() {
        return false;
    }
    let segments = path_idents(&type_path.path);
    is_lock_path(&segments, type_path.path.leading_colon.is_some(), scope)
}

fn is_arc_lock_constructor(call: &ExprCall, scope: &LockImports) -> bool {
    let Expr::Path(expr_path) = unwrap_expr(&call.func) else {
        return false;
    };
    if expr_path.qself.is_some() || call.args.len() != 1 || expr_path.path.segments.len() < 2 {
        return false;
    }
    let segs = &expr_path.path.segments;
    let last = segs[segs.len() - 1].ident.to_string();
    let arc_seg = &segs[segs.len() - 2];
    if !matches!(last.as_str(), "new" | "from") || !matches!(arc_seg.arguments, PathArguments::None)
    {
        return false;
    }
    let arc_prefix = path_idents(&expr_path.path);
    if !is_arc_path(
        &arc_prefix[..arc_prefix.len() - 1],
        expr_path.path.leading_colon.is_some(),
        scope,
    ) {
        return false;
    }
    let Some(Expr::Call(inner_call)) = call.args.first().map(unwrap_expr) else {
        return false;
    };
    let Expr::Path(inner_path) = unwrap_expr(&inner_call.func) else {
        return false;
    };
    if inner_path.qself.is_some() || inner_path.path.segments.len() < 2 {
        return false;
    }
    let inner_segs = path_idents(&inner_path.path);
    matches!(
        inner_segs.last().map(String::as_str),
        Some("new" | "default")
    ) && is_lock_path(
        &inner_segs[..inner_segs.len() - 1],
        inner_path.path.leading_colon.is_some(),
        scope,
    )
}

fn path_idents(path: &syn::Path) -> Vec<String> {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect()
}

fn is_arc_path(segments: &[String], leading_colon: bool, scope: &LockImports) -> bool {
    match segments {
        [root, module, name] => {
            matches!(root.as_str(), "std" | "alloc") && module == "sync" && name == "Arc"
        }
        [module, name] if !leading_colon => {
            name == "Arc" && (module == "sync" || scope.sync_modules.contains(module.as_str()))
        }
        [name] if !leading_colon => {
            scope.arc_names.contains(name.as_str()) || (name == "Arc" && !scope.shadowed_arc)
        }
        _ => false,
    }
}

fn is_lock_path(segments: &[String], leading_colon: bool, scope: &LockImports) -> bool {
    match segments {
        [root, module, name] => {
            matches!(root.as_str(), "std" | "tokio")
                && module == "sync"
                && matches!(name.as_str(), "Mutex" | "RwLock")
        }
        [module, name] if !leading_colon => {
            matches!(name.as_str(), "Mutex" | "RwLock")
                && (matches!(module.as_str(), "parking_lot" | "async_lock" | "sync")
                    || scope.sync_modules.contains(module.as_str()))
        }
        [name] if !leading_colon => {
            scope.lock_names.contains(name.as_str())
                || (name == "Mutex" && !scope.shadowed_mutex)
                || (name == "RwLock" && !scope.shadowed_rwlock)
        }
        _ => false,
    }
}

fn count_locks_in_tokens(tokens: TokenStream, scope: &LockImports) -> usize {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let mut count = 0;
    for (index, tree) in trees.iter().enumerate() {
        if let TokenTree::Group(group) = tree {
            count += count_locks_in_tokens(group.stream(), scope);
            continue;
        }
        let TokenTree::Ident(first) = tree else {
            continue;
        };
        if index > 0 && is_punct(&trees, index - 1, '.') {
            continue;
        }
        let leading = index >= 2 && is_double_colon(&trees, index - 2);
        if leading && index >= 3 && matches!(&trees[index - 3], TokenTree::Ident(_)) {
            continue;
        }
        let (segments, cursor) = collect_token_path(&trees, index, first.to_string());
        if is_arc_path(&segments, leading, scope) && has_angle_lock(&trees, cursor, scope) {
            count += 1;
        } else if segments.len() >= 2
            && matches!(segments.last().map(String::as_str), Some("new" | "from"))
            && is_arc_path(&segments[..segments.len() - 1], leading, scope)
            && let Some(TokenTree::Group(group)) = trees.get(cursor)
            && group.delimiter() == Delimiter::Parenthesis
            && starts_with_lock_ctor(group.stream(), scope)
        {
            count += 1;
        }
    }
    count
}

fn collect_token_path(trees: &[TokenTree], index: usize, first: String) -> (Vec<String>, usize) {
    let mut segments = vec![first];
    let mut cursor = index + 1;
    while is_double_colon(trees, cursor) {
        if let Some(TokenTree::Ident(next)) = trees.get(cursor + 2) {
            segments.push(next.to_string());
            cursor += 3;
        } else {
            break;
        }
    }
    (segments, cursor)
}

fn has_angle_lock(trees: &[TokenTree], mut cursor: usize, scope: &LockImports) -> bool {
    if is_double_colon(trees, cursor) {
        cursor += 2;
    }
    if !is_punct(trees, cursor, '<') {
        return false;
    }
    cursor += 1;
    let leading = is_double_colon(trees, cursor);
    if leading {
        cursor += 2;
    }
    let Some(TokenTree::Ident(first)) = trees.get(cursor) else {
        return false;
    };
    let (segments, _) = collect_token_path(trees, cursor, first.to_string());
    is_lock_path(&segments, leading, scope)
}

fn starts_with_lock_ctor(tokens: TokenStream, scope: &LockImports) -> bool {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let leading = is_double_colon(&trees, 0);
    let start = if leading { 2 } else { 0 };
    let Some(TokenTree::Ident(first)) = trees.get(start) else {
        return false;
    };
    let (segments, cursor) = collect_token_path(&trees, start, first.to_string());
    segments.len() >= 2
        && matches!(segments.last().map(String::as_str), Some("new" | "default"))
        && matches!(trees.get(cursor), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
        && is_lock_path(&segments[..segments.len() - 1], leading, scope)
}

fn is_punct(trees: &[TokenTree], index: usize, ch: char) -> bool {
    matches!(trees.get(index), Some(TokenTree::Punct(p)) if p.as_char() == ch)
}

fn is_double_colon(trees: &[TokenTree], start: usize) -> bool {
    matches!(
        (trees.get(start), trees.get(start + 1)),
        (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b)))
            if a.as_char() == ':' && a.spacing() == Spacing::Joint && b.as_char() == ':'
    )
}

fn unwrap_expr(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Group(group) => expr = &group.expr,
            Expr::Paren(paren) => expr = &paren.expr,
            _ => return expr,
        }
    }
}

fn unwrap_type(mut ty: &Type) -> &Type {
    loop {
        match ty {
            Type::Group(group) => ty = &group.elem,
            Type::Paren(paren) => ty = &paren.elem,
            _ => return ty,
        }
    }
}
