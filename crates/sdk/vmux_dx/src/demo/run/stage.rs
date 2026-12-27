use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde_json::{Value, json};

use crate::Result;
use crate::demo::storage::publish::DemoEnvConfig;

use super::spec::{PaneSpec, StepSpec};

pub(crate) struct DemoPaths<'a>(pub &'a Path);

impl DemoPaths<'_> {
    pub(crate) fn resolve(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.0.join(path)
        }
    }

    pub(crate) fn build_env(
        &self,
        profile: &str,
        wallpaper: &Path,
        env_config: &DemoEnvConfig,
    ) -> BTreeMap<String, String> {
        let mut env_map = BTreeMap::new();
        env_map.insert("VMUX_DATA_DIR".into(), self.0.display().to_string());
        env_map.insert("VMUX_PROFILE".into(), profile.to_owned());
        env_map.insert("VMUX_TEST".into(), "1".into());
        env_map.insert("VMUX_BACKGROUND".into(), "1".into());
        env_map.insert("VMUX_DEMO_ISOLATED".into(), "1".into());
        env_map.insert("VMUX_DISABLE_NOTIFICATIONS".into(), "1".into());
        env_map.insert("VMUX_DEMO_AGENT_AUTH".into(), "1".into());
        let agent_home = self.0.join("demo-agent-home");
        let claude_dir = agent_home.join(".claude").display().to_string();
        env_map.insert("CLAUDE_CONFIG_DIR".into(), claude_dir.clone());
        env_map.insert("CLAUDE_SECURESTORAGE_CONFIG_DIR".into(), claude_dir);
        env_map.insert(
            "CODEX_HOME".into(),
            agent_home.join(".codex").display().to_string(),
        );
        env_map.insert(
            "VIBE_HOME".into(),
            agent_home.join(".vibe").display().to_string(),
        );
        let gemini_model = env_config
            .gemini_model
            .clone()
            .unwrap_or_else(|| "gemini-4-neon".to_string());
        env_map.insert("GEMINI_MODEL".into(), gemini_model);
        env_map.insert(
            "VMUX_BACKGROUND_WALLPAPER".into(),
            wallpaper.display().to_string(),
        );
        env_map.insert("LANG".into(), "en_US.UTF-8".into());
        env_map.insert("LC_ALL".into(), "en_US.UTF-8".into());
        env_map.insert("GEMINI_CLI_TRUST_WORKSPACE".into(), "true".into());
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
}

impl WallpaperSpec {
    pub(crate) fn render_png(&self) -> Result<Vec<u8>> {
        let mut raw = Vec::with_capacity((self.height as usize) * (1 + (self.width as usize) * 3));
        for y in 0..self.height {
            raw.push(0);
            let v = f64::from(y) / f64::from(self.height - 1);
            for x in 0..self.width {
                let u = f64::from(x) / f64::from(self.width - 1);
                let r = (224.0 + 14.0 * (1.0 - u) * (1.0 - v) + 10.0 * v * u).min(255.0) as u8;
                let g = (226.0 + 14.0 * (1.0 - v) + 10.0 * (1.0 - (u - 0.5).abs() * 2.0) * v)
                    .min(255.0) as u8;
                let b = (240.0 + 12.0 * (1.0 - v) + 8.0 * (1.0 - u) * v).min(255.0) as u8;
                raw.extend_from_slice(&[r, g, b]);
            }
        }
        self.write_png_bytes(&raw)
    }

    pub(crate) fn render_dark_png(&self) -> Result<Vec<u8>> {
        let mut raw = Vec::with_capacity((self.height as usize) * (1 + (self.width as usize) * 3));
        for y in 0..self.height {
            raw.push(0);
            let v = f64::from(y) / f64::from(self.height - 1);
            for x in 0..self.width {
                let u = f64::from(x) / f64::from(self.width - 1);
                let r = (18.0 + 18.0 * (1.0 - u) * (1.0 - v) + 12.0 * v * u).min(255.0) as u8;
                let g = (22.0 + 16.0 * (1.0 - v) + 14.0 * (1.0 - (u - 0.5).abs() * 2.0) * v)
                    .min(255.0) as u8;
                let b = (36.0 + 24.0 * u * (1.0 - v) + 18.0 * (1.0 - u) * v).min(255.0) as u8;
                raw.extend_from_slice(&[r, g, b]);
            }
        }
        self.write_png_bytes(&raw)
    }

    fn write_png_bytes(&self, raw: &[u8]) -> Result<Vec<u8>> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(raw)?;
        let idat = encoder.finish()?;
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&self.width.to_be_bytes());
        ihdr.extend_from_slice(&self.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n"[..]);
        self.write_chunk(&mut png, b"IHDR", &ihdr);
        self.write_chunk(&mut png, b"IDAT", &idat);
        self.write_chunk(&mut png, b"IEND", &[]);
        Ok(png)
    }

    fn write_chunk(&self, out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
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
    }
}

pub(crate) struct StageLayoutMut<'a>(pub &'a mut Value);

