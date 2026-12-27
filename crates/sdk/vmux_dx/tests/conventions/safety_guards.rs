use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprCall, ExprMethodCall, Item, ItemFn, ItemImpl, ItemMod, ItemUse,
    Path as SynPath, UseTree,
};

use super::Workspace;

#[test]
fn build_scripts_read_manifest_dir_at_runtime() {
    let crates_dir = Workspace::current().0.join("crates");
    let mut violations = Vec::new();
    audit_build_scripts(&crates_dir, &mut violations);

    assert!(
        violations.is_empty(),
        "build scripts must read CARGO_MANIFEST_DIR at runtime via std::env::var_os so cached build scripts stay valid across worktrees:\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_code_does_not_add_bare_std_fs_calls() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if rel.starts_with("crates/sdk/vmux_path/") {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let current = count_bare_fs_calls(&file);
        if current == 0 {
            return;
        }
        let base = load_base_source(&root, &rel)
            .and_then(|src| syn::parse_file(&src).ok())
            .map(|file| count_bare_fs_calls(&file))
            .unwrap_or(0);
        if current > base {
            violations.push(format!(
                "{rel}: bare std::fs::{{read, read_to_string, write, File::open}} count increased from {base} to {current}; use vmux_path::BoundedFile, vmux_path::AtomicFile, or OpenOptions with O_NOFOLLOW|O_NONBLOCK"
            ));
        }
    });
    assert!(
        violations.is_empty(),
        "new bare std::fs calls risk FIFO hangs, symlink traversal, and OOM:\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_code_does_not_add_blocking_poll_once_calls() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let current = count_blocking_poll_once(&file);
        if current > 0 {
            violations.push(format!(
                "{rel}: found {current} blocking poll_once call(s); use vmux_ecs::TaskPoll or Future::poll with Context::from_waker(JobWake)"
            ));
        }
    });
    assert!(
        violations.is_empty(),
        "blocking poll_once calls drop JobWake wakers in reactive mode:\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_code_does_not_call_document_eval() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let current = count_document_eval_calls(&file);
        if current > 0 {
            violations.push(format!(
                "{rel}: found {current} document::eval call/import(s); use typed PageHost/DomRequest operations or Dioxus DOM events instead"
            ));
        }
    });
    assert!(
        violations.is_empty(),
        "dioxus document::eval is banned (no-op on desktop PageDom and widens JS-eval attack surface):\n{}",
        violations.join("\n")
    );
}

#[test]
fn ecs_systems_do_not_add_wall_clock_instant_calls() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        if is_driver_source(rel_path) {
            return;
        }
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if rel.starts_with("crates/sdk/vmux_time/") || rel.starts_with("crates/sdk/vmux_ecs/") {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let current = count_wall_clock_calls(&file);
        if current == 0 {
            return;
        }
        let base = load_base_source(&root, &rel)
            .and_then(|src| syn::parse_file(&src).ok())
            .map(|file| count_wall_clock_calls(&file))
            .unwrap_or(0);
        if current > base {
            violations.push(format!(
                "{rel}: wall-clock Instant::now()/.elapsed() count outside drivers increased from {base} to {current}; use Res<Clock> / Clock::now()"
            ));
        }
    });
    assert!(
        violations.is_empty(),
        "new wall-clock Instant::now()/.elapsed() calls in ECS systems desync from Clock/DeadlinePlugin in reactive mode:\n{}",
        violations.join("\n")
    );
}

#[test]
fn chained_systems_do_not_add_unflushed_commands_to_changed_pairs() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let current = find_unflushed_chain_pairs(&file);
        if current.is_empty() {
            return;
        }
        let base = load_base_source(&root, &rel)
            .and_then(|src| syn::parse_file(&src).ok())
            .map(|file| find_unflushed_chain_pairs(&file))
            .unwrap_or_default();
        for pair in current.difference(&base) {
            violations.push(format!(
                "{rel}: chained pair ({}, {}) inserts via Commands before an Added/Changed query without ApplyDeferred",
                pair.0, pair.1
            ));
        }
    });
    assert!(
        violations.is_empty(),
        "new .chain() pairs inserting via Commands immediately before Added/Changed queries stall in reactive mode; insert ApplyDeferred or use an observer/SystemSet:\n{}",
        violations.join("\n")
    );
}

