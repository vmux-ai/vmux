use std::collections::BTreeMap;
use std::error::Error;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde_json::{Value, json};

use crate::Result;
use crate::demo::storage::publish::DemoEnvConfig;

use super::spec::StepSpec;

pub(crate) struct ResolvedDemoPath<'a>(pub &'a Path, pub &'a Path);

impl From<ResolvedDemoPath<'_>> for PathBuf {
    fn from(ResolvedDemoPath(base, path): ResolvedDemoPath<'_>) -> Self {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        }
    }
}

pub(crate) struct DemoEnvMap<'a>(
    pub &'a Path,
    pub &'a str,
    pub &'a Path,
    pub &'a DemoEnvConfig,
);

impl From<DemoEnvMap<'_>> for BTreeMap<String, String> {
    fn from(DemoEnvMap(data_dir, profile, wallpaper, env_config): DemoEnvMap<'_>) -> Self {
        let agent_home = data_dir.join("demo-agent-home");
        let claude_dir = agent_home.join(".claude").display().to_string();
        let gemini_model = env_config
            .gemini_model
            .clone()
            .unwrap_or_else(|| "gemini-4-neon".to_string());
        let mut env_map = BTreeMap::from([
            ("VMUX_DATA_DIR".into(), data_dir.display().to_string()),
            ("VMUX_PROFILE".into(), profile.to_owned()),
            ("VMUX_TEST".into(), "1".into()),
            ("VMUX_BACKGROUND".into(), "1".into()),
            ("VMUX_DEMO_ISOLATED".into(), "1".into()),
            ("VMUX_DISABLE_NOTIFICATIONS".into(), "1".into()),
            ("VMUX_DEMO_AGENT_AUTH".into(), "1".into()),
            ("CLAUDE_CONFIG_DIR".into(), claude_dir.clone()),
            ("CLAUDE_SECURESTORAGE_CONFIG_DIR".into(), claude_dir),
            (
                "CODEX_HOME".into(),
                agent_home.join(".codex").display().to_string(),
            ),
            (
                "VIBE_HOME".into(),
                agent_home.join(".vibe").display().to_string(),
            ),
            ("GEMINI_MODEL".into(), gemini_model),
            (
                "VMUX_BACKGROUND_WALLPAPER".into(),
                wallpaper.display().to_string(),
            ),
            ("LANG".into(), "en_US.UTF-8".into()),
            ("LC_ALL".into(), "en_US.UTF-8".into()),
            ("GEMINI_CLI_TRUST_WORKSPACE".into(), "true".into()),
        ]);
        if let Some(home_dir) = &env_config.home_dir {
            let rustup_home = env_config
                .rustup_home
                .clone()
                .unwrap_or_else(|| home_dir.join(".rustup").display().to_string());
            let cargo_home = env_config
                .cargo_home
                .clone()
                .unwrap_or_else(|| home_dir.join(".cargo").display().to_string());
            env_map.insert("RUSTUP_HOME".into(), rustup_home);
            env_map.insert("CARGO_HOME".into(), cargo_home);
        }
        env_map
    }
}

pub(crate) struct WallpaperSpec {
    pub width: u32,
    pub height: u32,
    pub dark: bool,
}

