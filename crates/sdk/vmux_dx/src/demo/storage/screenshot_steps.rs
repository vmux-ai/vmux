use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::publish::DemoEnvConfig;
use super::runner::ConfigSeeder;
use super::seed::{DataDirSeeder, WorkspaceSeeder};
use crate::Result;
use crate::demo::run::batch::SplitLayoutStager;
use crate::demo::run::browser_actions::DemoBrowserActions;
use crate::demo::run::qa::{DemoExpectVerifier, PngDiffReport};
use crate::demo::run::quality::{PngSurface, SegmentKind};
use crate::demo::run::session::{
    CheckedDemoToolCall, DemoPageActions, DemoSession, DemoSettleWait, SinglePaneNav,
};
use crate::demo::run::spec::{ScenarioCatalog, ScreenshotSpec, StepSpec};
use crate::demo::run::stage::ResolvedDemoPath;
use crate::demo::run::steps::DemoTerminalRunner;

pub(super) struct ScreenshotDataDir<'a> {
    pub(super) data_dir: &'a Path,
    pub(super) shot: &'a ScreenshotSpec,
    pub(super) catalog: &'a ScenarioCatalog,
    pub(super) env_config: &'a DemoEnvConfig,
}

impl TryFrom<ScreenshotDataDir<'_>> for PathBuf {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        ScreenshotDataDir {
            data_dir,
            shot,
            catalog,
            env_config,
        }: ScreenshotDataDir<'_>,
    ) -> Result<Self> {
        let _ = fs::remove_dir_all(data_dir);
        fs::create_dir_all(data_dir)?;
        <()>::try_from(ConfigSeeder {
            data_dir,
            catalog,
            demo: None,
            env_config,
        })?;
        if shot.seed_extensions {
            <()>::try_from(DataDirSeeder::Extensions(
                data_dir,
                &catalog.defaults.profile,
            ))?;
        }
        if shot.seed_vault {
            <()>::try_from(DataDirSeeder::Vault(data_dir))?;
        }
        if !shot.seed_notes.is_empty() {
            let kdir = data_dir.join("test/config/knowledge/projects");
            fs::create_dir_all(&kdir)?;
            for note in &shot.seed_notes {
                vmux_path::AtomicPublication::from((
                    (kdir.join(&note.filename)).as_ref(),
                    note.content.as_bytes(),
                    0o644,
                ))
                .result?;
            }
        }
        if let Some(mcp_ron) = shot.mcp_ron.as_deref() {
            let cfg_dir = data_dir.join("test/config");
            fs::create_dir_all(&cfg_dir)?;
            vmux_path::AtomicPublication::from((
                (cfg_dir.join("mcp.ron")).as_ref(),
                mcp_ron.as_bytes(),
                0o644,
            ))
            .result?;
        }
        let workspace_dir = data_dir.join("projects/pulse-api");
        if shot.seed_git_repo || !shot.seed_tasks.is_empty() {
            fs::create_dir_all(&workspace_dir)?;
            if shot.seed_git_repo {
                <()>::try_from(WorkspaceSeeder::GitWorkspace(&workspace_dir))?;
            }
            if !shot.seed_tasks.is_empty() {
                let tasks_dir = workspace_dir.join(".vmux/tasks");
                fs::create_dir_all(&tasks_dir)?;
                for task in &shot.seed_tasks {
                    vmux_path::AtomicPublication::from((
                        (tasks_dir.join(&task.filename)).as_ref(),
                        task.content.as_bytes(),
                        0o644,
                    ))
                    .result?;
                }
            }
        }
        Ok(workspace_dir)
    }
}

pub(super) enum ScreenshotFrameSink<'a> {
    CommandBar {
        session: &'a mut DemoSession,
        mode: &'a str,
    },
    SaveFrame {
        root: &'a Path,
        session: &'a mut DemoSession,
        output: &'a str,
        label: &'a str,
        max_visual_diff: Option<f32>,
    },
}

impl TryFrom<ScreenshotFrameSink<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(sink: ScreenshotFrameSink<'_>) -> Result<Self> {
        match sink {
            ScreenshotFrameSink::CommandBar { session, mode } => {
                if mode == "edit" {
                    String::try_from(CheckedDemoToolCall(
                        session,
                        "command_bar_edit_page",
                        json!({}),
                    ))?;
                } else {
                    let normalized = match mode {
                        "commands" | "path" => mode,
                        _ => "default",
                    };
                    String::try_from(CheckedDemoToolCall(
                        session,
                        "open_command_bar",
                        json!({ "mode": normalized }),
                    ))?;
                }
                thread::sleep(Duration::from_millis(600));
                Ok(())
            }
            ScreenshotFrameSink::SaveFrame {
                root,
                session,
                output,
                label,
                max_visual_diff,
            } => {
                let (bytes, surface) = <(Vec<u8>, PngSurface)>::try_from(DemoPageActions {
                    session,
                    region: (0.22, 0.14, 0.98, 0.94),
                    timeout_sec: 10.0,
                })?;
                Self::try_from(&surface).map_err(|e| format!("[{label}] {e}"))?;
                let out_path = PathBuf::from(ResolvedDemoPath(root, Path::new(output)));
                if let Ok(existing_bytes) = Vec::<u8>::try_from(vmux_path::BoundedRegular(
                    out_path.as_ref(),
                    32 * 1024 * 1024,
                )) {
                    Self::try_from(PngDiffReport {
                        existing_bytes: &existing_bytes,
                        candidate: &surface,
                        max_diff_ratio: max_visual_diff,
                        label,
                    })?;
                }
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                vmux_path::AtomicPublication::from((out_path.as_ref(), bytes.as_ref(), 0o644))
                    .result?;
                println!("  -> {} ({} KB)", out_path.display(), bytes.len() / 1024);
                Ok(())
            }
        }
    }
}