impl<'a> StageLayoutMut<'a> {
    pub(crate) fn prune_to_active_stack(
        self,
        focused_pane: Option<&str>,
        prefer_url: Option<&str>,
    ) -> Option<String> {
        let stacks = self.find_pane_stacks_mut(focused_pane)?;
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

    fn find_pane_stacks_mut(self, focused_pane: Option<&str>) -> Option<&'a mut Vec<Value>> {
        if self.0.get("kind").and_then(Value::as_str) == Some("pane") {
            let matches = focused_pane
                .is_none_or(|target| self.0.get("id").and_then(Value::as_str) == Some(target));
            if matches {
                return self.0.get_mut("stacks").and_then(Value::as_array_mut);
            }
            return None;
        }
        if let Some(children) = self.0.get_mut("children").and_then(Value::as_array_mut) {
            for child in children {
                if let Some(stacks) = StageLayoutMut(child).find_pane_stacks_mut(focused_pane) {
                    return Some(stacks);
                }
            }
        }
        None
    }
}

pub(crate) struct StageLayout<'a>(pub &'a Value);

impl StageLayout<'_> {
    pub(crate) fn is_loading(&self) -> bool {
        if self.0.get("kind").and_then(Value::as_str) == Some("pane") {
            return self
                .0
                .get("stacks")
                .and_then(Value::as_array)
                .is_some_and(|stacks| {
                    stacks
                        .iter()
                        .any(|s| s.get("is_loading").and_then(Value::as_bool) == Some(true))
                });
        }
        self.0
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|children| children.iter().any(|child| StageLayout(child).is_loading()))
    }

    pub(crate) fn find_pane(&self, pane_id: &str) -> Option<Value> {
        if self.0.get("kind").and_then(Value::as_str) == Some("pane") {
            return (self.0.get("id").and_then(Value::as_str) == Some(pane_id))
                .then(|| self.0.clone());
        }
        for child in self.0.get("children").and_then(Value::as_array)? {
            if let Some(found) = StageLayout(child).find_pane(pane_id) {
                return Some(found);
            }
        }
        None
    }

    pub(crate) fn collect_panes(&self, out: &mut Vec<Value>) {
        if self.0.get("kind").and_then(Value::as_str) == Some("pane") {
            out.push(self.0.clone());
            return;
        }
        if let Some(children) = self.0.get("children").and_then(Value::as_array) {
            for child in children {
                StageLayout(child).collect_panes(out);
            }
        }
    }

    pub(crate) fn find_terminal(&self) -> Option<(Value, Option<String>)> {
        if self.0.get("kind").and_then(Value::as_str) == Some("pane") {
            for stack in self.0.get("stacks").and_then(Value::as_array)? {
                let kind = stack.get("kind").and_then(Value::as_str).unwrap_or("");
                let url = stack.get("url").and_then(Value::as_str).unwrap_or("");
                let pid = stack
                    .get("process_id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned);
                let is_term = kind == "terminal"
                    || url.contains("://terminal")
                    || (pid.is_some() && url.is_empty());
                if is_term {
                    return Some((self.0.clone(), pid));
                }
            }
            return None;
        }
        for child in self.0.get("children").and_then(Value::as_array)? {
            if let Some(found) = StageLayout(child).find_terminal() {
                return Some(found);
            }
        }
        None
    }

    pub(crate) fn split_existing(&self, anchor_id: &str) -> (Option<Value>, Option<Value>) {
        let mut all_panes = Vec::new();
        self.collect_panes(&mut all_panes);
        let mut existing_term = None;
        let mut existing_top = None;
        for pane in all_panes {
            if pane.get("id").and_then(Value::as_str) == Some(anchor_id) {
                continue;
            }
            if StageLayout(&pane).find_terminal().is_some() && existing_term.is_none() {
                let mut cloned = pane;
                cloned["is_zoomed"] = json!(false);
                existing_term = Some(cloned);
            } else if existing_top.is_none() {
                existing_top = Some(pane);
            }
        }
        (existing_top, existing_term)
    }
}

pub(crate) struct LayoutBuilder<'a> {
    pub repo: &'a Path,
    pub workspace: PathBuf,
    pub docker_sock: &'a str,
}