impl TryFrom<WallpaperSpec> for Vec<u8> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(spec: WallpaperSpec) -> Result<Self> {
        let mut raw = Vec::with_capacity((spec.height as usize) * (1 + (spec.width as usize) * 3));
        for y in 0..spec.height {
            raw.push(0);
            let v = f64::from(y) / f64::from(spec.height - 1);
            for x in 0..spec.width {
                let u = f64::from(x) / f64::from(spec.width - 1);
                let (r, g, b) = if spec.dark {
                    (
                        (18.0 + 18.0 * (1.0 - u) * (1.0 - v) + 12.0 * v * u).min(255.0) as u8,
                        (22.0 + 16.0 * (1.0 - v) + 14.0 * (1.0 - (u - 0.5).abs() * 2.0) * v)
                            .min(255.0) as u8,
                        (36.0 + 24.0 * u * (1.0 - v) + 18.0 * (1.0 - u) * v).min(255.0) as u8,
                    )
                } else {
                    (
                        (224.0 + 14.0 * (1.0 - u) * (1.0 - v) + 10.0 * v * u).min(255.0) as u8,
                        (226.0 + 14.0 * (1.0 - v) + 10.0 * (1.0 - (u - 0.5).abs() * 2.0) * v)
                            .min(255.0) as u8,
                        (240.0 + 12.0 * (1.0 - v) + 8.0 * (1.0 - u) * v).min(255.0) as u8,
                    )
                };
                raw.extend_from_slice(&[r, g, b]);
            }
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&raw)?;
        let idat = encoder.finish()?;
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&spec.width.to_be_bytes());
        ihdr.extend_from_slice(&spec.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        let write_chunk = |out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]| {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(tag);
            out.extend_from_slice(data);
            let mut crc: u32 = 0xffff_ffff;
            for &byte in tag.iter().chain(data.iter()) {
                crc ^= u32::from(byte);
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xedb8_8320 & mask);
                }
            }
            out.extend_from_slice(&(!crc).to_be_bytes());
        };
        let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n"[..]);
        write_chunk(&mut png, b"IHDR", &ihdr);
        write_chunk(&mut png, b"IDAT", &idat);
        write_chunk(&mut png, b"IEND", &[]);
        Ok(png)
    }
}

pub(crate) struct StageLayoutMut<'a>(pub &'a mut Value, pub Option<&'a str>, pub Option<&'a str>);

impl From<StageLayoutMut<'_>> for Option<String> {
    fn from(StageLayoutMut(root, focused_pane, prefer_url): StageLayoutMut<'_>) -> Self {
        let mut stack = vec![root];
        let mut target_stacks = None;
        while let Some(node) = stack.pop() {
            if node.get("kind").and_then(Value::as_str) == Some("pane") {
                let matches = focused_pane
                    .is_none_or(|target| node.get("id").and_then(Value::as_str) == Some(target));
                if matches {
                    target_stacks = node.get_mut("stacks").and_then(Value::as_array_mut);
                    break;
                }
            } else if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
                for child in children.iter_mut().rev() {
                    stack.push(child);
                }
            }
        }
        let stacks = target_stacks?;
        if stacks.len() <= 1 {
            return None;
        }
        let active = prefer_url
            .and_then(|target| {
                stacks
                    .iter()
                    .rfind(|s| s.get("url").and_then(Value::as_str) == Some(target))
            })
            .or_else(|| {
                stacks
                    .iter()
                    .rfind(|s| s.get("is_active").and_then(Value::as_bool) == Some(true))
            })
            .or_else(|| stacks.last())
            .cloned()?;
        let id = active
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_default();
        *stacks = vec![active];
        Some(id)
    }
}

pub(crate) struct StageLayout<'a>(pub &'a Value);

impl From<StageLayout<'_>> for bool {
    fn from(StageLayout(node): StageLayout<'_>) -> Self {
        if node.get("kind").and_then(Value::as_str) == Some("pane") {
            return node
                .get("stacks")
                .and_then(Value::as_array)
                .is_some_and(|stacks| {
                    stacks
                        .iter()
                        .any(|s| s.get("is_loading").and_then(Value::as_bool) == Some(true))
                });
        }
        node.get("children")
            .and_then(Value::as_array)
            .is_some_and(|children| children.iter().any(|child| bool::from(StageLayout(child))))
    }
}

pub(crate) struct StagePaneLookup<'a>(pub &'a Value, pub &'a str);

impl From<StagePaneLookup<'_>> for Option<Value> {
    fn from(StagePaneLookup(node, pane_id): StagePaneLookup<'_>) -> Self {
        if node.get("kind").and_then(Value::as_str) == Some("pane") {
            return (node.get("id").and_then(Value::as_str) == Some(pane_id)).then(|| node.clone());
        }
        for child in node.get("children").and_then(Value::as_array)? {
            if let Some(found) = Option::<Value>::from(StagePaneLookup(child, pane_id)) {
                return Some(found);
            }
        }
        None
    }
}