pub(super) struct ScreenshotStepRunner<'a> {
    pub(super) root: &'a Path,
    pub(super) slug: &'a str,
    pub(super) session: &'a mut DemoSession,
    pub(super) raw_step: &'a StepSpec,
    pub(super) resolve: &'a dyn Fn(&str) -> String,
}

impl TryFrom<ScreenshotStepRunner<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        ScreenshotStepRunner {
            root,
            slug,
            session,
            raw_step,
            resolve,
        }: ScreenshotStepRunner<'_>,
    ) -> Result<Self> {
        let mut step = raw_step.clone();
        if let Some(value) = step.value.as_deref() {
            step.value = Some(resolve(value));
        }
        if let Some(step_url) = step.url.as_deref() {
            step.url = Some(resolve(step_url));
        }
        let hold = if step.hold_sec.is_finite() && step.hold_sec > 0.0 {
            Duration::try_from_secs_f64(step.hold_sec.min(60.0))
                .unwrap_or(Duration::from_millis(600))
        } else {
            Duration::from_millis(600)
        };
        match step.action.as_str() {
            "verify_state" => {
                let _ = Option::<Value>::from(DemoSettleWait(session, 10.0));
                thread::sleep(hold);
            }
            "navigate" => {
                let url = step.url.as_deref().ok_or("navigate step requires url")?;
                Self::try_from(SinglePaneNav { session, url })?;
                let _ = Option::<Value>::from(DemoSettleWait(session, 12.0));
                if let Some(cmd) = step.terminal_command.as_deref() {
                    let resolved_cmd = resolve(cmd);
                    Self::try_from(DemoTerminalRunner {
                        session,
                        command: &resolved_cmd,
                    })?;
                }
                thread::sleep(hold);
            }
            "split_beside" => {
                let url = step
                    .url
                    .as_deref()
                    .ok_or("split_beside step requires url")?;
                let kind = step.kind.as_deref().unwrap_or("editor");
                let _ = bool::from(SplitLayoutStager {
                    session,
                    url,
                    kind,
                    direction: step.direction.as_deref(),
                    weights: &step.weights,
                });
                let _ = Option::<Value>::from(DemoSettleWait(session, 10.0));
                if let Some(cmd) = step.terminal_command.as_deref() {
                    let resolved_cmd = resolve(cmd);
                    Self::try_from(DemoTerminalRunner {
                        session,
                        command: &resolved_cmd,
                    })?;
                }
                thread::sleep(hold);
            }
            _ => {
                SegmentKind::try_from((
                    DemoBrowserActions {
                        session,
                        step: &step,
                    },
                    hold,
                ))?;
            }
        }
        let step_label = step
            .capture_slug
            .as_deref()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{slug}:{}", step.action));
        if let Some(expect) = &step.expect {
            Self::try_from(DemoExpectVerifier {
                session,
                expect,
                label: &step_label,
            })?;
        }
        if let Some(output) = step.capture_output.as_deref() {
            let limit = step.expect.as_ref().and_then(|e| e.max_visual_diff);
            Self::try_from(ScreenshotFrameSink::SaveFrame {
                root,
                session,
                output,
                label: &step_label,
                max_visual_diff: limit,
            })?;
        }
        Ok(())
    }
}

pub(super) struct ScreenshotLogAudit {
    pub(super) data_dir: PathBuf,
    pub(super) profile: String,
}

impl From<&ScreenshotLogAudit> for String {
    fn from(audit: &ScreenshotLogAudit) -> Self {
        let mut combined = Self::new();
        for dir in [
            audit.data_dir.join("logs"),
            audit.data_dir.join("test/logs"),
            audit.data_dir.join("profiles").join(&audit.profile),
            audit.data_dir.join("test/profiles").join(&audit.profile),
        ] {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("log") {
                        continue;
                    }
                    if let Ok(content) =
                        String::try_from(vmux_path::BoundedRegular(path.as_ref(), 4 * 1024 * 1024))
                    {
                        combined.push_str(&content);
                        combined.push('\n');
                    }
                }
            }
        }
        combined
    }
}
