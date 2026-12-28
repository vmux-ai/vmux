use std::collections::BTreeSet;

use syn::{Expr, ExprLit, File, Item, Lit, Visibility};

use super::support::ast::{has_test_attr, is_test_only_cfg, item_attrs};
use super::support::workspace_index;

const GUARD_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/ecs_product_purity.rs";
const VMUX_ECS_SRC_PREFIX: &str = "crates/sdk/vmux_ecs/src/";

const BANNED_PRODUCT_NOUNS: &[&str] = &[
    "account",
    "accounts",
    "acp",
    "agent",
    "agents",
    "annotation",
    "annotations",
    "bookmark",
    "bookmarks",
    "browser",
    "browsers",
    "editor",
    "editors",
    "explorer",
    "explorers",
    "extension",
    "extensions",
    "gallery",
    "galleries",
    "git",
    "knowledge",
    "launcher",
    "launchers",
    "lsp",
    "mcp",
    "note",
    "notes",
    "pane",
    "panes",
    "session",
    "sessions",
    "shortcut",
    "shortcuts",
    "simulator",
    "simulators",
    "space",
    "spaces",
    "stack",
    "stacks",
    "tab",
    "tabs",
    "tasks",
    "team",
    "teams",
    "terminal",
    "terminals",
    "vault",
    "vaults",
    "workflow",
    "workflows",
    "workspace",
    "workspaces",
];

const BANNED_PRODUCT_MODULE_ONLY_NOUNS: &[&str] = &["layout", "layouts"];

const BANNED_PRODUCT_PHRASES: &[&[&str]] = &[&["file", "ui", "state"]];

const ALLOWED_FRAMEWORK_ITEMS: &[(&str, &str)] = &[
    ("crates/sdk/vmux_ecs/src/drag_drop.rs", "DragSession"),
    ("crates/sdk/vmux_ecs/src/pipeline.rs", "SessionSet"),
    ("crates/sdk/vmux_ecs/src/scroll.rs", "EDITOR_OVERSCAN_K"),
    ("crates/sdk/vmux_ecs/src/scroll.rs", "TERMINAL_OVERSCAN_K"),
    ("crates/sdk/vmux_ecs/src/undo.rs", "UndoStack"),
];

#[test]
fn vmux_ecs_has_no_product_feature_modules() {
    let mut violations = BTreeSet::new();
    for entry in workspace_index().rust_files() {
        if !entry.is_production_source || !entry.rel_path.starts_with(VMUX_ECS_SRC_PREFIX) {
            continue;
        }
        if let Some(hit) = find_banned_module_path(&entry.rel_path) {
            violations.insert(format!(
                "{}: banned product-feature module segment `{hit}`",
                entry.rel_path
            ));
        }
    }

    let mod_decl_violations = workspace_index().with_parsed_files(|workspace| {
        let mut found = BTreeSet::new();
        for (meta, file) in workspace.production_files_under(VMUX_ECS_SRC_PREFIX) {
            found.extend(collect_banned_mod_declarations(&meta.rel_path, file));
        }
        found
    });
    violations.extend(mod_decl_violations);

    let list: Vec<String> = violations.into_iter().collect();
    assert!(
        list.is_empty(),
        "crates/sdk/vmux_ecs/src must remain 100% domain-agnostic with zero product-feature modules (VMX-1064); move product contracts to crates/product/vmux_contract:\n{}",
        list.join("\n")
    );
}