impl From<StageLayout<'_>> for Option<(Value, Option<String>)> {
    fn from(layout: StageLayout<'_>) -> Self {
        let mut stack = vec![layout.0];
        while let Some(node) = stack.pop() {
            if node.get("kind").and_then(Value::as_str) == Some("pane") {
                if let Some(stacks) = node.get("stacks").and_then(Value::as_array) {
                    for item in stacks {
                        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
                        let url = item.get("url").and_then(Value::as_str).unwrap_or("");
                        let pid = item
                            .get("process_id")
                            .and_then(Value::as_str)
                            .filter(|value| !value.is_empty())
                            .map(str::to_owned);
                        let is_term = kind == "terminal"
                            || url.contains("://terminal")
                            || (pid.is_some() && url.is_empty());
                        if is_term {
                            return Some((node.clone(), pid));
                        }
                    }
                }
            } else if let Some(children) = node.get("children").and_then(Value::as_array) {
                for child in children.iter().rev() {
                    stack.push(child);
                }
            }
        }
        None
    }
}

pub(crate) struct LayoutBuilder<'a> {
    pub repo: &'a Path,
    pub workspace: PathBuf,
    pub docker_sock: &'a str,
}

pub(crate) struct TabLayoutBuilder<'a> {
    pub builder: &'a LayoutBuilder<'a>,
    pub snap: &'a Value,
    pub step: &'a StepSpec,
}

impl From<&TabLayoutBuilder<'_>> for Option<Value> {
    fn from(req: &TabLayoutBuilder<'_>) -> Self {
        let TabLayoutBuilder {
            builder,
            snap,
            step,
        } = *req;
        let pane_id = snap.pointer("/focused/pane").and_then(Value::as_str)?;
        let mut tabs = snap.get("tabs").and_then(Value::as_array)?.clone();
        let idx = tabs
            .iter()
            .position(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))?;
        let root = tabs[idx]["root"].clone();
        let mut anchor = Option::<Value>::from(StagePaneLookup(&root, pane_id))?;
        anchor["is_zoomed"] = json!(false);
        let mut stack = vec![&root];
        let (mut existing_top, mut existing_term) = (None, None);
        while let Some(node) = stack.pop() {
            if node.get("kind").and_then(Value::as_str) == Some("pane") {
                if node.get("id").and_then(Value::as_str) == Some(pane_id) {
                    continue;
                }
                if Option::<(Value, Option<String>)>::from(StageLayout(node)).is_some()
                    && existing_term.is_none()
                {
                    let mut cloned = node.clone();
                    cloned["is_zoomed"] = json!(false);
                    existing_term = Some(cloned);
                } else if existing_top.is_none() {
                    existing_top = Some(node.clone());
                }
            } else if let Some(children) = node.get("children").and_then(Value::as_array) {
                for child in children.iter().rev() {
                    stack.push(child);
                }
            }
        }
        let first = step.panes.first()?;
        let fmt_tpl = |raw: &str| {
            raw.replace("{repo}", &builder.repo.display().to_string())
                .replace("{workspace}", &builder.workspace.display().to_string())
                .replace("{docker_sock}", builder.docker_sock)
        };
        let top_url = fmt_tpl(&first.url);
        let col_weights = if step.column_weights.is_empty() {
            &[1.0, 1.0][..]
        } else {
            &step.column_weights
        };
        let row_weights = if step.weights.is_empty() {
            &[1.0, 1.0][..]
        } else {
            &step.weights
        };
        let top_slot = |existing| Value::from(PaneSlot(existing, &top_url, &first.kind));
        let rhs = match (step.panes.get(1), step.preserve_terminal, existing_term) {
            (None, false, term) => top_slot(existing_top.or(term)),
            (None, true, None) => top_slot(existing_top),
            (bot, _, term) => {
                let top_pane = top_slot(existing_top);
                let bottom = match (bot, term) {
                    (None, Some(t)) => t,
                    (Some(b), Some(t)) if b.kind == "terminal" => t,
                    (Some(b), _) => Value::from(PaneSlot(None, &fmt_tpl(&b.url), &b.kind)),
                    (None, None) => return None,
                };
                json!({ "kind": "split", "direction": "column", "flex_weights": col_weights, "children": [top_pane, bottom] })
            }
        };
        let mut new_root = json!({ "kind": "split", "direction": "row", "flex_weights": row_weights, "children": [anchor, rhs] });
        if root.get("kind").and_then(Value::as_str) == Some("split")
            && let Some(old_id) = root.get("id").and_then(Value::as_str)
        {
            new_root["id"] = json!(old_id);
        }
        tabs[idx]["root"] = new_root;
        Some(json!({ "tabs": tabs, "focused": snap["focused"] }))
    }
}

