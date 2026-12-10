use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::demo::session::{
    DemoPageActions, DemoSession, ScreenshotStager, SinglePaneNav, SpaceRenamer,
};
use crate::demo::spec::{ScenarioCatalog, ScreenshotSpec};
use crate::demo::stage::DemoPaths;
use crate::demo::steps::DemoTerminalRunner;

use super::DemoDriver;
use super::mcp::DemoMcp;
use super::process::ProcessDriver;
use super::seed::SeedDriver;

pub(super) struct ScreenshotDriver;

impl ScreenshotDriver {
    pub(super) fn capture_single(
        shot: &ScreenshotSpec,
        catalog: &ScenarioCatalog,
        demo_app: &Path,
        root: &Path,
        wallpaper: &Path,
    ) -> Result<()> {
        let paths = DemoPaths(root);
        let cli_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let app_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.desktop_binary);
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-shot-{}", shot.slug));
        let _ = fs::remove_dir_all(&data_dir);
        fs::create_dir_all(&data_dir)?;
        DemoDriver::seed_config(&data_dir, catalog, None)?;
        if !shot.seed_notes.is_empty() {
            let kdir = data_dir.join("test/config/knowledge/projects");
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
            let cfg_dir = data_dir.join("test/config");
            fs::create_dir_all(&cfg_dir)?;
            vmux_path::AtomicFile::write_with_mode(
                cfg_dir.join("mcp.ron"),
                mcp_ron.as_bytes(),
                0o644,
            )?;
        }
        let workspace_dir = data_dir.join("workspace");
        let app_cwd = if shot.seed_git_repo || !shot.seed_tasks.is_empty() {
            fs::create_dir_all(&workspace_dir)?;
            if shot.seed_git_repo {
                SeedDriver::seed_git_workspace(&workspace_dir)?;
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
            Some(workspace_dir.as_path())
        } else {
            None
        };
        let env_map = DemoPaths(&data_dir).build_env(&catalog.defaults.profile, wallpaper);
        let app = ProcessDriver::spawn_app_in(&app_bin, &env_map, app_cwd)?;
        thread::sleep(Duration::from_secs(5));
        let outcome = (|| -> Result<()> {
            let mut session = DemoSession::new(DemoMcp::connect(
                &cli_bin,
                &catalog.defaults.profile,
                &env_map,
            )?);
            if session.wait_settled(24.0).is_none() {
                return Err(format!("desktop never settled for screenshot {}", shot.slug).into());
            }
            Self::capture_one(&mut session, shot, root, &workspace_dir, &paths)
        })();
        ProcessDriver::stop_app(app, demo_app, &data_dir);
        let _ = fs::remove_dir_all(&data_dir);
        outcome
    }

    fn capture_one(
        session: &mut DemoSession,
        shot: &ScreenshotSpec,
        root: &Path,
        workspace_dir: &Path,
        paths: &DemoPaths<'_>,
    ) -> Result<()> {
        let resolve = |raw: &str| {
            raw.replace("{repo}", &root.display().to_string())
                .replace("{workspace}", &workspace_dir.display().to_string())
        };
        SpaceRenamer(session).rename_active(shot.space_name.as_deref());
        if !shot.settings.is_empty() {
            ScreenshotStager(session).apply_settings(&shot.settings);
            thread::sleep(Duration::from_millis(800));
        }
        if !shot.bookmark_folders.is_empty() || !shot.bookmarks.is_empty() {
            ScreenshotStager(session)
                .seed_bookmark_folders(&shot.bookmark_folders, &shot.bookmarks);
            thread::sleep(Duration::from_millis(400));
        }
        for pre in &shot.pre_urls {
            SinglePaneNav(session).open_only(&resolve(pre))?;
            let _ = session.wait_settled(8.0);
            thread::sleep(Duration::from_millis(900));
        }
        let url = resolve(&shot.url);
        println!("=== Capturing screenshot {} ({}) ===", shot.slug, url);
        SinglePaneNav(session).open_only(&url)?;
        let _ = session.wait_settled(14.0);
        if let Some(split) = shot.split_url.as_deref() {
            let split_kind = shot.split_kind.as_deref().unwrap_or("editor");
            ScreenshotStager(session).split_beside_url(&resolve(split), split_kind);
            let _ = session.wait_settled(10.0);
        }
        if let Some(cmd) = shot.terminal_command.as_deref() {
            DemoTerminalRunner { session }.run(&resolve(cmd))?;
        }
        let wait = if shot.wait_sec.is_finite() && shot.wait_sec > 0.0 {
            Duration::try_from_secs_f64(shot.wait_sec.min(3600.0))
                .unwrap_or(Duration::from_millis(2500))
        } else {
            Duration::from_millis(2500)
        };
        thread::sleep(wait);
        if let Some(mode) = shot.command_bar_mode.as_deref() {
            let tool = match mode {
                "commands" => "command_bar_open_commands",
                "path" => "command_bar_open_path",
                "edit" => "command_bar_edit_page",
                _ => "command_bar_open",
            };
            let _ = session.call(tool, serde_json::json!({}));
            thread::sleep(Duration::from_millis(900));
        }
        DemoPageActions { session }.wait_pane_painted((0.22, 0.14, 0.98, 0.94), 10.0)?;
        let bytes = DemoPageActions { session }.screenshot_bytes()?;
        let out_path = paths.resolve(Path::new(&shot.output));
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        vmux_path::AtomicFile::write_with_mode(&out_path, &bytes, 0o644)?;
        println!("  -> {} ({} KB)", out_path.display(), bytes.len() / 1024);
        Ok(())
    }
}
