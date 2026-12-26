use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;

use syn::Path;

use crate::contract::WirePaths;
use crate::manifest_gen::cargo_env;
use crate::plugin::PluginPaths;
use crate::storage::LocalFs;

pub(crate) struct CallerDeps {
    package: Option<String>,
    prefer_dev_over_optional: bool,
    required: Vec<ResolvedDep>,
    optional: Vec<ResolvedDep>,
    dev: Vec<ResolvedDep>,
}

struct ResolvedDep {
    alias: String,
    package: String,
}

impl CallerDeps {
    pub(crate) fn current() -> Self {
        let package = cargo_env("CARGO_PKG_NAME").and_then(|value| value.into_string().ok());
        let crate_name = cargo_env("CARGO_CRATE_NAME").and_then(|value| value.into_string().ok());
        let Some(manifest_dir) = cargo_env("CARGO_MANIFEST_DIR").map(PathBuf::from) else {
            return from_manifest(package, crate_name, "");
        };
        let mut body = String::new();
        if let Ok(mut file) = LocalFs::open_read(manifest_dir.join("Cargo.toml")) {
            let _ = file.read_to_string(&mut body);
        }
        from_manifest(package, crate_name, &body)
    }

    pub(crate) fn menu_crate(&self) -> String {
        resolve_first(
            self,
            &[
                ("vmux_menu", ""),
                ("vmux_app", "::menu"),
                ("vmux_sdk", "::menu"),
            ],
            "::vmux_menu",
        )
    }

    pub(crate) fn channel_crate(&self) -> String {
        resolve_first(
            self,
            &[
                ("vmux_channel", ""),
                ("vmux_ecs", "::channel"),
                ("vmux_sdk", "::channel"),
            ],
            "::vmux_channel",
        )
    }

    pub(crate) fn store_crate(&self) -> String {
        resolve_first(
            self,
            &[
                ("vmux_store", ""),
                ("vmux_ecs", "::store"),
                ("vmux_sdk", "::store"),
            ],
            "::vmux_store",
        )
    }

    pub(crate) fn api_crate(&self) -> String {
        resolve_first(
            self,
            &[("vmux_api", ""), ("vmux_sdk", "::api")],
            "::vmux_api",
        )
    }

    pub(crate) fn page_crate(&self) -> String {
        resolve_first(
            self,
            &[("vmux_page", ""), ("vmux_sdk", "::page")],
            "::vmux_page",
        )
    }

    pub(crate) fn wire_paths(&self) -> WirePaths {
        WirePaths::new(
            resolve_wire_crate(self, "serde", "::__private::serde"),
            resolve_wire_crate(self, "rkyv", "::__private::rkyv"),
        )
    }

    pub(crate) fn plugin_paths(&self) -> PluginPaths {
        let app = resolve_first(
            self,
            &[("bevy_app", ""), ("vmux_sdk", "::bevy::app")],
            "::bevy_app",
        );
        let ecs = resolve_first(
            self,
            &[("vmux_ecs", ""), ("vmux_sdk", "::ecs")],
            "::vmux_ecs",
        );
        PluginPaths::new(
            parse_path_or_fallback(&app, syn::parse_quote!(::bevy_app)),
            parse_path_or_fallback(&ecs, syn::parse_quote!(::vmux_ecs)),
        )
    }
}

fn from_manifest(
    package: Option<String>,
    crate_name: Option<String>,
    manifest: &str,
) -> CallerDeps {
    let parsed = parse_manifest(manifest);
    let mut required = Vec::new();
    let mut optional = Vec::new();
    for entry in parsed.regular.values() {
        let resolved = ResolvedDep {
            alias: normalize_ident(&entry.alias),
            package: normalize_ident(&entry.package),
        };
        if entry.optional {
            optional.push(resolved);
        } else {
            required.push(resolved);
        }
    }
    let dev = parsed
        .dev
        .values()
        .map(|entry| ResolvedDep {
            alias: normalize_ident(&entry.alias),
            package: normalize_ident(&entry.package),
        })
        .collect();
    let prefer_dev_over_optional = match (package.as_deref(), crate_name.as_deref()) {
        (Some(pkg), Some(crate_ident)) => normalize_ident(pkg) != normalize_ident(crate_ident),
        _ => false,
    };
    CallerDeps {
        package,
        prefer_dev_over_optional,
        required,
        optional,
        dev,
    }
}

