use std::path::Path;

use quote::ToTokens;
use syn::visit::{self, Visit};
use syn::{Attribute, ExprPath, Item, LitStr, TypePath, UseTree};

use super::Workspace;

const ALLOWED_DRIVER_ENVELOPE_AGENT_TYPES: &[&str] = &[
    "AgentCommandResult",
    "AgentImage",
    "AgentQueryResult",
    "AgentRequest",
    "AgentRequestId",
    "AGENT_REQUEST_TIMEOUT",
];

const FORBIDDEN_AGENT_TOOL_PREFIXES: &[&str] = &[
    "agent.",
    "browser.",
    "bookmark_",
    "browser_",
    "simulator_",
    "record_",
    "open_in_",
];

const FORBIDDEN_AGENT_TOOL_LITERALS: &[&str] = &[
    "get_settings",
    "update_settings",
    "screenshot",
    "request_user_choice",
    "select_project",
    "create_worktree",
    "list_spaces",
    "write_knowledge",
    "update_layout",
    "open_file",
    "open_page",
    "read_layout",
    "read_terminal",
    "terminal_send",
];

#[test]
fn vmux_cli_production_sources_do_not_reference_agent_domain_protocol_types() {
    let root = Workspace::current().0;
    let cli_src = root.join("crates/product/app/vmux_cli/src");
    let mut violations = Vec::new();

    walk_production_sources(&cli_src, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let is_driver = rel.ends_with("/src/driver.rs");
        for hit in collect_protocol_and_feature_violations(&file, is_driver) {
            violations.push(format!("{rel}: {hit}"));
        }
    });

    assert!(
        violations.is_empty(),
        "vmux_cli production sources must not depend on feature cli_commands, vmux_api::browser, or Agent* domain/formatting protocol types:\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_cli_production_sources_do_not_open_raw_unix_streams_or_browser_bypasses() {
    let root = Workspace::current().0;
    let cli_src = root.join("crates/product/app/vmux_cli/src");
    let mut violations = Vec::new();

    if cli_src.join("browser.rs").exists() || cli_src.join("browser").exists() {
        violations.push(
            "crates/product/app/vmux_cli/src/browser.rs must not exist; browser CLI handling belongs in vmux_browser"
                .to_string(),
        );
    }

    walk_production_sources(&cli_src, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        for hit in collect_socket_bypass_violations(&file) {
            violations.push(format!("{rel}: {hit}"));
        }
    });

    assert!(
        violations.is_empty(),
        "vmux_cli production sources must route through unified ServiceConnection transport, not raw UnixStream::connect or browser bypasses:\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_cli_agent_directory_has_no_manual_feature_routes_or_tool_literals() {
    let root = Workspace::current().0;
    let agent_dir = root.join("crates/product/app/vmux_cli/src/agent");
    let route_dir = agent_dir.join("route");
    let mut violations = Vec::new();

    if route_dir.is_dir() {
        walk_production_sources(&route_dir, &root, &mut |rel_path, _| {
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            violations.push(format!(
                "{rel}: manual route module under src/agent/route/ is forbidden; use declarative feature.ron transforms or feature-owned *ToolPlugin CLI systems"
            ));
        });
    }

    for candidate in [
        root.join("crates/product/app/vmux_cli/src/agent.rs"),
        agent_dir.join("route.rs"),
        agent_dir.join("format.rs"),
    ] {
        let Ok(source) = std::fs::read_to_string(&candidate) else {
            continue;
        };
        let Ok(file) = syn::parse_file(&source) else {
            continue;
        };
        let rel = candidate
            .strip_prefix(&root)
            .unwrap_or(&candidate)
            .to_string_lossy()
            .replace('\\', "/");
        for literal in collect_forbidden_agent_literals(&file) {
            violations.push(format!(
                "{rel}: hardcoded feature tool/command literal {literal}"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "vmux_cli/src/agent must remain feature-agnostic:\n{}",
        violations.join("\n")
    );
}

#[test]
fn cli_isolation_rejects_regressions_and_allows_generic_cli_code() {
    let bad_protocol = syn::parse_file(
        r#"
        use vmux_api::protocol::{AgentBookmarks, AgentSpace, AgentRequest};
        use vmux_api::browser::AgentOpenBrowser;
        use vmux_app::bookmark::cli_commands::AgentBookmarkPin;
        #[cfg(test)]
        mod tests {
            use vmux_api::protocol::AgentBookmarks;
        }
        "#,
    )
    .unwrap();
    let non_driver_hits = collect_protocol_and_feature_violations(&bad_protocol, false);
    assert!(
        non_driver_hits
            .iter()
            .any(|hit| hit.contains("AgentBookmarks"))
    );
    assert!(non_driver_hits.iter().any(|hit| hit.contains("AgentSpace")));
    assert!(
        non_driver_hits
            .iter()
            .any(|hit| hit.contains("AgentRequest"))
    );
    assert!(
        non_driver_hits
            .iter()
            .any(|hit| hit.contains("vmux_api::browser"))
    );
    assert!(
        non_driver_hits
            .iter()
            .any(|hit| hit.contains("cli_commands"))
    );

    let driver_envelope = syn::parse_file(
        r#"
        use vmux_api::protocol::{AgentCommandResult, AgentImage, AgentQueryResult, AgentRequest, AgentRequestId};
        "#,
    )
    .unwrap();
    assert!(collect_protocol_and_feature_violations(&driver_envelope, true).is_empty());

    let bad_driver_domain = syn::parse_file(
        r#"
        use vmux_api::protocol::AgentSpace;
        "#,
    )
    .unwrap();
    assert!(!collect_protocol_and_feature_violations(&bad_driver_domain, true).is_empty());

    let bad_socket = syn::parse_file(
        r#"
        fn bypass(path: &std::path::Path) {
            let _ = std::os::unix::net::UnixStream::connect(path);
        }
        #[cfg(test)]
        mod tests {
            fn fixture(path: &std::path::Path) {
                let _ = std::os::unix::net::UnixStream::connect(path);
            }
        }
        "#,
    )
    .unwrap();
    let socket_hits = collect_socket_bypass_violations(&bad_socket);
    assert_eq!(socket_hits.len(), 1);
    assert!(socket_hits[0].contains("UnixStream"));

    let bad_literals = syn::parse_file(
        r#"
        fn route() {
            let _ = "bookmark_list";
            let _ = "get_settings";
            let _ = "agent.layout.open_page";
        }
        #[cfg(test)]
        mod tests {
            fn fixture() {
                let _ = "bookmark_list";
            }
        }
        "#,
    )
    .unwrap();
    let literal_hits = collect_forbidden_agent_literals(&bad_literals);
    assert_eq!(literal_hits.len(), 3);

    let clean_generic = syn::parse_file(
        r#"
        use vmux_ecs::cli::CliInvocation;
        use vmux_tool::{CliResponder, CliToolRequest, CliToolSet};
        fn forward() {
            let _ = "json";
            let _ = "anchor";
            let _ = "profile";
        }
        "#,
    )
    .unwrap();
    assert!(collect_protocol_and_feature_violations(&clean_generic, false).is_empty());
    assert!(collect_socket_bypass_violations(&clean_generic).is_empty());
    assert!(collect_forbidden_agent_literals(&clean_generic).is_empty());
}

fn collect_protocol_and_feature_violations(file: &syn::File, is_driver: bool) -> Vec<String> {
    let mut visitor = ProtocolVisitor {
        is_driver,
        hits: Vec::new(),
    };
    for item in &file.items {
        if !is_cfg_test_item(item) {
            visitor.visit_item(item);
        }
    }
    visitor.hits
}

fn collect_socket_bypass_violations(file: &syn::File) -> Vec<String> {
    let mut visitor = SocketBypassVisitor::default();
    for item in &file.items {
        if !is_cfg_test_item(item) {
            visitor.visit_item(item);
        }
    }
    visitor.hits
}

fn collect_forbidden_agent_literals(file: &syn::File) -> Vec<String> {
    let mut visitor = AgentLiteralVisitor::default();
    for item in &file.items {
        if !is_cfg_test_item(item) {
            visitor.visit_item(item);
        }
    }
    visitor.hits
}

struct ProtocolVisitor {
    is_driver: bool,
    hits: Vec<String>,
}

impl ProtocolVisitor {
    fn check_path_segments(&mut self, segments: &[String]) {
        let joined = segments.join("::");
        if joined.contains("vmux_api::browser") {
            self.hits.push(format!("forbidden import/path `{joined}`"));
            return;
        }
        if joined.contains("vmux_app::") && segments.iter().any(|seg| seg == "cli_commands") {
            self.hits
                .push(format!("forbidden feature CLI import `{joined}`"));
            return;
        }
        if let Some(pos) = segments.iter().position(|seg| seg == "protocol")
            && pos > 0
            && segments[pos - 1] == "vmux_api"
            && let Some(ident) = segments.get(pos + 1)
            && (ident.starts_with("Agent") || ident.starts_with("AGENT_"))
        {
            let allowed =
                self.is_driver && ALLOWED_DRIVER_ENVELOPE_AGENT_TYPES.contains(&ident.as_str());
            if !allowed {
                self.hits
                    .push(format!("forbidden vmux_api::protocol agent type `{ident}`"));
            }
        }
    }

    fn walk_use_tree(&mut self, prefix: &mut Vec<String>, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.walk_use_tree(prefix, &path.tree);
                prefix.pop();
            }
            UseTree::Name(name) => {
                prefix.push(name.ident.to_string());
                self.check_path_segments(prefix);
                prefix.pop();
            }
            UseTree::Rename(rename) => {
                prefix.push(rename.ident.to_string());
                self.check_path_segments(prefix);
                prefix.pop();
            }
            UseTree::Glob(_) => {
                prefix.push("*".to_string());
                self.check_path_segments(prefix);
                prefix.pop();
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.walk_use_tree(prefix, item);
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for ProtocolVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_cfg_test_item(item) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut prefix = Vec::new();
        self.walk_use_tree(&mut prefix, &item.tree);
    }

    fn visit_expr_path(&mut self, expr: &'ast ExprPath) {
        let segments: Vec<String> = expr
            .path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        self.check_path_segments(&segments);
        visit::visit_expr_path(self, expr);
    }

    fn visit_type_path(&mut self, ty: &'ast TypePath) {
        let segments: Vec<String> = ty
            .path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        self.check_path_segments(&segments);
        visit::visit_type_path(self, ty);
    }
}

#[derive(Default)]
struct SocketBypassVisitor {
    hits: Vec<String>,
}

impl SocketBypassVisitor {
    fn walk_use_tree(&mut self, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => self.walk_use_tree(&path.tree),
            UseTree::Name(name) if name.ident == "UnixStream" => {
                self.hits
                    .push("raw UnixStream import is forbidden in vmux_cli".to_string());
            }
            UseTree::Rename(rename) if rename.ident == "UnixStream" => {
                self.hits
                    .push("raw UnixStream import is forbidden in vmux_cli".to_string());
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.walk_use_tree(item);
                }
            }
            _ => {}
        }
    }
}

impl<'ast> Visit<'ast> for SocketBypassVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_cfg_test_item(item) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        self.walk_use_tree(&item.tree);
    }

    fn visit_expr_path(&mut self, expr: &'ast ExprPath) {
        let segments: Vec<String> = expr
            .path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        if segments
            .windows(2)
            .any(|pair| pair == ["UnixStream", "connect"])
        {
            self.hits.push(format!(
                "raw socket bypass `{}` is forbidden in vmux_cli",
                segments.join("::")
            ));
        }
        if segments.iter().any(|seg| seg == "send_browser_open") {
            self.hits
                .push("browser bypass `send_browser_open` is forbidden in vmux_cli".to_string());
        }
        visit::visit_expr_path(self, expr);
    }
}

#[derive(Default)]
struct AgentLiteralVisitor {
    hits: Vec<String>,
}

impl<'ast> Visit<'ast> for AgentLiteralVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_cfg_test_item(item) {
            visit::visit_item(self, item);
        }
    }

    fn visit_lit_str(&mut self, literal: &'ast LitStr) {
        let value = literal.value();
        if FORBIDDEN_AGENT_TOOL_LITERALS.contains(&value.as_str())
            || FORBIDDEN_AGENT_TOOL_PREFIXES
                .iter()
                .any(|prefix| value.starts_with(prefix))
        {
            self.hits.push(format!("{value:?}"));
        }
    }
}

fn is_cfg_test_item(item: &Item) -> bool {
    let attrs: &[Attribute] = match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => return false,
    };
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .to_token_stream()
                .to_string()
                .replace(' ', "")
                .contains("(test)")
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
            if matches!(name, "target" | "tests" | "benches" | "examples") {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs")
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
