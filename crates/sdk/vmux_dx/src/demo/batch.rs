use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::Result;
use crate::driver::demo::mcp::DemoMcp;

use super::session::DemoSession;
use super::spec::{BookmarkSeed, ScenarioCatalog, ScreenshotSpec};
use super::stage::StageLayout;
use super::steps::DemoTerminalRunner;

#[derive(Clone, Debug)]
pub(crate) struct ScreenshotBatch {
    pub id: String,
    pub exclusive: bool,
    pub shots: Vec<ScreenshotSpec>,
}

type BatchGroupKey = (
    Option<String>,
    Option<String>,
    bool,
    bool,
    bool,
    bool,
    bool,
    Option<String>,
    Vec<(String, String)>,
    Vec<(String, String)>,
);

impl ScreenshotBatch {
    pub(crate) fn group_all(shots: &[ScreenshotSpec]) -> Vec<Self> {
        let mut index_by_key: BTreeMap<BatchGroupKey, usize> = BTreeMap::new();
        let mut batches: Vec<Self> = Vec::new();
        for shot in shots {
            let exclusive = shot._kind == "simulator";
            let isolated = !shot.pre_urls.is_empty()
                || !shot.bookmarks.is_empty()
                || !shot.bookmark_folders.is_empty();
            let is_dark = shot
                .settings
                .iter()
                .any(|(key, value)| key == "appearance.mode" && value == "dark");
            let seed_notes = shot
                .seed_notes
                .iter()
                .map(|note| (note.filename.clone(), note.content.clone()))
                .collect();
            let seed_tasks = shot
                .seed_tasks
                .iter()
                .map(|task| (task.filename.clone(), task.content.clone()))
                .collect();
            let key: BatchGroupKey = (
                exclusive.then(|| shot.slug.clone()),
                (!exclusive && isolated).then(|| shot.slug.clone()),
                is_dark,
                shot.seed_git_repo,
                shot.seed_extensions,
                shot.seed_vault,
                shot.mock_http,
                shot.mcp_ron.clone(),
                seed_notes,
                seed_tasks,
            );
            if let Some(&idx) = index_by_key.get(&key) {
                batches[idx].shots.push(shot.clone());
            } else {
                let idx = batches.len();
                batches.push(Self {
                    id: shot.slug.clone(),
                    exclusive,
                    shots: vec![shot.clone()],
                });
                index_by_key.insert(key, idx);
            }
        }
        batches
    }
}

pub(crate) struct ScreenshotValidator<'a>(pub &'a ScreenshotSpec);

impl<'a> ScreenshotValidator<'a> {
    pub(crate) fn validate(self, seen_shots: &mut BTreeSet<&'a str>, errors: &mut Vec<String>) {
        let shot = self.0;
        if shot.slug.trim().is_empty() || !seen_shots.insert(shot.slug.as_str()) {
            errors.push(format!("screenshot '{}' is empty or duplicate", shot.slug));
        }
        if !shot.wait_sec.is_finite() || shot.wait_sec <= 0.0 || shot.wait_sec > 3600.0 {
            errors.push(format!(
                "screenshot '{}' requires positive wait_sec",
                shot.slug
            ));
        }
        for step in &shot.steps {
            if !matches!(
                step.action.as_str(),
                "browser_fill"
                    | "browser_click"
                    | "browser_scroll"
                    | "browser_key"
                    | "verify_state"
                    | "navigate"
                    | "split_beside"
            ) {
                errors.push(format!(
                    "screenshot '{}' uses unsupported step action '{}'",
                    shot.slug, step.action
                ));
            }
            if let Some(output) = step.capture_output.as_deref()
                && output.trim().is_empty()
            {
                errors.push(format!(
                    "screenshot '{}' has empty step capture_output",
                    shot.slug
                ));
            }
        }
    }
}

pub(crate) struct DemoSessionConnector<'a>(pub &'a ScenarioCatalog);

impl DemoSessionConnector<'_> {
    pub(crate) fn connect_until_ready(
        self,
        cli_bin: &Path,
        env_map: &BTreeMap<String, String>,
        max_attempts: u32,
    ) -> Result<DemoSession> {
        let mut last_error = String::from("desktop MCP did not respond before timeout");
        for _ in 0..max_attempts.max(1) {
            match DemoMcp::connect(cli_bin, &self.0.defaults.profile, env_map) {
                Ok(wire) => {
                    let mut session = DemoSession::new(wire);
                    if let Some(snap) = session.wait_settled(4.0)
                        && snap
                            .pointer("/focused/stack")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.is_empty())
                    {
                        thread::sleep(Duration::from_millis(900));
                        return Ok(session);
                    }
                    last_error = "connected to MCP but layout did not settle yet".into();
                }
                Err(error) => {
                    last_error = error.to_string();
                }
            }
            thread::sleep(Duration::from_millis(250));
        }
        Err(last_error.into())
    }
}