fn resolve_first(deps: &CallerDeps, candidates: &[(&str, &str)], fallback: &str) -> String {
    let self_pkg = deps.package.as_deref().map(normalize_ident);
    for &(target, suffix) in candidates {
        if self_pkg.as_deref() == Some(target) {
            return format!("::{target}{suffix}");
        }
        if let Some(dep) = deps.required.iter().find(|dep| dep.package == target) {
            return format!("::{}{suffix}", dep.alias);
        }
    }
    let secondary = if deps.prefer_dev_over_optional {
        [deps.dev.as_slice(), deps.optional.as_slice()]
    } else {
        [deps.optional.as_slice(), deps.dev.as_slice()]
    };
    for tier in secondary {
        for &(target, suffix) in candidates {
            if let Some(dep) = tier.iter().find(|dep| dep.package == target) {
                return format!("::{}{suffix}", dep.alias);
            }
        }
    }
    fallback.to_string()
}

fn resolve_wire_crate(deps: &CallerDeps, direct: &str, sdk_suffix: &str) -> Option<Path> {
    let direct_path = format!("::{direct}");
    let resolved = resolve_first(
        deps,
        &[(direct, ""), ("vmux_sdk", sdk_suffix)],
        &direct_path,
    );
    if resolved == direct_path {
        None
    } else {
        syn::parse_str::<Path>(&resolved).ok()
    }
}

fn parse_path_or_fallback(path: &str, fallback: Path) -> Path {
    syn::parse_str::<Path>(path).unwrap_or(fallback)
}

fn normalize_ident(name: &str) -> String {
    name.replace('-', "_")
}

#[derive(Default)]
struct ManifestDeps {
    regular: BTreeMap<String, DepEntry>,
    dev: BTreeMap<String, DepEntry>,
}

struct DepEntry {
    alias: String,
    package: String,
    optional: bool,
}

enum Section {
    Other,
    Deps { dev: bool },
    DepSubtable { key: String, dev: bool },
}

fn parse_manifest(manifest: &str) -> ManifestDeps {
    let mut deps = ManifestDeps::default();
    let mut section = Section::Other;
    let mut pending = String::new();
    let mut depth = 0i32;

    for raw_line in manifest.lines() {
        let stripped = strip_toml_comment(raw_line);
        let trimmed = stripped.trim();
        if trimmed.is_empty() {
            continue;
        }
        if depth == 0 && trimmed.starts_with('[') {
            pending.clear();
            section = parse_section_header(trimmed);
            if let Section::DepSubtable { key, dev } = &section {
                ensure_dep(&mut deps, key, *dev);
            }
            continue;
        }
        if matches!(section, Section::Other) {
            continue;
        }
        if !pending.is_empty() {
            pending.push(' ');
        }
        pending.push_str(trimmed);
        depth += bracket_delta(trimmed);
        if depth <= 0 {
            apply_statement(&mut deps, &section, &pending);
            pending.clear();
            depth = 0;
        }
    }
    deps
}

fn ensure_dep<'a>(deps: &'a mut ManifestDeps, key: &str, dev: bool) -> &'a mut DepEntry {
    let map = if dev {
        &mut deps.dev
    } else {
        &mut deps.regular
    };
    map.entry(key.to_string()).or_insert_with(|| DepEntry {
        alias: key.to_string(),
        package: key.to_string(),
        optional: false,
    })
}

fn apply_statement(deps: &mut ManifestDeps, section: &Section, statement: &str) {
    let Some((lhs, rhs)) = split_top_level_once(statement, '=') else {
        return;
    };
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    match section {
        Section::Other => {}
        Section::Deps { dev } => apply_dep_assignment(deps, *dev, lhs, rhs),
        Section::DepSubtable { key, dev } => {
            let entry = ensure_dep(deps, key, *dev);
            apply_dep_field(entry, unquote(lhs).as_str(), rhs);
        }
    }
}

