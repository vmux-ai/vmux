use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct ExtractedApi {
    pub(crate) plugins: Vec<String>,
    pub(crate) components: Vec<String>,
    pub(crate) resources: Vec<String>,
    pub(crate) messages: Vec<String>,
    pub(crate) events: Vec<String>,
    pub(crate) ui_states: Vec<String>,
}

pub(crate) fn scan_crate_api(crate_dir: &Path) -> ExtractedApi {
    let src_dir = crate_dir.join("src");
    let lib_path = src_dir.join("lib.rs");
    let mut files = Vec::new();
    let mut seen_paths = BTreeSet::new();

    if lib_path.is_file() {
        println!("cargo:rerun-if-changed={}", lib_path.display());
        if let Ok(lib_src) = fs::read_to_string(&lib_path) {
            let mods = collect_public_mods(&lib_src);
            files.push(lib_src);
            seen_paths.insert(lib_path);
            for mod_name in mods {
                push_if_file(
                    &src_dir.join(format!("{mod_name}.rs")),
                    &mut seen_paths,
                    &mut files,
                );
                push_if_file(
                    &src_dir.join(&mod_name).join("model.rs"),
                    &mut seen_paths,
                    &mut files,
                );
            }
        }
    }
    push_if_file(&src_dir.join("model.rs"), &mut seen_paths, &mut files);

    let mut plugins = BTreeSet::new();
    let mut components = BTreeSet::new();
    let mut resources = BTreeSet::new();
    let mut messages = BTreeSet::new();
    let mut events = BTreeSet::new();
    let mut ui_states = BTreeSet::new();

    if let Some(lib_src) = files.first() {
        collect_pub_use_plugins(lib_src, &mut plugins);
    }
    for src in &files {
        scan_rust_items(
            src,
            &mut plugins,
            &mut components,
            &mut resources,
            &mut messages,
            &mut events,
            &mut ui_states,
        );
    }

    ExtractedApi {
        plugins: plugins.into_iter().collect(),
        components: components.into_iter().collect(),
        resources: resources.into_iter().collect(),
        messages: messages.into_iter().collect(),
        events: events.into_iter().collect(),
        ui_states: ui_states.into_iter().collect(),
    }
}

fn push_if_file(path: &Path, seen: &mut BTreeSet<PathBuf>, files: &mut Vec<String>) {
    if !path.is_file() || !seen.insert(path.to_path_buf()) {
        return;
    }
    println!("cargo:rerun-if-changed={}", path.display());
    if let Ok(src) = fs::read_to_string(path) {
        files.push(src);
    }
}

fn collect_public_mods(lib_src: &str) -> BTreeSet<String> {
    let mut mods = BTreeSet::new();
    for line in lib_src.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("pub mod ")
            && let Some(ident) = rest.strip_suffix(';')
        {
            let ident = ident.trim();
            if is_module_ident(ident) {
                mods.insert(ident.to_string());
            }
            continue;
        }
        let rest = trimmed
            .strip_prefix("pub use self::")
            .or_else(|| trimmed.strip_prefix("pub use crate::"))
            .or_else(|| trimmed.strip_prefix("pub use "));
        let Some(rest) = rest else {
            continue;
        };
        if let Some((first, _)) = rest.split_once("::") {
            let ident = first.trim();
            if is_module_ident(ident) {
                mods.insert(ident.to_string());
            }
        }
    }
    mods
}

fn is_module_ident(ident: &str) -> bool {
    !ident.is_empty()
        && ident != "model"
        && ident
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn collect_pub_use_plugins(lib_src: &str, plugins: &mut BTreeSet<String>) {
    let mut stmt = String::new();
    for line in lib_src.lines() {
        let trimmed = line.trim();
        if stmt.is_empty() && !trimmed.starts_with("pub use ") {
            continue;
        }
        if !stmt.is_empty() {
            stmt.push(' ');
        }
        stmt.push_str(trimmed);
        if trimmed.contains(';') {
            extract_plugin_idents_from_use(&stmt, plugins);
            stmt.clear();
        }
    }
}

fn extract_plugin_idents_from_use(stmt: &str, plugins: &mut BTreeSet<String>) {
    for token in stmt.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if token.ends_with("Plugin")
            && token.len() > "Plugin".len()
            && token.as_bytes()[0].is_ascii_uppercase()
        {
            plugins.insert(token.to_string());
        }
    }
}

fn scan_rust_items(
    src: &str,
    plugins: &mut BTreeSet<String>,
    components: &mut BTreeSet<String>,
    resources: &mut BTreeSet<String>,
    messages: &mut BTreeSet<String>,
    events: &mut BTreeSet<String>,
    ui_states: &mut BTreeSet<String>,
) {
    let mut attrs = String::new();
    let mut in_attr = false;
    let mut bracket_depth = 0usize;

    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("#[cfg(test)]") {
            break;
        }
        if trimmed.starts_with("#[") || in_attr {
            attrs.push(' ');
            attrs.push_str(trimmed);
            bracket_depth = bracket_depth + trimmed.bytes().filter(|&b| b == b'[').count()
                - trimmed
                    .bytes()
                    .filter(|&b| b == b']')
                    .count()
                    .min(bracket_depth + trimmed.bytes().filter(|&b| b == b'[').count());
            in_attr = bracket_depth > 0;
            continue;
        }
        if let Some(name) = parse_pub_type_name(trimmed) {
            if name.ends_with("Plugin") && name.len() > "Plugin".len() {
                plugins.insert(name.clone());
            }
            if attr_has_derive_trait(&attrs, "Component") {
                components.insert(name.clone());
            }
            if attr_has_derive_trait(&attrs, "Resource") {
                resources.insert(name.clone());
            }
            if attr_has_derive_trait(&attrs, "Message") {
                messages.insert(name.clone());
            }
            if attr_has_derive_trait(&attrs, "Event")
                || attr_has_derive_trait(&attrs, "EntityEvent")
                || attrs.contains("ui_event")
            {
                events.insert(name.clone());
            }
            if attrs.contains("ui_state") {
                ui_states.insert(name);
            }
        }
        attrs.clear();
    }
}

fn parse_pub_type_name(line: &str) -> Option<String> {
    let rest = line
        .strip_prefix("pub struct ")
        .or_else(|| line.strip_prefix("pub enum "))?;
    let ident: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if ident.is_empty() || !ident.as_bytes()[0].is_ascii_uppercase() {
        None
    } else {
        Some(ident)
    }
}

fn attr_has_derive_trait(attrs: &str, trait_name: &str) -> bool {
    let mut rest = attrs;
    while let Some(pos) = rest.find("derive(") {
        let after = &rest[pos + 7..];
        let Some(end) = after.find(')') else {
            break;
        };
        let list = &after[..end];
        for item in list.split(',') {
            let last = item.trim().rsplit("::").next().unwrap_or("").trim();
            if last == trait_name {
                return true;
            }
        }
        rest = &after[end + 1..];
    }
    false
}