#[test]
fn vmux_ecs_has_no_product_feature_public_items() {
    let allowed = validate_allowed_framework_items(ALLOWED_FRAMEWORK_ITEMS)
        .expect("ALLOWED_FRAMEWORK_ITEMS must be strictly sorted and deduplicated");

    let (found_allowed, violations) = workspace_index().with_parsed_files(move |workspace| {
        let mut found_allowed = BTreeSet::new();
        let mut violations = BTreeSet::new();
        for (meta, file) in workspace.production_files_under(VMUX_ECS_SRC_PREFIX) {
            for (ident, matched) in collect_banned_public_items(file) {
                let key = (meta.rel_path.clone(), ident.clone());
                if allowed.contains(&key) {
                    found_allowed.insert(key);
                } else {
                    violations.insert(format!(
                        "{}::{ident}: public item contains banned product noun `{matched}`",
                        meta.rel_path
                    ));
                }
            }
        }
        (found_allowed, violations)
    });

    let allowed = validate_allowed_framework_items(ALLOWED_FRAMEWORK_ITEMS)
        .expect("ALLOWED_FRAMEWORK_ITEMS must be strictly sorted and deduplicated");
    let stale: Vec<String> = allowed
        .difference(&found_allowed)
        .map(|(rel, ident)| format!("{rel}::{ident}"))
        .collect();
    let list: Vec<String> = violations.into_iter().collect();

    assert!(
        list.is_empty(),
        "crates/sdk/vmux_ecs/src must not declare public items with product-feature domain nouns (VMX-1064); move product contracts to crates/product/vmux_contract:\n{}",
        list.join("\n")
    );
    assert!(
        stale.is_empty(),
        "retire resolved entries from ALLOWED_FRAMEWORK_ITEMS in ecs_product_purity.rs:\n{}",
        stale.join("\n")
    );
}

