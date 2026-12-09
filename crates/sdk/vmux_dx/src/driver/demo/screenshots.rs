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

use super::DemoDriver;
use super::mcp::DemoMcp;
use super::process::ProcessDriver;

pub(super) struct ScreenshotDriver;

impl ScreenshotDriver {
    pub(super) fn capture(
        shots: &[&ScreenshotSpec],
        catalog: &ScenarioCatalog,
        demo_app: &Path,
        root: &Path,
        wallpaper: &Path,
    ) -> Result<()> {
        let data_dir = PathBuf::from("/tmp/vmux-demo-screenshots");
        let _ = fs::remove_dir_all(&data_dir);
        fs::create_dir_all(&data_dir)?;
        DemoDriver::seed_config(&data_dir, catalog, None)?;
        let kdir = data_dir.join("test/config/knowledge/projects");
        fs::create_dir_all(&kdir)?;
        for shot in shots {
            for note in &shot.seed_notes {
                vmux_path::AtomicFile::write_with_mode(
                    kdir.join(&note.filename),
                    note.content.as_bytes(),
                    0o644,
                )?;
            }
        }
        let env_map = DemoPaths(&data_dir).build_env(&catalog.defaults.profile, wallpaper);
        let cli_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let app_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.desktop_binary);
        let app = ProcessDriver::spawn_app(&app_bin, &env_map)?;
        thread::sleep(Duration::from_secs(5));
        let paths = DemoPaths(root);
        let outcome = (|| -> Result<()> {
            let mut session = DemoSession::new(DemoMcp::connect(
                &cli_bin,
                &catalog.defaults.profile,
                &env_map,
            )?);
            if session.wait_settled(24.0).is_none() {
                return Err("desktop never settled for screenshots".into());
            }
            for shot in shots {
                Self::capture_one(&mut session, shot, catalog, root, &paths)?;
            }
            Ok(())
        })();
        ProcessDriver::stop_app(app, demo_app, &data_dir);
        let _ = fs::remove_dir_all(&data_dir);
        outcome
    }

    fn capture_one(
        session: &mut DemoSession,
        shot: &ScreenshotSpec,
        catalog: &ScenarioCatalog,
        root: &Path,
        paths: &DemoPaths<'_>,
    ) -> Result<()> {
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
            let resolved = pre.replace("{repo}", &root.display().to_string());
            SinglePaneNav(session).open_only(&resolved)?;
            let _ = session.wait_settled(8.0);
            thread::sleep(Duration::from_millis(900));
        }
        let url = shot.url.replace("{repo}", &root.display().to_string());
        println!("=== Capturing screenshot {} ({}) ===", shot.slug, url);
        SinglePaneNav(session).open_only(&url)?;
        let _ = session.wait_settled(14.0);
        if let Some(split) = shot.split_url.as_deref() {
            let split_resolved = split.replace("{repo}", &root.display().to_string());
            let split_kind = shot.split_kind.as_deref().unwrap_or("editor");
            ScreenshotStager(session).split_beside_url(&split_resolved, split_kind);
            let _ = session.wait_settled(10.0);
        }
        let wait_sec = if shot.wait_sec > 0.0 {
            shot.wait_sec
        } else {
            2.5
        };
        thread::sleep(Duration::from_secs_f64(wait_sec));
        if let Some(mode) = shot.command_bar_mode.as_deref() {
            let _ = session.call("open_command_bar", serde_json::json!({ "mode": mode }));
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
        if shot.command_bar_mode.is_some() {
            let _ = session.call("open_command_bar", serde_json::json!({ "mode": "default" }));
            thread::sleep(Duration::from_millis(300));
        }
        if !shot.settings.is_empty() {
            let reset = vec![
                (
                    "appearance.mode".to_string(),
                    catalog.defaults.appearance_mode.clone(),
                ),
                (
                    "appearance.preset".to_string(),
                    catalog.defaults.appearance_preset.clone(),
                ),
                (
                    "appearance.locale".to_string(),
                    catalog.defaults.locale.clone(),
                ),
            ];
            ScreenshotStager(session).apply_settings(&reset);
            thread::sleep(Duration::from_millis(600));
        }
        Ok(())
    }
}
