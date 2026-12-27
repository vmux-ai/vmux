use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Default)]
pub(crate) struct ExtractedApi {
    pub(crate) plugins: Vec<String>,
    pub(crate) components: Vec<String>,
    pub(crate) messages: Vec<String>,
    pub(crate) events: Vec<String>,
    pub(crate) ui_states: Vec<String>,
}

pub(crate) fn parse_publish_sdk_crates(raw: &str) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    let mut in_block = false;
    let mut name = String::new();
    let mut dir = String::new();
    let mut tier = String::new();
    let mut in_sdk_closure = false;

    for line in raw.lines() {
        let trimmed = strip_toml_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "[[publish.crates]]" || trimmed.starts_with('[') {
            if in_block && tier == "sdk" && !name.is_empty() && !dir.is_empty() {
                out.push((name.clone(), dir.clone(), in_sdk_closure));
            }
            in_block = trimmed == "[[publish.crates]]";
            name.clear();
            dir.clear();
            tier.clear();
            in_sdk_closure = false;
            continue;
        }
        if !in_block {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "name" => name = unquote_toml(v),
                "dir" => dir = unquote_toml(v),
                "tier" => tier = unquote_toml(v),
                "in_sdk_closure" => in_sdk_closure = v.trim() == "true",
                _ => {}
            }
        }
    }
    if in_block && tier == "sdk" && !name.is_empty() && !dir.is_empty() {
        out.push((name, dir, in_sdk_closure));
    }
    out
}

pub(crate) fn parse_package_meta(raw: &str) -> (String, String) {
    let mut section = String::new();
    let mut description = String::new();
    let mut license = "MIT OR Apache-2.0".to_string();
    for line in raw.lines() {
        let trimmed = strip_toml_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(sec) = parse_section_header(trimmed) {
            section = sec;
            continue;
        }
        if section != "package" {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "description" => description = unquote_toml(v),
                "license" => {
                    let parsed = unquote_toml(v);
                    if !parsed.is_empty() {
                        license = parsed;
                    }
                }
                _ => {}
            }
        }
    }
    (description, license)
}

pub(crate) fn parse_cargo_features(raw: &str) -> Vec<(String, Vec<String>)> {
    let mut section = String::new();
    let mut features = Vec::new();
    let mut pending_key: Option<String> = None;
    let mut pending_buf = String::new();

    for line in raw.lines() {
        let trimmed = strip_toml_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(sec) = parse_section_header(trimmed) {
            if let Some(key) = pending_key.take() {
                features.push((key, parse_toml_string_array(&pending_buf)));
                pending_buf.clear();
            }
            section = sec;
            continue;
        }
        if section != "features" {
            continue;
        }
        if let Some(key) = pending_key.clone() {
            pending_buf.push(' ');
            pending_buf.push_str(trimmed);
            if pending_buf.contains(']') {
                features.push((key, parse_toml_string_array(&pending_buf)));
                pending_key = None;
                pending_buf.clear();
            }
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = unquote_toml(k.trim());
            let val = v.trim();
            if val.starts_with('[') && !val.contains(']') {
                pending_key = Some(key);
                pending_buf.clear();
                pending_buf.push_str(val);
            } else {
                features.push((key, parse_toml_string_array(val)));
            }
        }
    }
    if let Some(key) = pending_key {
        features.push((key, parse_toml_string_array(&pending_buf)));
    }
    features
}

pub(crate) fn parse_cargo_deps(raw: &str) -> (BTreeSet<String>, bool) {
    let mut section = String::new();
    let mut deps = BTreeSet::new();
    let mut has_os_target = false;
    let mut brace_depth = 0usize;

    for line in raw.lines() {
        let trimmed = strip_toml_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if brace_depth == 0
            && let Some(sec) = parse_section_header(trimmed)
        {
            if sec.starts_with("target.")
                && sec.contains("target_os")
                && sec.ends_with(".dependencies")
            {
                has_os_target = true;
            }
            if let Some(sub) = sec.strip_prefix("dependencies.")
                && let Some(dep_name) = sub.split('.').next()
            {
                deps.insert(unquote_toml(dep_name));
            }
            section = sec;
            continue;
        }
        let is_dep_section = section == "dependencies"
            || (section.starts_with("target.") && section.ends_with(".dependencies"));
        if !is_dep_section {
            continue;
        }
        if brace_depth == 0
            && let Some((k, v)) = trimmed.split_once('=')
        {
            let dep_key = unquote_toml(k.trim());
            if !dep_key.is_empty() {
                deps.insert(dep_key);
            }
            brace_depth = update_brace_depth(brace_depth, v);
        } else {
            brace_depth = update_brace_depth(brace_depth, trimmed);
        }
    }
    (deps, has_os_target)
}