#[test]
fn ecs_product_purity_allowlist_does_not_grow_beyond_merge_base() {
    if let Some(base_guard) = workspace_index().load_base_file(GUARD_REL_PATH)
        && let Some(base_allowed) = extract_allowed_framework_items_from_source(&base_guard)
    {
        let current = validate_allowed_framework_items(ALLOWED_FRAMEWORK_ITEMS)
            .expect("ALLOWED_FRAMEWORK_ITEMS must be strictly sorted and deduplicated");
        let added: Vec<String> = current
            .difference(&base_allowed)
            .map(|(rel, ident)| format!("{rel}::{ident}"))
            .collect();
        assert!(
            added.is_empty(),
            "do not add entries to ALLOWED_FRAMEWORK_ITEMS in {GUARD_REL_PATH}; this list is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn ecs_product_purity_allowlist_parser_and_validator_enforce_order() {
    assert!(
        validate_allowed_framework_items(&[
            ("crates/sdk/vmux_ecs/src/b.rs", "B"),
            ("crates/sdk/vmux_ecs/src/a.rs", "A"),
        ])
        .is_err()
    );
    assert!(
        validate_allowed_framework_items(&[
            ("crates/sdk/vmux_ecs/src/a.rs", "A"),
            ("crates/sdk/vmux_ecs/src/a.rs", "A"),
        ])
        .is_err()
    );

    let fixture = r#"
const ALLOWED_FRAMEWORK_ITEMS: &[(&str, &str)] = &[
    ("crates/sdk/vmux_ecs/src/drag_drop.rs", "DragSession"),
    ("crates/sdk/vmux_ecs/src/undo.rs", "UndoStack"),
];
"#;
    assert_eq!(
        extract_allowed_framework_items_from_source(fixture),
        Some(BTreeSet::from([
            (
                "crates/sdk/vmux_ecs/src/drag_drop.rs".to_string(),
                "DragSession".to_string()
            ),
            (
                "crates/sdk/vmux_ecs/src/undo.rs".to_string(),
                "UndoStack".to_string()
            ),
        ]))
    );
}

#[test]
fn ecs_product_purity_tokenizer_splits_word_boundaries_cleanly() {
    assert_eq!(
        split_identifier_tokens("BookmarkOrder"),
        vec!["bookmark", "order"]
    );
    assert_eq!(
        split_identifier_tokens("AcpSession"),
        vec!["acp", "session"]
    );
    assert_eq!(
        split_identifier_tokens("FileUiStateWrite"),
        vec!["file", "ui", "state", "write"]
    );
    assert_eq!(
        split_identifier_tokens("EDITOR_OVERSCAN_K"),
        vec!["editor", "overscan", "k"]
    );
    assert_eq!(
        split_identifier_tokens("PageMetadata"),
        vec!["page", "metadata"]
    );
    assert_eq!(split_identifier_tokens("UiState"), vec!["ui", "state"]);
    assert_eq!(split_identifier_tokens("TaskToken"), vec!["task", "token"]);
    assert_eq!(split_identifier_tokens("TableRow"), vec!["table", "row"]);
    assert_eq!(split_identifier_tokens("Namespace"), vec!["namespace"]);
    assert_eq!(
        split_identifier_tokens("DigitalClock"),
        vec!["digital", "clock"]
    );
    assert_eq!(split_identifier_tokens("Notable"), vec!["notable"]);
}

#[test]
fn ecs_product_purity_catches_banned_module_paths_and_allows_generic_modules() {
    let banned_paths = [
        "crates/sdk/vmux_ecs/src/browser.rs",
        "crates/sdk/vmux_ecs/src/editor/buffer.rs",
        "crates/sdk/vmux_ecs/src/file_ui_state.rs",
        "crates/sdk/vmux_ecs/src/workspace_store.rs",
        "crates/sdk/vmux_ecs/src/layout/pane.rs",
        "crates/sdk/vmux_ecs/src/git_url.rs",
        "crates/sdk/vmux_ecs/src/bookmark.rs",
        "crates/sdk/vmux_ecs/src/terminal.rs",
        "crates/sdk/vmux_ecs/src/tasks.rs",
    ];
    for path in banned_paths {
        assert!(
            find_banned_module_path(path).is_some(),
            "expected banned module path `{path}` to be flagged"
        );
    }

    let allowed_paths = [
        "crates/sdk/vmux_ecs/src/lib.rs",
        "crates/sdk/vmux_ecs/src/page/manifest.rs",
        "crates/sdk/vmux_ecs/src/drag_drop.rs",
        "crates/sdk/vmux_ecs/src/ui_state/state.rs",
        "crates/sdk/vmux_ecs/src/watch_runtime/pipeline.rs",
        "crates/sdk/vmux_ecs/src/resource_path.rs",
        "crates/sdk/vmux_ecs/src/operation/components.rs",
        "crates/sdk/vmux_ecs/src/table_view.rs",
    ];
    for path in allowed_paths {
        assert_eq!(
            find_banned_module_path(path),
            None,
            "expected generic module path `{path}` to be allowed"
        );
    }
}

#[test]
fn ecs_product_purity_catches_banned_public_items_and_allows_generic_and_test_items() {
    let source = r#"
        pub struct BookmarkOrder(pub u32);
        pub enum BrowserTabState { Open }
        pub struct AcpSession;
        pub struct WorkspaceStore;
        pub struct FileUiStateWrite;
        pub type EditorBuffer = String;
        pub trait VaultProvider {}
        pub const TERMINAL_DEFAULT: usize = 80;
        pub fn open_pane() {}
        pub mod shortcut {
            pub struct KeyBinding;
        }

        pub struct PageMetadata;
        pub struct UiState;
        pub struct TaskPoll;
        pub struct TableRow;
        pub struct FilePath;
        pub struct Namespace;
        pub struct Notable;
        struct PrivateBookmarkHelper;
        pub(crate) struct CrateTerminalInternal;

        #[cfg(test)]
        mod tests {
            pub struct BrowserFixture;
        }

        #[cfg(test)]
        pub struct TestWorkspaceOnly;

        #[test]
        pub fn test_editor_helper() {}
    "#;
    let file = syn::parse_file(source).expect("parse ecs_product_purity fixture");
    let found = collect_banned_public_items(&file);
    assert_eq!(
        found,
        BTreeSet::from([
            ("AcpSession".to_string(), "acp".to_string()),
            ("BookmarkOrder".to_string(), "bookmark".to_string()),
            ("BrowserTabState".to_string(), "browser".to_string()),
            ("EditorBuffer".to_string(), "editor".to_string()),
            ("FileUiStateWrite".to_string(), "file_ui_state".to_string()),
            ("TERMINAL_DEFAULT".to_string(), "terminal".to_string()),
            ("VaultProvider".to_string(), "vault".to_string()),
            ("WorkspaceStore".to_string(), "workspace".to_string()),
            ("open_pane".to_string(), "pane".to_string()),
            ("shortcut".to_string(), "shortcut".to_string()),
        ])
    );

    let mod_decls = collect_banned_mod_declarations("crates/sdk/vmux_ecs/src/lib.rs", &file);
    assert_eq!(
        mod_decls,
        BTreeSet::from([
            "crates/sdk/vmux_ecs/src/lib.rs: banned product-feature module declaration `shortcut`"
                .to_string(),
        ])
    );

    let test_only_file =
        syn::parse_file("#![cfg(test)]\npub struct BrowserTestOnly;\n").expect("parse test file");
    assert!(collect_banned_public_items(&test_only_file).is_empty());
}

fn extract_allowed_framework_items_from_source(source: &str) -> Option<BTreeSet<(String, String)>> {
    let file = syn::parse_file(source).ok()?;
    for item in file.items {
        let Item::Const(item_const) = item else {
            continue;
        };
        if item_const.ident != "ALLOWED_FRAMEWORK_ITEMS" {
            continue;
        }
        let Expr::Reference(reference) = item_const.expr.as_ref() else {
            return None;
        };
        let Expr::Array(array) = reference.expr.as_ref() else {
            return None;
        };
        let mut entries = BTreeSet::new();
        for elem in &array.elems {
            let Expr::Tuple(tuple) = elem else {
                continue;
            };
            if tuple.elems.len() != 2 {
                continue;
            }
            if let (
                Expr::Lit(ExprLit {
                    lit: Lit::Str(rel), ..
                }),
                Expr::Lit(ExprLit {
                    lit: Lit::Str(ident),
                    ..
                }),
            ) = (&tuple.elems[0], &tuple.elems[1])
            {
                entries.insert((rel.value(), ident.value()));
            }
        }
        return Some(entries);
    }
    None
}

fn validate_allowed_framework_items(
    entries: &[(&str, &str)],
) -> Result<BTreeSet<(String, String)>, String> {
    let mut set = BTreeSet::new();
    let mut previous: Option<(&str, &str)> = None;
    for &(rel, ident) in entries {
        if let Some(prev) = previous
            && (rel, ident) <= prev
        {
            return Err(format!(
                "ALLOWED_FRAMEWORK_ITEMS must be strictly sorted and deduplicated (`{rel}::{ident}` after `{}::{}`)",
                prev.0, prev.1
            ));
        }
        previous = Some((rel, ident));
        set.insert((rel.to_string(), ident.to_string()));
    }
    Ok(set)
}

fn find_banned_module_path(rel_path: &str) -> Option<String> {
    let trimmed = rel_path.strip_prefix(VMUX_ECS_SRC_PREFIX)?;
    let without_ext = trimmed.strip_suffix(".rs").unwrap_or(trimmed);
    for segment in without_ext.split('/') {
        if let Some(hit) = match_banned_module_name(segment) {
            return Some(hit);
        }
    }
    None
}

fn collect_banned_mod_declarations(rel_path: &str, file: &File) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    if is_test_only_cfg(&file.attrs) {
        return found;
    }
    collect_banned_mod_declarations_in_items(rel_path, &file.items, &mut found);
    found
}

fn collect_banned_mod_declarations_in_items(
    rel_path: &str,
    items: &[Item],
    found: &mut BTreeSet<String>,
) {
    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };
        if is_test_only_cfg(&module.attrs) || has_test_attr(&module.attrs) {
            continue;
        }
        let name = module.ident.to_string();
        if match_banned_module_name(&name).is_some() {
            found.insert(format!(
                "{rel_path}: banned product-feature module declaration `{name}`"
            ));
        }
        if let Some((_, nested)) = &module.content {
            collect_banned_mod_declarations_in_items(rel_path, nested, found);
        }
    }
}

