use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde_json::{Value, json};

use crate::Result;

use super::spec::{PaneSpec, ScenarioCatalog, StepSpec};

pub(crate) fn resolve_path(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

pub(crate) fn format_tpl(raw: &str, repo: &Path, docker_sock: &str) -> String {
    raw.replace("{repo}", &repo.display().to_string())
        .replace("{docker_sock}", docker_sock)
}

pub(crate) fn build_env(
    data_dir: &Path,
    profile: &str,
    wallpaper: &Path,
) -> BTreeMap<String, String> {
    let mut env_map = BTreeMap::new();
    env_map.insert("VMUX_DATA_DIR".into(), data_dir.display().to_string());
    env_map.insert("VMUX_PROFILE".into(), profile.to_owned());
    env_map.insert("VMUX_TEST".into(), "1".into());
    env_map.insert("VMUX_BACKGROUND".into(), "1".into());
    env_map.insert(
        "VMUX_BACKGROUND_WALLPAPER".into(),
        wallpaper.display().to_string(),
    );
    env_map.insert("GEMINI_CLI_TRUST_WORKSPACE".into(), "true".into());
    env_map
}

pub(crate) fn build_settings_ron(catalog: &ScenarioCatalog) -> String {
    let mut acp_lines = Vec::new();
    for agent in &catalog.agents {
        let args_ron: Vec<String> = agent
            .args
            .iter()
            .map(|arg| serde_json::to_string(arg).unwrap_or_else(|_| "\"\"".into()))
            .collect();
        acp_lines.push(format!(
            "            (id: \"{}\", name: \"{}\", command: \"{}\", args: [{}]),",
            agent.id,
            agent.label,
            agent.command,
            args_ron.join(", ")
        ));
    }
    format!(
        "(\n    appearance: (\n        mode: {},\n        preset: {},\n        locale: \"{}\",\n    ),\n    agent: (\n        acp: [\n{}\n        ],\n    ),\n)\n",
        catalog.defaults.appearance_mode,
        catalog.defaults.appearance_preset,
        catalog.defaults.locale,
        acp_lines.join("\n")
    )
}

pub(crate) fn build_frosted_wallpaper_png() -> Result<Vec<u8>> {
    let width: u32 = 1600;
    let height: u32 = 1000;
    let mut raw = Vec::with_capacity((height as usize) * (1 + (width as usize) * 3));
    for y in 0..height {
        raw.push(0);
        let v = f64::from(y) / f64::from(height - 1);
        for x in 0..width {
            let u = f64::from(x) / f64::from(width - 1);
            let r = (222.0 + 24.0 * (1.0 - u) * (1.0 - v) + 12.0 * v * u).min(255.0) as u8;
            let g = (218.0 + 20.0 * (1.0 - v) + 16.0 * (1.0 - (u - 0.5).abs() * 2.0) * v).min(255.0)
                as u8;
            let b = (232.0 + 18.0 * u * (1.0 - v) + 14.0 * (1.0 - u) * v).min(255.0) as u8;
            raw.extend_from_slice(&[r, g, b]);
        }
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw)?;
    let idat = encoder.finish()?;

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);

    let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n"[..]);
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &idat);
    write_png_chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

fn write_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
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

pub(crate) fn is_loading(node: &Value) -> bool {
    if node.get("kind").and_then(Value::as_str) == Some("pane") {
        return node
            .get("stacks")
            .and_then(Value::as_array)
            .is_some_and(|stacks| {
                stacks
                    .iter()
                    .any(|stack| stack.get("is_loading").and_then(Value::as_bool) == Some(true))
            });
    }
    node.get("children")
        .and_then(Value::as_array)
        .is_some_and(|children| children.iter().any(is_loading))
}