fn apply_dep_assignment(deps: &mut ManifestDeps, dev: bool, lhs: &str, rhs: &str) {
    let segments = split_dotted_key(lhs);
    let Some(first) = segments.first() else {
        return;
    };
    let entry = ensure_dep(deps, first, dev);
    if let Some(attr) = segments.get(1) {
        apply_dep_field(entry, attr, rhs);
        return;
    }
    let Some(inner) = rhs.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return;
    };
    for part in split_top_level(inner, ',') {
        if let Some((field_key, field_val)) = split_top_level_once(&part, '=') {
            apply_dep_field(entry, unquote(field_key.trim()).as_str(), field_val.trim());
        }
    }
}

fn apply_dep_field(entry: &mut DepEntry, field: &str, value: &str) {
    match field {
        "package" => {
            let pkg = unquote(value);
            if !pkg.is_empty() {
                entry.package = pkg;
            }
        }
        "optional" if value.trim() == "true" => entry.optional = true,
        _ => {}
    }
}

fn parse_section_header(trimmed: &str) -> Section {
    if trimmed.starts_with("[[") {
        return Section::Other;
    }
    let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Section::Other;
    };
    let parts = split_dotted_key(inner);
    let slices: Vec<&str> = parts.iter().map(String::as_str).collect();
    match slices.as_slice() {
        ["dependencies"] | ["target", _, "dependencies"] => Section::Deps { dev: false },
        ["dev-dependencies"] | ["target", _, "dev-dependencies"] => Section::Deps { dev: true },
        ["dependencies", key] | ["target", _, "dependencies", key] => Section::DepSubtable {
            key: (*key).to_string(),
            dev: false,
        },
        ["dev-dependencies", key] | ["target", _, "dev-dependencies", key] => {
            Section::DepSubtable {
                key: (*key).to_string(),
                dev: true,
            }
        }
        _ => Section::Other,
    }
}

#[derive(Default)]
struct QuoteState {
    in_double: bool,
    in_single: bool,
    escaped: bool,
}

fn advance_quote(state: &mut QuoteState, ch: char) -> bool {
    if state.in_double {
        if state.escaped {
            state.escaped = false;
        } else if ch == '\\' {
            state.escaped = true;
        } else if ch == '"' {
            state.in_double = false;
        }
        return true;
    }
    if state.in_single {
        if ch == '\'' {
            state.in_single = false;
        }
        return true;
    }
    if ch == '"' {
        state.in_double = true;
        return true;
    }
    if ch == '\'' {
        state.in_single = true;
        return true;
    }
    false
}

fn strip_toml_comment(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut quotes = QuoteState::default();
    for ch in line.chars() {
        if !advance_quote(&mut quotes, ch) && ch == '#' {
            break;
        }
        out.push(ch);
    }
    out
}