fn collect_banned_public_items(file: &File) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    if is_test_only_cfg(&file.attrs) {
        return found;
    }
    collect_banned_public_items_in_slice(&file.items, &mut found);
    found
}

fn collect_banned_public_items_in_slice(items: &[Item], found: &mut BTreeSet<(String, String)>) {
    for item in items {
        let attrs = item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            continue;
        }
        if let Some((vis, ident)) = public_item_ident(item)
            && matches!(vis, Visibility::Public(_))
            && let Some(matched) = match_banned_identifier(&ident)
        {
            found.insert((ident, matched));
        }
        if let Item::Mod(module) = item
            && let Some((_, nested)) = &module.content
        {
            collect_banned_public_items_in_slice(nested, found);
        }
    }
}

fn public_item_ident(item: &Item) -> Option<(&Visibility, String)> {
    match item {
        Item::Const(node) => Some((&node.vis, node.ident.to_string())),
        Item::Enum(node) => Some((&node.vis, node.ident.to_string())),
        Item::Fn(node) => Some((&node.vis, node.sig.ident.to_string())),
        Item::Mod(node) => Some((&node.vis, node.ident.to_string())),
        Item::Static(node) => Some((&node.vis, node.ident.to_string())),
        Item::Struct(node) => Some((&node.vis, node.ident.to_string())),
        Item::Trait(node) => Some((&node.vis, node.ident.to_string())),
        Item::TraitAlias(node) => Some((&node.vis, node.ident.to_string())),
        Item::Type(node) => Some((&node.vis, node.ident.to_string())),
        Item::Union(node) => Some((&node.vis, node.ident.to_string())),
        _ => None,
    }
}