pub(super) struct SplitLayoutStager<'a>(pub &'a mut DemoSession);

impl SplitLayoutStager<'_> {
    pub(super) fn split_beside(
        mut self,
        url: &str,
        kind: &str,
        direction: Option<&str>,
        weights: &[f64],
    ) {
        let Ok((false, txt)) = self.0.call("read_layout", json!({})) else {
            return;
        };
        let Ok(snap) = serde_json::from_str::<Value>(&txt) else {
            return;
        };
        let Some(pane_id) = snap.pointer("/focused/pane").and_then(Value::as_str) else {
            return;
        };
        let Some(mut tabs) = snap.get("tabs").and_then(Value::as_array).cloned() else {
            return;
        };
        let idx = tabs
            .iter()
            .position(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
            .unwrap_or(0);
        let Some(mut anchor) = tabs
            .get(idx)
            .and_then(|tab| tab.get("root"))
            .and_then(|root| StageLayout(root).find_pane(pane_id))
        else {
            return;
        };
        anchor["is_zoomed"] = json!(false);
        let rhs =
            json!({ "kind": "pane", "is_zoomed": false, "stacks": [{ "url": url, "kind": kind }] });
        let split_dir = if direction == Some("column") {
            "column"
        } else {
            "row"
        };
        let flex_weights = if weights.len() == 2 {
            vec![weights[0], weights[1]]
        } else {
            vec![1.0, 1.0]
        };
        tabs[idx]["root"] = json!({ "kind": "split", "direction": split_dir, "flex_weights": flex_weights, "children": [anchor, rhs] });
        let _ = self.0.call(
            "update_layout",
            json!({ "tabs": tabs, "focused": snap["focused"] }),
        );
        if kind == "editor" {
            self.nudge_editor(idx);
        }
    }

    fn nudge_editor(&mut self, idx: usize) {
        thread::sleep(Duration::from_millis(800));
        if let Ok((false, next_txt)) = self.0.call("read_layout", json!({}))
            && let Ok(mut next_snap) = serde_json::from_str::<Value>(&next_txt)
            && let Some(next_tabs) = next_snap.get_mut("tabs").and_then(Value::as_array_mut)
            && let Some(tab) = next_tabs.get_mut(idx)
            && let Some(root) = tab.get_mut("root")
        {
            root["flex_weights"] = json!([0.96, 1.04]);
            let _ = self.0.call(
                "update_layout",
                json!({ "tabs": next_tabs, "focused": next_snap["focused"] }),
            );
        }
    }
}

pub(super) struct TerminalLineRunner<'a, 'b>(pub &'a mut DemoTerminalRunner<'b>);

impl TerminalLineRunner<'_, '_> {
    pub(super) fn send(&mut self, pid: Option<&str>, text: &str) -> Result<(bool, String)> {
        let args = match pid {
            Some(id) => json!({ "terminal": id, "text": text, "enter": true }),
            None => json!({ "text": text, "enter": true }),
        };
        self.0.session.call("terminal_send", args)
    }

    pub(super) fn run_lines(
        &mut self,
        pid: Option<&str>,
        command: &str,
        mut baseline_lines: usize,
    ) -> Result<()> {
        let lines: Vec<&str> = command
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        for (idx, line) in lines.iter().enumerate() {
            let (serr, stxt) = self.send(pid, line)?;
            if serr {
                return Err(format!("terminal_send failed: {stxt}").into());
            }
            if let Some(id) = pid {
                self.0.wait_for_output(id, baseline_lines);
                if idx + 1 < lines.len() {
                    baseline_lines = self.0.wait_for_prompt(Some(id));
                }
            } else if idx + 1 < lines.len() {
                thread::sleep(Duration::from_millis(2500));
            }
        }
        Ok(())
    }
}

pub(crate) struct ScreenshotBookmarkSeeder<'a>(pub &'a mut DemoSession);