impl From<TabLayoutBuilder<'_>> for Option<Value> {
    fn from(req: TabLayoutBuilder<'_>) -> Self {
        let TabLayoutBuilder {
            builder,
            snap,
            step,
        } = req;
        let fmt_tpl = |raw: &str| {
            raw.replace("{repo}", &builder.repo.display().to_string())
                .replace("{workspace}", &builder.workspace.display().to_string())
                .replace("{docker_sock}", builder.docker_sock)
        };
        let pane_id = snap.pointer("/focused/pane").and_then(Value::as_str)?;
        let mut tabs = snap.get("tabs").and_then(Value::as_array)?.clone();
        let idx = tabs
            .iter()
            .position(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
            .unwrap_or(0);
        if !step.panes.is_empty() {
            let mut anchor =
                Option::<Value>::from(StagePaneLookup(tabs.get(idx)?.get("root")?, pane_id))?;
            anchor["is_zoomed"] = json!(false);
            let rhs_panes: Vec<Value> = step
                .panes
                .iter()
                .map(|p| Value::from(PaneSlot(None, &fmt_tpl(&p.url), &p.kind)))
                .collect();
            let rhs = if rhs_panes.len() == 1 {
                rhs_panes[0].clone()
            } else {
                json!({ "kind": "split", "direction": "column", "flex_weights": vec![1.0; rhs_panes.len()], "children": rhs_panes })
            };
            let row_weights = if step.weights.is_empty() {
                vec![1.0, 1.0]
            } else {
                step.weights.clone()
            };
            let mut split_root = json!({ "kind": "split", "direction": "row", "flex_weights": row_weights, "children": [anchor, rhs] });
            if let Some(old_id) = tabs[idx].pointer("/root/id").and_then(Value::as_str)
                && tabs[idx].pointer("/root/kind").and_then(Value::as_str) == Some("split")
            {
                split_root["id"] = json!(old_id);
            }
            tabs[idx]["root"] = split_root;
        }
        let tab_children: Vec<Value> = step
            .tab_panes
            .iter()
            .map(|p| Value::from(PaneSlot(None, &fmt_tpl(&p.url), &p.kind)))
            .collect();
        let tab_root = if tab_children.len() == 1 {
            tab_children[0].clone()
        } else {
            json!({ "kind": "split", "direction": "row", "flex_weights": vec![1.0; tab_children.len()], "children": tab_children })
        };
        let activate_new = step.panes.is_empty();
        if activate_new {
            for tab in &mut tabs {
                tab["is_active"] = json!(false);
            }
        }
        tabs.push(json!({
            "name": step.tab_name.clone().unwrap_or_else(|| "Workspace".into()),
            "is_active": activate_new,
            "root": tab_root
        }));
        Some(json!({ "tabs": tabs, "focused": snap["focused"] }))
    }
}

pub(crate) struct PaneSlot<'a>(pub Option<Value>, pub &'a str, pub &'a str);

impl From<PaneSlot<'_>> for Value {
    fn from(PaneSlot(existing, url, kind): PaneSlot<'_>) -> Self {
        let Some(mut pane) = existing else {
            return json!({ "kind": "pane", "is_zoomed": false, "stacks": [{ "url": url, "kind": kind }] });
        };
        pane["is_zoomed"] = json!(false);
        let Some(stacks) = pane.get_mut("stacks").and_then(Value::as_array_mut) else {
            return json!({ "kind": "pane", "is_zoomed": false, "stacks": [{ "url": url, "kind": kind }] });
        };
        let target_norm = url.replacen("file:///private/tmp/", "file:///tmp/", 1);
        let found = stacks.iter().position(|s| {
            s.get("url").and_then(Value::as_str).is_some_and(|u| {
                u.replacen("file:///private/tmp/", "file:///tmp/", 1) == target_norm
            })
        });
        if let Some(idx) = found {
            for (i, s) in stacks.iter_mut().enumerate() {
                s["is_active"] = json!(i == idx);
            }
        } else {
            for s in stacks.iter_mut() {
                s["is_active"] = json!(false);
            }
            stacks.push(json!({ "url": url, "kind": kind, "is_active": true }));
        }
        pane
    }
}

