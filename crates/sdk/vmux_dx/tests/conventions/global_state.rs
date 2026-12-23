use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, Field, FieldValue, File, FnArg, ForeignItem, ImplItem, Item, ItemStatic,
    Macro, Meta, PathSegment, Stmt, Token, TraitItem, Variant,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/global_state.baseline";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GlobalStateKind {
    MutableStatic,
    ThreadLocal,
}

impl GlobalStateKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::MutableStatic => "mutable_static",
            Self::ThreadLocal => "thread_local",
        }
    }

    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "mutable_static" => Ok(Self::MutableStatic),
            "thread_local" => Ok(Self::ThreadLocal),
            _ => Err(format!(
                "unknown global state kind `{raw}` (expected `mutable_static` or `thread_local`)"
            )),
        }
    }
}

#[test]
fn production_sources_do_not_add_global_mutable_state() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid global_state.baseline");
    let current = collect_workspace_global_state(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "new global mutable state (`thread_local!` or `static` holding Mutex/RwLock/RefCell/HashMap/HashSet/BTreeMap/BTreeSet/TokioRuntime/BlockingPool) is forbidden (VMX-987); store canonical state in Bevy Resources/Components:\n{}",
        violations.join("\n")
    );
}

#[test]
fn global_state_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid global_state.baseline");
    assert!(
        current.is_empty(),
        "{BASELINE_REL_PATH} is permanently locked at 0 entries (VMX-994)"
    );

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base global_state.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn global_state_detects_thread_local_and_mutable_statics_and_ignores_clean_and_tests() {
    let flagged_source = r#"
        use std::cell::RefCell;
        use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
        use std::sync::{LazyLock, Mutex, OnceLock, RwLock};

        thread_local! {
            static LOCAL_CACHE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        }

        std::thread_local! {
            static SECOND_LOCAL: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        }

        static CACHE: LazyLock<Mutex<HashMap<String, usize>>> =
            LazyLock::new(|| Mutex::new(HashMap::new()));

        static RUNTIME: OnceLock<TokioRuntime> = OnceLock::new();

        static POOL: LazyLock<BlockingPool> = LazyLock::new(|| BlockingPool::new());

        static TREE: LazyLock<RwLock<BTreeMap<u32, BTreeSet<u32>>>> =
            LazyLock::new(|| RwLock::new(BTreeMap::new()));

        static SET: OnceLock<HashSet<String>> = OnceLock::new();

        fn local_static() {
            static INNER: LazyLock<RefCell<u32>> = LazyLock::new(|| RefCell::new(0));
            let _ = &INNER;
        }
    "#;
    let flagged = syn::parse_file(flagged_source).expect("parse flagged fixture");
    assert_eq!(
        count_global_state(&flagged),
        BTreeMap::from([
            (GlobalStateKind::MutableStatic, 6),
            (GlobalStateKind::ThreadLocal, 2),
        ])
    );

    let clean_source = r#"
        use std::sync::OnceLock;
        use std::sync::atomic::AtomicUsize;

        static LABEL: &str = "vmux";
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        static CONFIG: OnceLock<String> = OnceLock::new();

        #[cfg(test)]
        static TEST_STATE: OnceLock<std::sync::Mutex<u32>> = OnceLock::new();

        #[test]
        fn unit_test() {
            thread_local! {
                static TEST_LOCAL: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
            }
        }

        #[cfg(test)]
        mod tests {
            use std::collections::HashMap;
            use std::sync::{LazyLock, Mutex};

            thread_local! {
                static IN_TEST_MOD: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
            }

            static TEST_MAP: LazyLock<Mutex<HashMap<u8, u8>>> =
                LazyLock::new(|| Mutex::new(HashMap::new()));
        }
    "#;
    let clean = syn::parse_file(clean_source).expect("parse clean fixture");
    assert!(count_global_state(&clean).is_empty());

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        thread_local! {
            static WHOLE_FILE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
        }
        "#,
    )
    .expect("parse test-only file");
    assert!(count_global_state(&test_only_file).is_empty());
}