pub(crate) fn find_pane(node: &Value, pane_id: &str) -> Option<Value> {
    if node.get("kind").and_then(Value::as_str) == Some("pane") {
        return (node.get("id").and_then(Value::as_str) == Some(pane_id)).then(|| node.clone());
    }
    for child in node.get("children").and_then(Value::as_array)? {
        if let Some(found) = find_pane(child, pane_id) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn collect_panes(node: &Value, out: &mut Vec<Value>) {
    if node.get("kind").and_then(Value::as_str) == Some("pane") {
        out.push(node.clone());
        return;
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            collect_panes(child, out);
        }
    }
}

pub(crate) fn find_terminal(node: &Value) -> Option<(Value, Option<String>)> {
    if node.get("kind").and_then(Value::as_str) == Some("pane") {
        for stack in node.get("stacks").and_then(Value::as_array)? {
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
                return Some((node.clone(), pid));
            }
        }
        return None;
    }
    for child in node.get("children").and_then(Value::as_array)? {
        if let Some(found) = find_terminal(child) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn make_pane(url: &str, kind: &str) -> Value {
    json!({
        "kind": "pane",
        "is_zoomed": false,
        "stacks": [{ "url": url, "kind": kind }]
    })
}

fn make_col_split(children: Vec<Value>, weights: Vec<f64>) -> Value {
    json!({
        "kind": "split",
        "direction": "column",
        "flex_weights": weights,
        "children": children
    })
}

pub(crate) fn build_add_tab_payload(
    snap: &Value,
    step: &StepSpec,
    repo: &Path,
    docker_sock: &str,
) -> Option<Value> {
    let pane_id = snap.pointer("/focused/pane").and_then(Value::as_str)?;
    let mut tabs = snap.get("tabs").and_then(Value::as_array)?.clone();
    let idx = tabs
        .iter()
        .position(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
        .unwrap_or(0);
    let mut anchor = find_pane(tabs.get(idx)?.get("root")?, pane_id)?;
    anchor["is_zoomed"] = json!(false);
    let rhs_panes: Vec<Value> = step
        .panes
        .iter()
        .map(|pane| make_pane(&format_tpl(&pane.url, repo, docker_sock), &pane.kind))
        .collect();
    let rhs = if rhs_panes.len() == 1 {
        rhs_panes[0].clone()
    } else {
        let len = rhs_panes.len();
        make_col_split(rhs_panes, vec![1.0; len])
    };
    let row_weights = if step.weights.is_empty() {
        vec![1.15, 0.85]
    } else {
        step.weights.clone()
    };
    let mut split_root = json!({
        "kind": "split",
        "direction": "row",
        "flex_weights": row_weights,
        "children": [anchor, rhs]
    });
    if let Some(old_id) = tabs[idx].pointer("/root/id").and_then(Value::as_str)
        && tabs[idx].pointer("/root/kind").and_then(Value::as_str) == Some("split")
    {
        split_root["id"] = json!(old_id);
    }
    tabs[idx]["root"] = split_root;
    let tab_children: Vec<Value> = step
        .tab_panes
        .iter()
        .map(|pane| make_pane(&format_tpl(&pane.url, repo, docker_sock), &pane.kind))
        .collect();
    let tab_weights = vec![1.0; tab_children.len()];
    tabs.push(json!({
        "name": step.tab_name.clone().unwrap_or_else(|| "Workspace".into()),
        "is_active": false,
        "root": {
            "kind": "split",
            "direction": "row",
            "flex_weights": tab_weights,
            "children": tab_children
        }
    }));
    Some(json!({ "tabs": tabs, "focused": snap["focused"] }))
}

pub(crate) fn build_beside_payload(
    snap: &Value,
    right_specs: &[PaneSpec],
    weights: Option<&[f64]>,
    col_weights: Option<&[f64]>,
    preserve_terminal: bool,
    repo: &Path,
    docker_sock: &str,
) -> Option<Value> {
    let pane_id = snap.pointer("/focused/pane").and_then(Value::as_str)?;
    let mut tabs = snap.get("tabs").and_then(Value::as_array)?.clone();
    let idx = tabs
        .iter()
        .position(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))?;
    let root = tabs[idx]["root"].clone();
    let mut anchor = find_pane(&root, pane_id)?;
    anchor["is_zoomed"] = json!(false);

    let (existing_top, existing_term) = split_existing_panes(&root, pane_id);
    let top_url = format_tpl(&right_specs[0].url, repo, docker_sock);
    let mut top_pane = make_pane(&top_url, &right_specs[0].kind);
    if let Some(old_id) = existing_top
        .as_ref()
        .and_then(|pane| pane.get("id"))
        .and_then(Value::as_str)
    {
        top_pane["id"] = json!(old_id);
    }

    let rhs = if right_specs.len() == 1 {
        if preserve_terminal && let Some(term) = existing_term {
            make_col_split(
                vec![top_pane, term],
                col_weights.unwrap_or(&[1.15, 0.85]).to_vec(),
            )
        } else {
            top_pane
        }
    } else {
        let bot_spec = &right_specs[1];
        let bot_pane = if bot_spec.kind == "terminal"
            && let Some(term) = existing_term
        {
            term
        } else {
            make_pane(
                &format_tpl(&bot_spec.url, repo, docker_sock),
                &bot_spec.kind,
            )
        };
        make_col_split(
            vec![top_pane, bot_pane],
            col_weights.unwrap_or(&[1.05, 0.95]).to_vec(),
        )
    };

    let mut new_root = json!({
        "kind": "split",
        "direction": "row",
        "flex_weights": weights.unwrap_or(&[0.95, 1.35]),
        "children": [anchor, rhs]
    });
    if root.get("kind").and_then(Value::as_str) == Some("split")
        && let Some(old_id) = root.get("id").and_then(Value::as_str)
    {
        new_root["id"] = json!(old_id);
    }
    tabs[idx]["root"] = new_root;
    Some(json!({ "tabs": tabs, "focused": snap["focused"] }))
}

fn split_existing_panes(root: &Value, anchor_id: &str) -> (Option<Value>, Option<Value>) {
    let mut all_panes = Vec::new();
    collect_panes(root, &mut all_panes);
    let mut existing_term = None;
    let mut existing_top = None;
    for pane in all_panes {
        if pane.get("id").and_then(Value::as_str) == Some(anchor_id) {
            continue;
        }
        if find_terminal(&pane).is_some() && existing_term.is_none() {
            let mut cloned = pane;
            cloned["is_zoomed"] = json!(false);
            existing_term = Some(cloned);
        } else if existing_top.is_none() {
            existing_top = Some(pane);
        }
    }
    (existing_top, existing_term)
}