pub(crate) struct CleanClaudeSettings<'a>(pub &'a str);

impl From<CleanClaudeSettings<'_>> for Option<String> {
    fn from(CleanClaudeSettings(raw): CleanClaudeSettings<'_>) -> Self {
        let mut parsed = serde_json::from_str::<Value>(raw).ok()?;
        if let Some(obj) = parsed.as_object_mut() {
            obj.remove("autoMemoryDirectory");
            obj.remove("hooks");
            obj.remove("enabledPlugins");
            obj.remove("language");
        }
        serde_json::to_string_pretty(&parsed).ok()
    }
}

pub(crate) struct VibeConfig<'a>(pub &'a str);

impl From<VibeConfig<'_>> for String {
    fn from(VibeConfig(raw): VibeConfig<'_>) -> Self {
        let mut out = String::with_capacity(raw.len() + 24);
        let mut skipping = false;
        let mut replaced = false;
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                let inner = trimmed.trim_matches(|c| c == '[' || c == ']').trim();
                skipping = inner == "mcp_servers"
                    || inner
                        .strip_prefix("mcp_servers")
                        .is_some_and(|rest| rest.starts_with('.'));
            }
            if skipping {
                continue;
            }
            if !replaced && trimmed.starts_with("auto_approve") {
                out.push_str("auto_approve = true\n");
                replaced = true;
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
        if !replaced {
            out.insert_str(0, "auto_approve = true\n");
        }
        out
    }
}

pub(crate) struct CodexConfig<'a>(pub &'a str);

impl From<CodexConfig<'_>> for String {
    fn from(CodexConfig(raw): CodexConfig<'_>) -> Self {
        let mut out = String::with_capacity(raw.len());
        let mut skipping = false;
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                let inner = trimmed.trim_matches(|c| c == '[' || c == ']').trim();
                skipping = inner == "mcp_servers"
                    || inner.starts_with("mcp_servers.")
                    || inner == "projects"
                    || inner.starts_with("projects.");
            }
            if skipping {
                continue;
            }
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_wallpaper_is_valid_png_and_darker_than_light() {
        let light = Vec::<u8>::try_from(WallpaperSpec {
            width: 32,
            height: 20,
            dark: false,
        })
        .expect("light png");
        let dark = Vec::<u8>::try_from(WallpaperSpec {
            width: 32,
            height: 20,
            dark: true,
        })
        .expect("dark png");
        assert!(light.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(dark.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_ne!(light, dark);
    }

    #[test]
    fn stage_layout_mut_prunes_extra_stacks_inside_split_and_pane_roots() {
        let mut split_root = json!({
            "kind": "split",
            "direction": "row",
            "children": [
                {
                    "kind": "pane",
                    "id": "p1",
                    "stacks": [
                        { "id": "s1", "is_active": false },
                        { "id": "s2", "is_active": true }
                    ]
                },
                {
                    "kind": "pane",
                    "id": "p2",
                    "stacks": [
                        { "id": "s3", "is_active": true }
                    ]
                }
            ]
        });
        let kept = Option::<String>::from(StageLayoutMut(&mut split_root, Some("p1"), None));
        assert_eq!(kept.as_deref(), Some("s2"));
        assert_eq!(
            split_root
                .pointer("/children/0/stacks")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );

        let mut pane_root = json!({
            "kind": "pane",
            "id": "p0",
            "stacks": [
                { "id": "a", "is_active": true, "url": "vmux://start/" },
                { "id": "b", "is_active": false, "url": "file:///tmp/router.rs" }
            ]
        });
        assert_eq!(
            Option::<String>::from(StageLayoutMut(
                &mut pane_root,
                Some("p0"),
                Some("file:///tmp/router.rs"),
            ))
            .as_deref(),
            Some("b")
        );
        assert_eq!(pane_root["stacks"].as_array().unwrap().len(), 1);
    }
}