#[test]
fn global_state_ratchet_allows_shrinking_and_rejects_growth() {
    let baseline = parse_baseline(
        "crates/a/src/cache.rs|mutable_static|2\ncrates/a/src/cache.rs|thread_local|1\ncrates/b/src/pool.rs|mutable_static|1\n",
    )
    .expect("valid baseline");

    let shrunk_current = BTreeMap::from([(
        (
            "crates/a/src/cache.rs".to_string(),
            GlobalStateKind::MutableStatic,
        ),
        1,
    )]);
    assert!(evaluate_source_ratchet(&shrunk_current, &baseline).is_empty());

    let grown_current = BTreeMap::from([
        (
            (
                "crates/a/src/cache.rs".to_string(),
                GlobalStateKind::MutableStatic,
            ),
            3,
        ),
        (
            (
                "crates/c/src/new.rs".to_string(),
                GlobalStateKind::ThreadLocal,
            ),
            1,
        ),
    ]);
    let violations = evaluate_source_ratchet(&grown_current, &baseline);
    assert_eq!(violations.len(), 2);
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/a/src/cache.rs") && v.contains("mutable_static"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/c/src/new.rs") && v.contains("thread_local"))
    );

    let shrunk_baseline =
        parse_baseline("crates/a/src/cache.rs|mutable_static|1\n").expect("valid shrunk baseline");
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/a/src/cache.rs|mutable_static|3\ncrates/a/src/cache.rs|thread_local|1\ncrates/b/src/pool.rs|mutable_static|1\ncrates/c/src/new.rs|thread_local|1\n",
    )
    .expect("valid grown baseline");
    let growth = evaluate_baseline_growth(&grown_baseline, &baseline);
    assert_eq!(growth.len(), 2);

    assert!(
        parse_baseline("crates/b/src/a.rs|mutable_static|1\ncrates/a/src/a.rs|mutable_static|1\n")
            .is_err()
    );
    assert!(
        parse_baseline("crates/a/src/a.rs|thread_local|1\ncrates/a/src/a.rs|mutable_static|1\n")
            .is_err()
    );
    assert!(
        parse_baseline("crates/a/src/a.rs|mutable_static|1\ncrates/a/src/a.rs|mutable_static|1\n")
            .is_err()
    );
    assert!(parse_baseline("crates/a/src/a.rs|mutable_static|0\n").is_err());
    assert!(parse_baseline("crates/a/src/a.rs|unknown|1\n").is_err());
    assert!(parse_baseline("crates/a/src/a.rs|1\n").is_err());
}

fn collect_workspace_global_state(root: &Path) -> BTreeMap<(String, GlobalStateKind), usize> {
    let mut counts = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        for (kind, count) in count_global_state(&file) {
            if count > 0 {
                counts.insert((rel.clone(), kind), count);
            }
        }
    });
    counts
}

fn count_global_state(file: &File) -> BTreeMap<GlobalStateKind, usize> {
    let mut visitor = GlobalStateVisitor::default();
    visitor.visit_file(file);
    visitor.counts
}

#[derive(Default)]
struct GlobalStateVisitor {
    counts: BTreeMap<GlobalStateKind, usize>,
}

impl GlobalStateVisitor {
    fn record(&mut self, kind: GlobalStateKind) {
        *self.counts.entry(kind).or_insert(0) += 1;
    }
}

impl<'ast> Visit<'ast> for GlobalStateVisitor {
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

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        if is_test_only_cfg(&item.attrs) || has_test_attr(&item.attrs) {
            return;
        }
        let mut type_check = MutableStateTypeVisitor { found: false };
        type_check.visit_type(&item.ty);
        if type_check.found {
            self.record(GlobalStateKind::MutableStatic);
        }
        visit::visit_item_static(self, item);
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