fn audit_build_scripts(dir: &Path, violations: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            audit_build_scripts(&path, violations);
        } else if path.file_name().and_then(|name| name.to_str()) == Some("build.rs")
            && let Ok(source) = std::fs::read_to_string(&path)
            && let Ok(file) = syn::parse_file(&source)
        {
            let mut finder = CompileTimeManifestDir {
                path: &path,
                violations,
            };
            finder.visit_file(&file);
        }
    }
}

struct CompileTimeManifestDir<'a> {
    path: &'a Path,
    violations: &'a mut Vec<String>,
}

impl<'ast> Visit<'ast> for CompileTimeManifestDir<'_> {
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let is_env_macro = mac.path.segments.last().is_some_and(|segment| {
            matches!(segment.ident.to_string().as_str(), "env" | "option_env")
        });
        if is_env_macro
            && let Ok(literal) = syn::parse2::<syn::LitStr>(mac.tokens.clone())
            && literal.value() == "CARGO_MANIFEST_DIR"
        {
            self.violations.push(format!(
                "{}:{}: compile-time env!(\"CARGO_MANIFEST_DIR\") in build.rs",
                self.path.display(),
                literal.span().start().line
            ));
        }
        visit::visit_macro(self, mac);
    }
}

fn is_cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("test") {
                found = true;
            }
            if meta.path.is_ident("all") || meta.path.is_ident("any") {
                let _ = meta.parse_nested_meta(|inner| {
                    if inner.path.is_ident("test") {
                        found = true;
                    }
                    Ok(())
                });
            }
            Ok(())
        });
        found
    })
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches"
            ) {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if !name.ends_with(".rs")
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = std::fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}

fn is_driver_source(rel: &Path) -> bool {
    let stem = rel
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if stem == "driver" || matches!(stem, "macos" | "linux" | "windows" | "unix") {
        return true;
    }
    rel.parent().is_some_and(|parent| {
        parent.components().any(|component| {
            component
                .as_os_str()
                .to_str()
                .is_some_and(|name| matches!(name, "driver" | "storage"))
        })
    })
}

fn load_base_source(root: &Path, rel: &str) -> Option<String> {
    let mut candidates = vec![rel.to_string()];
    if let Some(rest) = rel.strip_prefix("crates/sdk/") {
        candidates.push(format!("crates/product/{rest}"));
        candidates.push(format!("crates/product/feature/{rest}"));
    } else if let Some(rest) = rel.strip_prefix("crates/product/app/") {
        candidates.push(format!("crates/product/{rest}"));
    }
    for candidate in candidates {
        let output = Command::new("git")
            .args(["show", &format!("origin/main:{candidate}")])
            .current_dir(root)
            .output()
            .ok()?;
        if output.status.success() {
            return String::from_utf8(output.stdout).ok();
        }
    }
    None
}

fn path_segments(path: &SynPath) -> Vec<String> {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect()
}

#[derive(Default)]
struct BareFsVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for BareFsVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_fn(self, node);
        }
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_impl(self, node);
        }
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(expr_path) = &*node.func {
            let segs = path_segments(&expr_path.path);
            let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
            let is_bare_fs = matches!(
                refs.as_slice(),
                ["std", "fs", "read" | "read_to_string" | "write"]
                    | ["fs", "read" | "read_to_string" | "write"]
                    | ["std", "fs", "File", "open"]
                    | ["fs", "File", "open"]
                    | ["File", "open"]
            );
            if is_bare_fs {
                self.count += 1;
            }
        }
        visit::visit_expr_call(self, node);
    }
}

fn count_bare_fs_calls(file: &syn::File) -> usize {
    let mut visitor = BareFsVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Default)]
struct PollOnceVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for PollOnceVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_fn(self, node);
        }
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(expr_path) = &*node.func {
            let segs = path_segments(&expr_path.path);
            if segs.last().map(String::as_str) == Some("poll_once")
                && segs
                    .iter()
                    .any(|seg| matches!(seg.as_str(), "future" | "futures_lite" | "bevy_tasks"))
            {
                self.count += 1;
            }
        }
        visit::visit_expr_call(self, node);
    }
}

fn count_blocking_poll_once(file: &syn::File) -> usize {
    let mut visitor = PollOnceVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Default)]