pub(crate) fn build_sdk_feature_map(
    features: &[(String, Vec<String>)],
) -> BTreeMap<String, String> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for (feat, items) in features {
        for item in items {
            if let Some(crate_name) = item.strip_prefix("dep:") {
                if !crate_name.starts_with("vmux_") {
                    continue;
                }
                let domain = crate_name
                    .strip_prefix("vmux_")
                    .unwrap_or(crate_name)
                    .replace('_', "-");
                let replace = match map.get(crate_name) {
                    None => true,
                    Some(prev) => {
                        if feat == &domain {
                            true
                        } else if prev == &domain {
                            false
                        } else {
                            feat.len() < prev.len()
                        }
                    }
                };
                if replace {
                    map.insert(crate_name.to_string(), feat.clone());
                }
            }
        }
    }
    map
}

pub(crate) fn scan_crate_api(crate_dir: &Path) -> ExtractedApi {
    let src_dir = crate_dir.join("src");
    let lib_path = src_dir.join("lib.rs");
    let mut files = Vec::new();
    if lib_path.is_file() {
        println!("cargo:rerun-if-changed={}", lib_path.display());
        if let Ok(lib_src) = fs::read_to_string(&lib_path) {
            let mods = collect_pub_use_mods(&lib_src);
            files.push(lib_src);
            for mod_name in mods {
                push_if_file(&src_dir.join(format!("{mod_name}.rs")), &mut files);
            }
        }
    }
    push_if_file(&src_dir.join("model.rs"), &mut files);

    let mut plugins = BTreeSet::new();
    let mut components = BTreeSet::new();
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
            &mut messages,
            &mut events,
            &mut ui_states,
        );
    }

    ExtractedApi {
        plugins: plugins.into_iter().collect(),
        components: components.into_iter().collect(),
        messages: messages.into_iter().collect(),
        events: events.into_iter().collect(),
        ui_states: ui_states.into_iter().collect(),
    }
}

fn push_if_file(path: &Path, files: &mut Vec<String>) {
    if path.is_file() {
        println!("cargo:rerun-if-changed={}", path.display());
        if let Ok(src) = fs::read_to_string(path) {
            files.push(src);
        }
    }
}

fn collect_pub_use_mods(lib_src: &str) -> BTreeSet<String> {
    let mut mods = BTreeSet::new();
    for line in lib_src.lines() {
        let trimmed = line.trim();
        let rest = trimmed
            .strip_prefix("pub use self::")
            .or_else(|| trimmed.strip_prefix("pub use crate::"))
            .or_else(|| trimmed.strip_prefix("pub use "));
        let Some(rest) = rest else {
            continue;
        };
        if let Some((first, _)) = rest.split_once("::") {
            let ident = first.trim();
            if !ident.is_empty()
                && ident != "model"
                && ident
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            {
                mods.insert(ident.to_string());
            }
        }
    }
    mods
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

fn update_brace_depth(mut depth: usize, s: &str) -> usize {
    let mut in_quote = false;
    let mut prev_escape = false;
    for ch in s.chars() {
        if prev_escape {
            prev_escape = false;
            continue;
        }
        if ch == '\\' && in_quote {
            prev_escape = true;
            continue;
        }
        if ch == '"' {
            in_quote = !in_quote;
            continue;
        }
        if !in_quote {
            if ch == '{' || ch == '[' {
                depth += 1;
            } else if (ch == '}' || ch == ']') && depth > 0 {
                depth -= 1;
            }
        }
    }
    depth
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quote = None;
    let mut prev_escape = false;
    for (idx, ch) in line.char_indices() {
        if prev_escape {
            prev_escape = false;
            continue;
        }
        if ch == '\\' && in_quote == Some('"') {
            prev_escape = true;
            continue;
        }
        match in_quote {
            Some(q) if ch == q => in_quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => in_quote = Some(ch),
            None if ch == '#' => return &line[..idx],
            None => {}
        }
    }
    line
}

fn parse_section_header(trimmed: &str) -> Option<String> {
    if trimmed.starts_with("[[") || !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return None;
    }
    Some(trimmed[1..trimmed.len() - 1].trim().to_string())
}

fn unquote_toml(val: &str) -> String {
    let trimmed = val.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        trimmed.to_string()
    }
}

fn parse_toml_string_array(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(start) = raw.find('[') else {
        return out;
    };
    let rest = &raw[start + 1..];
    let slice = rest.split(']').next().unwrap_or(rest);
    let mut chars = slice.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' || ch == '\'' {
            let quote = ch;
            let mut item = String::new();
            while let Some(c) = chars.next() {
                if c == '\\' && quote == '"' {
                    if let Some(escaped) = chars.next() {
                        item.push(escaped);
                    }
                    continue;
                }
                if c == quote {
                    break;
                }
                item.push(c);
            }
            if !item.is_empty() {
                out.push(item);
            }
        }
    }
    out
}