    fn visit_foreign_item(&mut self, item: &'ast ForeignItem) {
        if is_test_only_cfg(foreign_item_attrs(item)) {
            return;
        }
        visit::visit_foreign_item(self, item);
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

    fn visit_field(&mut self, field: &'ast Field) {
        if is_test_only_cfg(&field.attrs) {
            return;
        }
        visit::visit_field(self, field);
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        if is_test_only_cfg(&field.attrs) {
            return;
        }
        visit::visit_field_value(self, field);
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

    fn visit_fn_arg(&mut self, arg: &'ast FnArg) {
        let attrs = match arg {
            FnArg::Receiver(receiver) => receiver.attrs.as_slice(),
            FnArg::Typed(typed) => typed.attrs.as_slice(),
        };
        if is_test_only_cfg(attrs) {
            return;
        }
        visit::visit_fn_arg(self, arg);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "thread_local")
        {
            self.record(GlobalStateKind::ThreadLocal);
        }
    }
}

struct MutableStateTypeVisitor {
    found: bool,
}

impl<'ast> Visit<'ast> for MutableStateTypeVisitor {
    fn visit_path_segment(&mut self, segment: &'ast PathSegment) {
        if matches!(
            segment.ident.to_string().as_str(),
            "Mutex"
                | "RwLock"
                | "RefCell"
                | "HashMap"
                | "HashSet"
                | "BTreeMap"
                | "BTreeSet"
                | "TokioRuntime"
                | "BlockingPool"
        ) {
            self.found = true;
        }
        visit::visit_path_segment(self, segment);
    }
}

fn evaluate_source_ratchet(
    current: &BTreeMap<(String, GlobalStateKind), usize>,
    baseline: &BTreeMap<(String, GlobalStateKind), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        let allowed = baseline.get(key).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{} [{}]: found {count} global mutable state item(s), baseline allows {allowed}",
                key.0,
                key.1.as_str()
            ));
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<(String, GlobalStateKind), usize>,
    base: &BTreeMap<(String, GlobalStateKind), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        match base.get(key).copied() {
            None => violations.push(format!(
                "{} [{}]: new baseline entry (count {count})",
                key.0,
                key.1.as_str()
            )),
            Some(base_count) if count > base_count => violations.push(format!(
                "{} [{}]: baseline count increased from {base_count} to {count}",
                key.0,
                key.1.as_str()
            )),
            Some(_) => {}
        }
    }
    violations
}

fn parse_baseline(content: &str) -> Result<BTreeMap<(String, GlobalStateKind), usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts[0].is_empty() {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<kind>|<count>`)",
                index + 1
            ));
        }
        let path = parts[0];
        let kind = GlobalStateKind::parse(parts[1])
            .map_err(|error| format!("line {}: {error} in `{line}`", index + 1))?;
        let count: usize = parts[2].parse().map_err(|_| {
            format!(
                "line {}: invalid count `{}` in `{line}`",
                index + 1,
                parts[2]
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{path}|{}`",
                index + 1,
                kind.as_str()
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        let key = (path.to_string(), kind);
        if entries.insert(key, count).is_some() {
            return Err(format!(
                "line {}: duplicate baseline key `{path}|{}`",
                index + 1,
                kind.as_str()
            ));
        }
    }
    Ok(entries)
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if output.status.success() {
        return String::from_utf8(output.stdout).ok();
    }
    None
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

fn foreign_item_attrs(item: &ForeignItem) -> &[Attribute] {
    match item {
        ForeignItem::Fn(node) => &node.attrs,
        ForeignItem::Static(node) => &node.attrs,
        ForeignItem::Type(node) => &node.attrs,
        ForeignItem::Macro(node) => &node.attrs,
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

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches" | "lints"
            ) {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if !name.ends_with(".rs")
            || name == "build.rs"
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}