struct WallClockVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for WallClockVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_fn(self, node);
        }
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(expr_path) = &*node.func {
            let segs = path_segments(&expr_path.path);
            let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
            if matches!(
                refs.as_slice(),
                ["Instant", "now"]
                    | ["time", "Instant", "now"]
                    | ["std", "time", "Instant", "now"]
                    | ["web_time", "Instant", "now"]
            ) {
                self.count += 1;
            }
        }
        visit::visit_expr_call(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if node.method == "elapsed" && node.args.is_empty() {
            self.count += 1;
        }
        visit::visit_expr_method_call(self, node);
    }
}

fn count_wall_clock_calls(file: &syn::File) -> usize {
    let mut visitor = WallClockVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Default)]
struct SystemProfile {
    inserts_via_commands: bool,
    queries_added_or_changed: bool,
}

fn collect_system_profiles(file: &syn::File) -> BTreeMap<String, SystemProfile> {
    let mut profiles = BTreeMap::new();
    for item in &file.items {
        let Item::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) {
            continue;
        }
        let sig_tokens = quote::ToTokens::to_token_stream(&func.sig).to_string();
        let body_tokens = quote::ToTokens::to_token_stream(&func.block).to_string();
        let has_commands = sig_tokens.contains("Commands");
        let inserts = has_commands && body_tokens.contains(". insert");
        let queries_changed = sig_tokens.contains("Changed <") || sig_tokens.contains("Added <");
        profiles.insert(
            func.sig.ident.to_string(),
            SystemProfile {
                inserts_via_commands: inserts,
                queries_added_or_changed: queries_changed,
            },
        );
    }
    profiles
}

struct ChainVisitor<'a> {
    profiles: &'a BTreeMap<String, SystemProfile>,
    pairs: BTreeSet<(String, String)>,
}

impl<'ast> Visit<'ast> for ChainVisitor<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if node.method == "chain"
            && let Expr::Tuple(tuple) = &*node.receiver
        {
            let names: Vec<Option<String>> = tuple
                .elems
                .iter()
                .map(|elem| match elem {
                    Expr::Path(path) => path.path.segments.last().map(|seg| seg.ident.to_string()),
                    _ => None,
                })
                .collect();
            for pair in names.windows(2) {
                let (Some(left), Some(right)) = (&pair[0], &pair[1]) else {
                    continue;
                };
                if left == "ApplyDeferred" || right == "ApplyDeferred" {
                    continue;
                }
                let left_inserts = self
                    .profiles
                    .get(left)
                    .is_some_and(|p| p.inserts_via_commands);
                let right_reads_changed = self
                    .profiles
                    .get(right)
                    .is_some_and(|p| p.queries_added_or_changed);
                if left_inserts && right_reads_changed {
                    self.pairs.insert((left.clone(), right.clone()));
                }
            }
        }
        visit::visit_expr_method_call(self, node);
    }
}

fn find_unflushed_chain_pairs(file: &syn::File) -> BTreeSet<(String, String)> {
    let profiles = collect_system_profiles(file);
    let mut visitor = ChainVisitor {
        profiles: &profiles,
        pairs: BTreeSet::new(),
    };
    visitor.visit_file(file);
    visitor.pairs
}

#[derive(Default)]
struct DocumentEvalCounter {
    count: usize,
    imported_document_glob: bool,
}

impl DocumentEvalCounter {
    fn inspect_use_tree(&mut self, tree: &UseTree, saw_document: bool) {
        match tree {
            UseTree::Path(path) => {
                let ident = path.ident.to_string();
                let next = saw_document || matches!(ident.as_str(), "document" | "dioxus_document");
                self.inspect_use_tree(&path.tree, next);
            }
            UseTree::Name(name) if saw_document && name.ident == "eval" => {
                self.count += 1;
            }
            UseTree::Rename(rename) if saw_document && rename.ident == "eval" => {
                self.count += 1;
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.inspect_use_tree(item, saw_document);
                }
            }
            UseTree::Glob(_) if saw_document => {
                self.imported_document_glob = true;
            }
            _ => {}
        }
    }
}

impl<'ast> Visit<'ast> for DocumentEvalCounter {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !is_cfg_test(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if !is_cfg_test(&node.attrs) && !node.attrs.iter().any(|attr| attr.path().is_ident("test"))
        {
            visit::visit_item_fn(self, node);
        }
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        if !is_cfg_test(&node.attrs) {
            self.inspect_use_tree(&node.tree, false);
        }
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(expr_path) = &*node.func {
            let segments: Vec<String> = expr_path
                .path
                .segments
                .iter()
                .map(|seg| seg.ident.to_string())
                .collect();
            let last = segments.last().map(String::as_str);
            let prev = segments
                .len()
                .checked_sub(2)
                .and_then(|idx| segments.get(idx))
                .map(String::as_str);
            if last == Some("eval")
                && (matches!(prev, Some("document" | "dioxus_document"))
                    || (self.imported_document_glob && segments.len() == 1))
            {
                self.count += 1;
            }
        }
        visit::visit_expr_call(self, node);
    }
}