fn match_banned_module_name(segment: &str) -> Option<String> {
    let tokens = split_identifier_tokens(segment);
    if let Some(hit) = find_banned_token(&tokens) {
        return Some(hit);
    }
    for token in &tokens {
        if BANNED_PRODUCT_MODULE_ONLY_NOUNS.contains(&token.as_str()) {
            return Some(token.clone());
        }
    }
    None
}

fn match_banned_identifier(ident: &str) -> Option<String> {
    let tokens = split_identifier_tokens(ident);
    find_banned_token(&tokens)
}

fn find_banned_token(tokens: &[String]) -> Option<String> {
    for token in tokens {
        if BANNED_PRODUCT_NOUNS.contains(&token.as_str()) {
            return Some(token.clone());
        }
    }
    for &phrase in BANNED_PRODUCT_PHRASES {
        if tokens.len() >= phrase.len() {
            for window in tokens.windows(phrase.len()) {
                if window
                    .iter()
                    .zip(phrase.iter())
                    .all(|(actual, expected)| actual == expected)
                {
                    return Some(phrase.join("_"));
                }
            }
        }
    }
    None
}

fn split_identifier_tokens(ident: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for segment in ident.split('_') {
        if segment.is_empty() {
            continue;
        }
        let chars: Vec<char> = segment.chars().collect();
        let mut start = 0;
        for idx in 1..chars.len() {
            let prev = chars[idx - 1];
            let curr = chars[idx];
            let next = chars.get(idx + 1).copied();
            let boundary = (prev.is_ascii_lowercase() && curr.is_ascii_uppercase())
                || (prev.is_ascii_digit() != curr.is_ascii_digit())
                || (prev.is_ascii_uppercase()
                    && curr.is_ascii_uppercase()
                    && next.is_some_and(|ch| ch.is_ascii_lowercase()));
            if boundary {
                tokens.push(
                    chars[start..idx]
                        .iter()
                        .collect::<String>()
                        .to_ascii_lowercase(),
                );
                start = idx;
            }
        }
        tokens.push(
            chars[start..]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase(),
        );
    }
    tokens
}