impl ScreenshotBookmarkSeeder<'_> {
    pub(crate) fn seed(self, folders: &[String], items: &[BookmarkSeed]) {
        let mut folder_ids = BTreeMap::<String, String>::new();
        let mut ordered_ids = Vec::new();
        for spec in folders {
            if !spec.contains('/') {
                let _ = self
                    .0
                    .call("bookmark_folder_create", json!({ "name": spec }));
            }
        }
        if !folders.is_empty() {
            for pass in 0..2 {
                thread::sleep(Duration::from_millis(350));
                folder_ids.clear();
                ordered_ids.clear();
                if let Ok((false, txt)) = self.0.call("bookmark_list", json!({}))
                    && let Ok(val) = serde_json::from_str::<Value>(&txt)
                    && let Some(roots) = val.get("roots").and_then(Value::as_array)
                {
                    let mut stack: Vec<(String, &Value)> =
                        roots.iter().rev().map(|n| (String::new(), n)).collect();
                    while let Some((prefix, node)) = stack.pop() {
                        if node.get("kind").and_then(Value::as_str) != Some("folder") {
                            continue;
                        }
                        let (Some(name), Some(uuid)) = (
                            node.get("name").and_then(Value::as_str),
                            node.get("uuid").and_then(Value::as_str),
                        ) else {
                            continue;
                        };
                        let path = if prefix.is_empty() {
                            name.to_owned()
                        } else {
                            format!("{prefix}/{name}")
                        };
                        folder_ids.insert(path.clone(), uuid.to_owned());
                        ordered_ids.push(uuid.to_owned());
                        if let Some(children) = node.get("children").and_then(Value::as_array) {
                            for child in children.iter().rev() {
                                stack.push((path.clone(), child));
                            }
                        }
                    }
                }
                if pass == 0 {
                    let mut created_nested = false;
                    for spec in folders {
                        if let Some((parent_path, child_name)) = spec.rsplit_once('/')
                            && let Some(parent_uuid) = folder_ids.get(parent_path).cloned()
                        {
                            let _ = self.0.call(
                                "bookmark_folder_create",
                                json!({ "name": child_name, "parent": parent_uuid }),
                            );
                            created_nested = true;
                        }
                    }
                    if !created_nested {
                        break;
                    }
                }
            }
        }
        let mut fallback_idx = 0usize;
        for bm in items {
            if bm.pinned {
                let _ = self
                    .0
                    .call("bookmark_pin", json!({ "url": bm.url, "title": bm.title }));
            } else {
                let mut args = json!({ "url": bm.url, "title": bm.title });
                let target_folder = bm
                    .folder
                    .as_deref()
                    .and_then(|name| folder_ids.get(name))
                    .or_else(|| {
                        if ordered_ids.is_empty() {
                            None
                        } else {
                            let id = &ordered_ids[fallback_idx % ordered_ids.len()];
                            fallback_idx += 1;
                            Some(id)
                        }
                    });
                if let Some(fid) = target_folder {
                    args["folder"] = json!(fid);
                }
                let _ = self.0.call("bookmark_add", args);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_shot(slug: &str, kind: &str) -> ScreenshotSpec {
        ScreenshotSpec {
            slug: slug.into(),
            space_name: None,
            url: format!("vmux://{slug}/"),
            _kind: kind.into(),
            output: format!("website/public/screenshots/{slug}.png"),
            wait_sec: 2.0,
            pre_urls: Vec::new(),
            bookmark_folders: Vec::new(),
            bookmarks: Vec::new(),
            seed_notes: Vec::new(),
            seed_tasks: Vec::new(),
            seed_git_repo: false,
            terminal_command: None,
            command_bar_mode: None,
            settings: Vec::new(),
            split_url: None,
            split_kind: None,
            mcp_ron: None,
            seed_extensions: false,
            seed_vault: false,
            mock_http: false,
            steps: Vec::new(),
            expect: None,
        }
    }

    #[test]
    fn groups_compatible_light_shots_and_isolates_incompatible_envs() {
        let mut dark = sample_shot("dark-theme", "settings");
        dark.settings = vec![("appearance.mode".into(), "dark".into())];
        let mut git_a = sample_shot("git-a", "git");
        git_a.seed_git_repo = true;
        let mut git_b = sample_shot("git-b", "editor");
        git_b.seed_git_repo = true;
        let sim = sample_shot("sim-a", "simulator");
        let mut history = sample_shot("history", "history");
        history.pre_urls = vec!["https://example.com".into()];
        let shots = vec![
            sample_shot("start", "start"),
            dark,
            sample_shot("shortcuts", "shortcuts"),
            git_a,
            sim,
            git_b,
            history,
        ];

        let batches = ScreenshotBatch::group_all(&shots);
        let grouped: Vec<(bool, Vec<&str>)> = batches
            .iter()
            .map(|batch| {
                (
                    batch.exclusive,
                    batch.shots.iter().map(|s| s.slug.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            grouped,
            vec![
                (false, vec!["start", "shortcuts"]),
                (false, vec!["dark-theme"]),
                (false, vec!["git-a", "git-b"]),
                (true, vec!["sim-a"]),
                (false, vec!["history"]),
            ]
        );
    }
}