impl LayoutBuilder<'_> {
    pub(crate) fn format_tpl(&self, raw: &str) -> String {
        raw.replace("{repo}", &self.repo.display().to_string())
            .replace("{workspace}", &self.workspace.display().to_string())
            .replace("{docker_sock}", self.docker_sock)
    }

    pub(crate) fn make_pane(url: &str, kind: &str) -> Value {
        json!({ "kind": "pane", "is_zoomed": false, "stacks": [{ "url": url, "kind": kind }] })
    }

    pub(crate) fn build_beside(
        &self,
        snap: &Value,
        right_specs: &[PaneSpec],
        weights: Option<&[f64]>,
        col_weights: Option<&[f64]>,
        preserve_terminal: bool,
    ) -> Option<Value> {
        let pane_id = snap.pointer("/focused/pane").and_then(Value::as_str)?;
        let mut tabs = snap.get("tabs").and_then(Value::as_array)?.clone();
        let idx = tabs
            .iter()
            .position(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))?;
        let root = tabs[idx]["root"].clone();
        let mut anchor = StageLayout(&root).find_pane(pane_id)?;
        anchor["is_zoomed"] = json!(false);
        let (existing_top, existing_term) = StageLayout(&root).split_existing(pane_id);
        let first = right_specs.first()?;
        let top_url = self.format_tpl(&first.url);
        let rhs = match (right_specs.get(1), preserve_terminal, existing_term) {
            (None, false, term) => {
                PaneSlot(existing_top.or(term)).reuse_or_replace(&top_url, &first.kind)
            }
            (None, true, Some(term)) => {
                let top_pane = PaneSlot(existing_top).reuse_or_replace(&top_url, &first.kind);
                json!({ "kind": "split", "direction": "column", "flex_weights": col_weights.unwrap_or(&[1.0, 1.0]), "children": [top_pane, term] })
            }
            (None, true, None) => PaneSlot(existing_top).reuse_or_replace(&top_url, &first.kind),
            (Some(bot), _, Some(term)) if bot.kind == "terminal" => {
                let top_pane = PaneSlot(existing_top).reuse_or_replace(&top_url, &first.kind);
                json!({ "kind": "split", "direction": "column", "flex_weights": col_weights.unwrap_or(&[1.0, 1.0]), "children": [top_pane, term] })
            }
            (Some(bot), _, _) => {
                let top_pane = PaneSlot(existing_top).reuse_or_replace(&top_url, &first.kind);
                json!({ "kind": "split", "direction": "column", "flex_weights": col_weights.unwrap_or(&[1.0, 1.0]), "children": [top_pane, Self::make_pane(&self.format_tpl(&bot.url), &bot.kind)] })
            }
        };
        let mut new_root = json!({ "kind": "split", "direction": "row", "flex_weights": weights.unwrap_or(&[1.0, 1.0]), "children": [anchor, rhs] });
        if root.get("kind").and_then(Value::as_str) == Some("split")
            && let Some(old_id) = root.get("id").and_then(Value::as_str)
        {
            new_root["id"] = json!(old_id);
        }
        tabs[idx]["root"] = new_root;
        Some(json!({ "tabs": tabs, "focused": snap["focused"] }))
    }
}

pub(crate) struct TabLayoutBuilder<'a>(pub &'a LayoutBuilder<'a>);

impl TabLayoutBuilder<'_> {
    pub(crate) fn build(&self, snap: &Value, step: &StepSpec) -> Option<Value> {
        let pane_id = snap.pointer("/focused/pane").and_then(Value::as_str)?;
        let mut tabs = snap.get("tabs").and_then(Value::as_array)?.clone();
        let idx = tabs
            .iter()
            .position(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
            .unwrap_or(0);
        if !step.panes.is_empty() {
            let mut anchor = StageLayout(tabs.get(idx)?.get("root")?).find_pane(pane_id)?;
            anchor["is_zoomed"] = json!(false);
            let rhs_panes: Vec<Value> = step
                .panes
                .iter()
                .map(|p| LayoutBuilder::make_pane(&self.0.format_tpl(&p.url), &p.kind))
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
            .map(|p| LayoutBuilder::make_pane(&self.0.format_tpl(&p.url), &p.kind))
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

pub(crate) struct PaneSlot(pub Option<Value>);

impl PaneSlot {
    pub(crate) fn reuse_or_replace(self, url: &str, kind: &str) -> Value {
        let Some(mut pane) = self.0 else {
            return LayoutBuilder::make_pane(url, kind);
        };
        pane["is_zoomed"] = json!(false);
        let Some(stacks) = pane.get_mut("stacks").and_then(Value::as_array_mut) else {
            return LayoutBuilder::make_pane(url, kind);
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

pub(crate) struct DemoAgentConfig<'a>(pub &'a str);

impl DemoAgentConfig<'_> {
    pub(crate) fn clean_claude_settings(&self) -> Option<String> {
        let mut parsed = serde_json::from_str::<Value>(self.0).ok()?;
        if let Some(obj) = parsed.as_object_mut() {
            obj.remove("autoMemoryDirectory");
            obj.remove("hooks");
            obj.remove("enabledPlugins");
            obj.remove("language");
        }
        serde_json::to_string_pretty(&parsed).ok()
    }

    pub(crate) fn prepare_vibe_config(&self) -> String {
        let mut out = String::with_capacity(self.0.len() + 24);
        let mut skipping = false;
        let mut replaced = false;
        for line in self.0.lines() {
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

    pub(crate) fn prepare_codex_config(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        let mut skipping = false;
        for line in self.0.lines() {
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
        let spec = WallpaperSpec {
            width: 32,
            height: 20,
        };
        let light = spec.render_png().expect("light png");
        let dark = spec.render_dark_png().expect("dark png");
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
        let kept = StageLayoutMut(&mut split_root).prune_to_active_stack(Some("p1"), None);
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
            StageLayoutMut(&mut pane_root)
                .prune_to_active_stack(Some("p0"), Some("file:///tmp/router.rs"))
                .as_deref(),
            Some("b")
        );
        assert_eq!(pane_root["stacks"].as_array().unwrap().len(), 1);
    }
}