fn count_document_eval_calls(file: &syn::File) -> usize {
    let mut counter = DocumentEvalCounter::default();
    counter.visit_file(file);
    counter.count
}

#[test]
fn safety_guard_detectors_flag_unsafe_patterns_and_accept_safe_alternatives() {
    let bad_fs = syn::parse_file(
        r#"
        fn load(path: &std::path::Path) {
            let _ = std::fs::read_to_string(path);
            let _ = std::fs::File::open(path);
        }
        "#,
    )
    .unwrap();
    assert_eq!(count_bare_fs_calls(&bad_fs), 2);

    let good_fs = syn::parse_file(
        r#"
        fn load(path: &std::path::Path) {
            let _ = vmux_path::BoundedFile::read_regular_to_string(path, 1024);
        }
        #[cfg(test)]
        impl Fixture {
            fn write(path: &std::path::Path) {
                let _ = std::fs::write(path, "");
            }
        }
        "#,
    )
    .unwrap();
    assert_eq!(count_bare_fs_calls(&good_fs), 0);

    let bad_poll = syn::parse_file(
        r#"
        fn poll(task: &mut Task<()>) {
            let _ = future::block_on(future::poll_once(task));
            let _ = bevy_tasks::block_on(bevy_tasks::poll_once(task));
        }
        "#,
    )
    .unwrap();
    assert_eq!(count_blocking_poll_once(&bad_poll), 2);

    let good_poll = syn::parse_file(
        r#"
        fn poll(task: &mut Task<()>, wake: &JobWake) {
            let _ = std::pin::Pin::new(task).poll(&mut std::task::Context::from_waker(&wake.0));
        }
        "#,
    )
    .unwrap();
    assert_eq!(count_blocking_poll_once(&good_poll), 0);

    let bad_clock = syn::parse_file(
        r#"
        fn check(started: Instant) -> bool {
            let _ = Instant::now();
            started.elapsed().as_secs() > 1
        }
        "#,
    )
    .unwrap();
    assert_eq!(count_wall_clock_calls(&bad_clock), 2);

    let bad_chain = syn::parse_file(
        r#"
        fn setup(app: &mut App) {
            app.add_systems(Update, (producer, consumer).chain());
        }
        fn producer(mut commands: Commands) {
            commands.entity(e).insert(Foo);
        }
        fn consumer(q: Query<&Foo, Changed<Foo>>) {}
        "#,
    )
    .unwrap();
    assert!(
        find_unflushed_chain_pairs(&bad_chain)
            .contains(&("producer".to_string(), "consumer".to_string()))
    );

    let good_chain = syn::parse_file(
        r#"
        fn setup(app: &mut App) {
            app.add_systems(Update, (producer, ApplyDeferred, consumer).chain());
        }
        fn producer(mut commands: Commands) {
            commands.entity(e).insert(Foo);
        }
        fn consumer(q: Query<&Foo, Changed<Foo>>) {}
        "#,
    )
    .unwrap();
    assert!(find_unflushed_chain_pairs(&good_chain).is_empty());

    let bad_eval = syn::parse_file(
        r#"
        use dioxus::document::eval as run_eval;
        use dioxus_document::{eval};
        fn run() {
            let _ = document::eval("1");
            let _ = dioxus::document::eval("2");
            let _ = dioxus_document::eval("3");
        }
        "#,
    )
    .unwrap();
    assert_eq!(count_document_eval_calls(&bad_eval), 5);

    let bad_glob_eval = syn::parse_file(
        r#"
        use dioxus::document::*;
        fn run() {
            let _ = eval("1");
        }
        "#,
    )
    .unwrap();
    assert_eq!(count_document_eval_calls(&bad_glob_eval), 1);

    let good_eval = syn::parse_file(
        r#"
        fn run() {
            let _ = HostBinding::watch_window_dismiss();
        }
        #[cfg(test)]
        mod tests {
            fn allowed() {
                let _ = document::eval("ignored");
            }
        }
        "#,
    )
    .unwrap();
    assert_eq!(count_document_eval_calls(&good_eval), 0);
}