fn bracket_delta(text: &str) -> i32 {
    let mut delta = 0i32;
    let mut quotes = QuoteState::default();
    for ch in text.chars() {
        if advance_quote(&mut quotes, ch) {
            continue;
        }
        match ch {
            '{' | '[' => delta += 1,
            '}' | ']' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn split_dotted_key(text: &str) -> Vec<String> {
    split_top_level(text, '.')
        .into_iter()
        .map(|part| unquote(part.trim()))
        .filter(|part| !part.is_empty())
        .collect()
}

fn split_top_level(text: &str, delimiter: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quotes = QuoteState::default();
    let mut depth = 0i32;
    for ch in text.chars() {
        if !advance_quote(&mut quotes, ch) {
            if ch == delimiter && depth == 0 {
                parts.push(std::mem::take(&mut current));
                continue;
            }
            match ch {
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                _ => {}
            }
        }
        current.push(ch);
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

fn split_top_level_once(text: &str, delimiter: char) -> Option<(String, String)> {
    let mut left = String::new();
    let mut right = String::new();
    let mut found = false;
    let mut quotes = QuoteState::default();
    let mut depth = 0i32;
    for ch in text.chars() {
        if found {
            right.push(ch);
            continue;
        }
        if !advance_quote(&mut quotes, ch) {
            if ch == delimiter && depth == 0 {
                found = true;
                continue;
            }
            match ch {
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                _ => {}
            }
        }
        left.push(ch);
    }
    found.then_some((left, right))
}

fn unquote(text: &str) -> String {
    let trimmed = text.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return inner.to_string();
    }
    if let Some(inner) = trimmed
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
    {
        return inner.to_string();
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::{CallerDeps, from_manifest};

    fn render_wire(deps: &CallerDeps) -> (String, String) {
        let wire = deps.wire_paths();
        let serde = wire.serde_path();
        let rkyv = wire.rkyv_path();
        (
            quote!(#serde).to_string().replace(' ', ""),
            quote!(#rkyv).to_string().replace(' ', ""),
        )
    }

    fn render_plugin(deps: &CallerDeps) -> (String, String) {
        let paths = deps.plugin_paths();
        let app = &paths.app;
        let ecs = &paths.ecs;
        (
            quote!(#app).to_string().replace(' ', ""),
            quote!(#ecs).to_string().replace(' ', ""),
        )
    }

    #[test]
    fn resolves_direct_workspace_dependencies_first() {
        let manifest = r#"
[package]
name = "demo_feature"

[dependencies]
bevy_app = { workspace = true }
serde = { workspace = true }
rkyv = { workspace = true }
vmux_api = { path = "../vmux_api" }
vmux_channel = { path = "../vmux_channel" }
vmux_ecs = { path = "../vmux_ecs" }
vmux_menu = { path = "../vmux_menu" }
vmux_page = { path = "../vmux_page" }
vmux_store = { path = "../vmux_store" }
vmux_sdk = { path = "../vmux_sdk" }
"#;
        let deps = from_manifest(
            Some("demo_feature".into()),
            Some("demo_feature".into()),
            manifest,
        );
        assert_eq!(deps.menu_crate(), "::vmux_menu");
        assert_eq!(deps.channel_crate(), "::vmux_channel");
        assert_eq!(deps.store_crate(), "::vmux_store");
        assert_eq!(deps.api_crate(), "::vmux_api");
        assert_eq!(deps.page_crate(), "::vmux_page");
        assert_eq!(
            render_wire(&deps),
            ("::serde".to_string(), "::rkyv".to_string())
        );
        assert_eq!(
            render_plugin(&deps),
            ("::bevy_app".to_string(), "::vmux_ecs".to_string())
        );
    }

    #[test]
    fn resolves_vmux_ecs_and_vmux_app_facades_when_direct_crates_absent() {
        let manifest = r#"
[dependencies]
vmux_ecs = { path = "../vmux_ecs", features = ["store"] }
vmux_app = { path = "../vmux_app", features = ["menu"] }
"#;
        let deps = from_manifest(
            Some("app_consumer".into()),
            Some("app_consumer".into()),
            manifest,
        );
        assert_eq!(deps.menu_crate(), "::vmux_app::menu");
        assert_eq!(deps.channel_crate(), "::vmux_ecs::channel");
        assert_eq!(deps.store_crate(), "::vmux_ecs::store");
    }

    #[test]
    fn resolves_optional_vmux_ecs_dependency_in_feature_crate() {
        let manifest = r#"
[features]
headless-host = ["vmux_ecs/headless-host"]

[dependencies]
bevy_app = { workspace = true, optional = true }
vmux_ecs = { path = "../../../sdk/vmux_ecs", optional = true }
"#;
        let deps = from_manifest(Some("vmux_acp".into()), Some("vmux_acp".into()), manifest);
        assert_eq!(deps.channel_crate(), "::vmux_ecs::channel");
        assert_eq!(deps.store_crate(), "::vmux_ecs::store");
        assert_eq!(
            render_plugin(&deps),
            ("::bevy_app".to_string(), "::vmux_ecs".to_string())
        );
    }

    #[test]
    fn resolves_pure_vmux_sdk_consumer_paths() {
        let manifest = r#"
[dependencies]
bevy_ecs = "0.20"
vmux_sdk = { path = "../vmux_sdk", features = ["ecs", "contracts", "store", "menu", "window"] }
"#;
        let deps = from_manifest(Some("sdk-pure".into()), Some("sdk".into()), manifest);
        assert_eq!(deps.menu_crate(), "::vmux_sdk::menu");
        assert_eq!(deps.channel_crate(), "::vmux_sdk::channel");
        assert_eq!(deps.store_crate(), "::vmux_sdk::store");
        assert_eq!(deps.api_crate(), "::vmux_sdk::api");
        assert_eq!(deps.page_crate(), "::vmux_sdk::page");
        assert_eq!(
            render_wire(&deps),
            (
                "::vmux_sdk::__private::serde".to_string(),
                "::vmux_sdk::__private::rkyv".to_string(),
            )
        );
        assert_eq!(
            render_plugin(&deps),
            (
                "::vmux_sdk::bevy::app".to_string(),
                "::vmux_sdk::ecs".to_string(),
            )
        );
    }

    #[test]
    fn resolves_renamed_dependencies_and_subtables() {
        let manifest = r#"
[dependencies]
my-sdk = {
    path = "../vmux_sdk",
    package = "vmux_sdk",
    features = ["ecs", "contracts"],
}

[target.'cfg(unix)'.dependencies.custom-menu]
package = "vmux_menu"
path = "../vmux_menu"
"#;
        let deps = from_manifest(
            Some("renamed_app".into()),
            Some("renamed_app".into()),
            manifest,
        );
        assert_eq!(deps.menu_crate(), "::custom_menu");
        assert_eq!(deps.store_crate(), "::my_sdk::store");
        assert_eq!(deps.channel_crate(), "::my_sdk::channel");
        assert_eq!(deps.api_crate(), "::my_sdk::api");
        assert_eq!(deps.page_crate(), "::my_sdk::page");
        assert_eq!(
            render_wire(&deps),
            (
                "::my_sdk::__private::serde".to_string(),
                "::my_sdk::__private::rkyv".to_string(),
            )
        );
        assert_eq!(
            render_plugin(&deps),
            (
                "::my_sdk::bevy::app".to_string(),
                "::my_sdk::ecs".to_string(),
            )
        );
    }

    #[test]
    fn resolves_optional_regular_deps_in_lib_and_dev_sdk_in_integration_tests() {
        let manifest = r#"
[dependencies]
rkyv = { workspace = true, optional = true }
serde = { workspace = true, optional = true }
vmux_api = { path = "../vmux_api", optional = true }
vmux_app = { path = "../vmux_app", features = ["menu"] }
vmux_ecs = { path = "../vmux_ecs", features = ["store"] }
vmux_sdk = { path = "../vmux_sdk", optional = true }

[dev-dependencies]
vmux_sdk = { path = "../vmux_sdk", features = ["window", "ui"] }
"#;
        let integration_test = from_manifest(
            Some("vmux_examples".into()),
            Some("sdk_docs".into()),
            manifest,
        );
        assert_eq!(integration_test.api_crate(), "::vmux_sdk::api");
        assert_eq!(integration_test.page_crate(), "::vmux_sdk::page");
        assert_eq!(integration_test.menu_crate(), "::vmux_app::menu");
        assert_eq!(integration_test.store_crate(), "::vmux_ecs::store");
        assert_eq!(
            render_wire(&integration_test),
            (
                "::vmux_sdk::__private::serde".to_string(),
                "::vmux_sdk::__private::rkyv".to_string(),
            )
        );

        let library_target = from_manifest(
            Some("vmux_examples".into()),
            Some("vmux_examples".into()),
            manifest,
        );
        assert_eq!(library_target.api_crate(), "::vmux_api");
        assert_eq!(library_target.page_crate(), "::vmux_sdk::page");
        assert_eq!(
            render_wire(&library_target),
            ("::serde".to_string(), "::rkyv".to_string())
        );
    }

    #[test]
    fn prefers_required_dependencies_over_dev_dependencies_and_matches_self_package() {
        let manifest = r#"
[dependencies]
vmux_sdk = { path = "../vmux_sdk", features = ["contracts"] }

[dev-dependencies]
serde = "1"
rkyv = "0.8"
vmux_api = { path = "../vmux_api" }
"#;
        let deps = from_manifest(
            Some("lib_with_dev_deps".into()),
            Some("integration".into()),
            manifest,
        );
        assert_eq!(deps.api_crate(), "::vmux_sdk::api");
        assert_eq!(
            render_wire(&deps),
            (
                "::vmux_sdk::__private::serde".to_string(),
                "::vmux_sdk::__private::rkyv".to_string(),
            )
        );

        let self_store = from_manifest(Some("vmux_store".into()), Some("vmux_store".into()), "");
        assert_eq!(self_store.store_crate(), "::vmux_store");
    }
}
