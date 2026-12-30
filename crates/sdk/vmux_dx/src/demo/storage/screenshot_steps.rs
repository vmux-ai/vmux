use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::json;

use super::publish::DemoEnvConfig;
use super::runner::ConfigSeeder;
use super::seed::{DataDirSeeder, WorkspaceSeeder};
use crate::Result;
use crate::demo::run::batch::SplitLayoutStager;
use crate::demo::run::browser_actions::DemoBrowserActions;
use crate::demo::run::qa::{DemoExpectVerifier, LogAudit, PngDiffReport};
use crate::demo::run::quality::SegmentKind;
use crate::demo::run::session::{DemoPageActions, DemoSession, SinglePaneNav};
use crate::demo::run::spec::{ScenarioCatalog, ScreenshotSpec, StepSpec};
use crate::demo::run::stage::ResolvedDemoPath;
use crate::demo::run::steps::DemoTerminalRunner;

pub(super) struct ScreenshotDataDir(pub(super) PathBuf);

impl ScreenshotDataDir {
    pub(super) fn stage(
        &self,
        shot: &ScreenshotSpec,
        catalog: &ScenarioCatalog,
        env_config: &DemoEnvConfig,
    ) -> Result<PathBuf> {
        let _ = fs::remove_dir_all(&self.0);
        fs::create_dir_all(&self.0)?;
        ConfigSeeder(self.0.clone()).seed(catalog, None, env_config)?;
        let seeder = DataDirSeeder(self.0.clone());
        if shot.seed_extensions {
            seeder.seed_extensions(&catalog.defaults.profile)?;
        }
        if shot.seed_vault {
            seeder.seed_vault()?;
        }
        if !shot.seed_notes.is_empty() {
            let kdir = self.0.join("test/config/knowledge/projects");
            fs::create_dir_all(&kdir)?;
            for note in &shot.seed_notes {
                vmux_path::AtomicFile::write_with_mode(
                    kdir.join(&note.filename),
                    note.content.as_bytes(),
                    0o644,
                )?;
            }
        }
        if let Some(mcp_ron) = shot.mcp_ron.as_deref() {
            let cfg_dir = self.0.join("test/config");
            fs::create_dir_all(&cfg_dir)?;
            vmux_path::AtomicFile::write_with_mode(
                cfg_dir.join("mcp.ron"),
                mcp_ron.as_bytes(),
                0o644,
            )?;
        }
        let workspace_dir = self.0.join("projects/pulse-api");
        if shot.seed_git_repo || !shot.seed_tasks.is_empty() {
            fs::create_dir_all(&workspace_dir)?;
            if shot.seed_git_repo {
                WorkspaceSeeder(workspace_dir.clone()).seed_git_workspace()?;
            }
            if !shot.seed_tasks.is_empty() {
                let tasks_dir = workspace_dir.join(".vmux/tasks");
                fs::create_dir_all(&tasks_dir)?;
                for task in &shot.seed_tasks {
                    vmux_path::AtomicFile::write_with_mode(
                        tasks_dir.join(&task.filename),
                        task.content.as_bytes(),
                        0o644,
                    )?;
                }
            }
        }
        Ok(workspace_dir)
    }
}

pub(super) struct ScreenshotFrameSink {
    pub(super) root: PathBuf,
}

impl ScreenshotFrameSink {
    pub(super) fn open_command_bar(session: &mut DemoSession, mode: &str) -> Result<()> {
        if mode == "edit" {
            session.call_checked("command_bar_edit_page", json!({}))?;
        } else {
            let normalized = match mode {
                "commands" | "path" => mode,
                _ => "default",
            };
            session.call_checked("open_command_bar", json!({ "mode": normalized }))?;
        }
        thread::sleep(Duration::from_millis(600));
        Ok(())
    }

    pub(super) fn save_painted_frame(
        &self,
        session: &mut DemoSession,
        output: &str,
        label: &str,
        max_visual_diff: Option<f32>,
    ) -> Result<()> {
        let (bytes, surface) =
            DemoPageActions { session }.wait_pane_painted_frame((0.22, 0.14, 0.98, 0.94), 10.0)?;
        surface.verify_aspect_ratio(label)?;
        let out_path = PathBuf::from(ResolvedDemoPath(&self.root, Path::new(output)));
        if let Ok(existing_bytes) =
            vmux_path::BoundedFile::read_regular(&out_path, 32 * 1024 * 1024)
        {
            <()>::try_from(PngDiffReport {
                existing_bytes: &existing_bytes,
                candidate: &surface,
                max_diff_ratio: max_visual_diff,
                label,
            })?;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        vmux_path::AtomicFile::write_with_mode(&out_path, &bytes, 0o644)?;
        println!("  -> {} ({} KB)", out_path.display(), bytes.len() / 1024);
        Ok(())
    }
}

pub(super) struct ScreenshotStepRunner {
    pub(super) root: PathBuf,
    pub(super) slug: String,
}

impl ScreenshotStepRunner {
    pub(super) fn run_step(
        &self,
        session: &mut DemoSession,
        raw_step: &StepSpec,
        resolve: &impl Fn(&str) -> String,
    ) -> Result<()> {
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
                let _ = session.wait_settled(10.0);
                thread::sleep(hold);
            }
            "navigate" => {
                let url = step.url.as_deref().ok_or("navigate step requires url")?;
                SinglePaneNav { session, url }.open_only()?;
                let _ = session.wait_settled(12.0);
                if let Some(cmd) = step.terminal_command.as_deref() {
                    let resolved_cmd = resolve(cmd);
                    <()>::try_from(DemoTerminalRunner {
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
                let _ = session.wait_settled(10.0);
                if let Some(cmd) = step.terminal_command.as_deref() {
                    let resolved_cmd = resolve(cmd);
                    <()>::try_from(DemoTerminalRunner {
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
            .unwrap_or_else(|| format!("{}:{}", self.slug, step.action));
        if let Some(expect) = &step.expect {
            <()>::try_from(DemoExpectVerifier {
                session,
                expect,
                label: &step_label,
            })?;
        }
        if let Some(output) = step.capture_output.as_deref() {
            let limit = step.expect.as_ref().and_then(|e| e.max_visual_diff);
            ScreenshotFrameSink {
                root: self.root.clone(),
            }
            .save_painted_frame(session, output, &step_label, limit)?;
        }
        Ok(())
    }
}

pub(super) struct ScreenshotLogAudit {
    pub(super) data_dir: PathBuf,
    pub(super) profile: String,
}

impl ScreenshotLogAudit {
    pub(super) fn read_logs(&self) -> String {
        let mut combined = String::new();
        for dir in [
            self.data_dir.join("logs"),
            self.data_dir.join("test/logs"),
            self.data_dir.join("profiles").join(&self.profile),
            self.data_dir.join("test/profiles").join(&self.profile),
        ] {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("log") {
                        continue;
                    }
                    if let Ok(content) =
                        vmux_path::BoundedFile::read_regular_to_string(&path, 4 * 1024 * 1024)
                    {
                        combined.push_str(&content);
                        combined.push('\n');
                    }
                }
            }
        }
        combined
    }

    pub(super) fn audit_since(&self, offset: usize, label: &str) -> Result<()> {
        let combined = self.read_logs();
        let slice = combined.get(offset..).unwrap_or(combined.as_str());
        <()>::try_from(LogAudit(slice, label))
    }
}
