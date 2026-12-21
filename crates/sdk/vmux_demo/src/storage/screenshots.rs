use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::json;

use crate::Result;
use crate::demo::batch::{DemoSessionConnector, ScreenshotBookmarkSeeder, SplitLayoutStager};
use crate::demo::browser_actions::DemoBrowserActions;
use crate::demo::qa::{DemoExpectVerifier, LogAudit, PngDiff};
use crate::demo::session::{
    DemoPageActions, DemoSession, SettingsApplier, SinglePaneNav, SpaceRenamer,
};
use crate::demo::spec::{ScenarioCatalog, ScreenshotSpec, StepSpec};
use crate::demo::stage::DemoPaths;
use crate::demo::steps::DemoTerminalRunner;

use super::media::MediaStore;
use super::process::ProcessControl;
use super::runner::DemoRunner;
use super::seed::SeedStore;

const MOCK_HTTP_SCRIPT: &str = concat!(
    "import http.server, socketserver, sys\n",
    "BODY = b'{\\n  \"service\": \"pulse-api\",\\n  \"status\": \"ok\",\\n  \"version\": \"0.4.0\",\\n  \"region\": \"eu-west-1\",\\n  \"uptime_sec\": 42819,\\n  \"checks\": {\\n    \"postgres\": \"healthy\",\\n    \"redis\": \"healthy\",\\n    \"queue_depth\": 0\\n  }\\n}\\n'\n",
    "class H(http.server.BaseHTTPRequestHandler):\n",
    "    def do_GET(self):\n",
    "        self.send_response(200)\n",
    "        self.send_header('Content-Type', 'application/json')\n",
    "        self.send_header('X-Request-Id', 'req_01J9PULSE')\n",
    "        self.send_header('Cache-Control', 'no-store')\n",
    "        self.send_header('Content-Length', str(len(BODY)))\n",
    "        self.end_headers()\n",
    "        self.wfile.write(BODY)\n",
    "    def log_message(self, *args): pass\n",
    "srv = socketserver.TCPServer(('127.0.0.1', 0), H)\n",
    "print(srv.server_address[1], flush=True)\n",
    "srv.serve_forever()\n",
);

pub(super) struct ScreenshotRunner;

impl ScreenshotRunner {
    fn spawn_mock_http() -> Result<(Child, String)> {
        let mut child = Command::new("python3")
            .args(["-u", "-c", MOCK_HTTP_SCRIPT])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("mock http server missing stdout".into());
        };
        let mut line = String::new();
        let mut reader = BufReader::new(stdout);
        reader.read_line(&mut line)?;
        let port: u16 = line
            .trim()
            .parse()
            .map_err(|err| format!("mock http server returned invalid port '{line}': {err}"))?;
        Ok((child, format!("http://127.0.0.1:{port}")))
    }

    pub(super) fn capture_batch(
        batch_id: &str,
        shots: &[ScreenshotSpec],
        catalog: &ScenarioCatalog,
        demo_app: &Path,
        root: &Path,
        wallpaper: &Path,
    ) -> Result<()> {
        let Some(first) = shots.first() else {
            return Ok(());
        };
        ProcessControl::ensure_display_unlocked()?;
        let paths = DemoPaths(root);
        let cli_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let app_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.desktop_binary);
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-batch-{batch_id}"));
        let workspace_dir = Self::stage_data_dir(&data_dir, first, catalog)?;
        let app_cwd = (first.seed_git_repo || !first.seed_tasks.is_empty())
            .then_some(workspace_dir.as_path());
        let is_dark = first
            .settings
            .iter()
            .any(|(key, value)| key == "appearance.mode" && value == "dark");
        let is_synthetic_light = wallpaper
            .file_name()
            .is_some_and(|name| name == "frosted_wallpaper_light.png");
        let shot_wallpaper = if is_dark && is_synthetic_light {
            let dark_path = wallpaper.with_file_name("frosted_wallpaper_dark.png");
            MediaStore::ensure_dark_wallpaper(&dark_path)?;
            dark_path
        } else {
            wallpaper.to_path_buf()
        };
        let (mock_http_child, mock_http_url) = if first.mock_http {
            let (child, url) = Self::spawn_mock_http()?;
            (Some(child), url)
        } else {
            (None, String::new())
        };
        let env_map = DemoPaths(&data_dir).build_env(&catalog.defaults.profile, &shot_wallpaper);
        let app = ProcessControl::spawn_app_in(&app_bin, &env_map, app_cwd)?;
        let outcome = (|| -> Result<()> {
            let mut session = DemoSessionConnector {
                catalog,
                cli_bin: &cli_bin,
                env_map: &env_map,
            }
            .connect_until_ready(96)?;
            let mut prev_had_settings = false;
            let mut prev_had_command_bar = false;
            for shot in shots {
                Self::reset_between_shots(
                    &mut session,
                    catalog,
                    prev_had_settings,
                    prev_had_command_bar,
                );
                let log_offset = Self::read_logs(&data_dir, &catalog.defaults.profile).len();
                Self::capture_one(
                    &mut session,
                    shot,
                    &catalog.defaults.profile,
                    root,
                    &data_dir,
                    &workspace_dir,
                    &mock_http_url,
                    &paths,
                    log_offset,
                )?;
                prev_had_settings = !shot.settings.is_empty();
                prev_had_command_bar = shot.command_bar_mode.is_some();
            }
            Ok(())
        })();
        if let Some(mut child) = mock_http_child {
            let _ = child.kill();
            let _ = child.wait();
        }
        ProcessControl::stop_app(app, demo_app, &data_dir);
        let _ = fs::remove_dir_all(&data_dir);
        outcome
    }

    fn reset_between_shots(
        session: &mut DemoSession,
        catalog: &ScenarioCatalog,
        had_settings: bool,
        had_command_bar: bool,
    ) {
        if had_command_bar {
            let _ = session.call("browser_key", json!({ "key": "Escape" }));
            std::thread::sleep(Duration::from_millis(200));
        }
        if had_settings {
            let defaults = vec![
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
            SettingsApplier {
                session,
                pairs: &defaults,
            }
            .apply();
            std::thread::sleep(Duration::from_millis(400));
        }
    }

    fn stage_data_dir(
        data_dir: &Path,
        shot: &ScreenshotSpec,
        catalog: &ScenarioCatalog,
    ) -> Result<PathBuf> {
        let _ = fs::remove_dir_all(data_dir);
        fs::create_dir_all(data_dir)?;
        DemoRunner::seed_config(data_dir, catalog, None)?;
        if shot.seed_extensions {
            SeedStore::seed_extensions(data_dir, &catalog.defaults.profile)?;
        }
        if shot.seed_vault {
            SeedStore::seed_vault(data_dir)?;
        }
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
        let workspace_dir = data_dir.join("projects/pulse-api");
        if shot.seed_git_repo || !shot.seed_tasks.is_empty() {
            fs::create_dir_all(&workspace_dir)?;
            if shot.seed_git_repo {
                SeedStore::seed_git_workspace(&workspace_dir)?;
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

    #[allow(clippy::too_many_arguments)]
    fn capture_one(
        session: &mut DemoSession,
        shot: &ScreenshotSpec,
        profile: &str,
        root: &Path,
        data_dir: &Path,
        workspace_dir: &Path,
        mock_http_url: &str,
        paths: &DemoPaths<'_>,
        log_offset: usize,
    ) -> Result<()> {
        let resolve = |raw: &str| {
            raw.replace("{repo}", &root.display().to_string())
                .replace("{workspace}", &workspace_dir.display().to_string())
                .replace("{mock_http}", mock_http_url)
                .replace("{data_dir}", &data_dir.display().to_string())
        };
        SpaceRenamer {
            session,
            name: shot.space_name.as_deref(),
        }
        .rename_active();
        if !shot.settings.is_empty() {
            SettingsApplier {
                session,
                pairs: &shot.settings,
            }
            .apply();
            std::thread::sleep(Duration::from_millis(500));
        }
        if !shot.bookmark_folders.is_empty() || !shot.bookmarks.is_empty() {
            ScreenshotBookmarkSeeder {
                session,
                folders: &shot.bookmark_folders,
            }
            .seed(&shot.bookmarks);
            std::thread::sleep(Duration::from_millis(350));
        }
        for pre in &shot.pre_urls {
            let pre_url = resolve(pre);
            SinglePaneNav {
                session,
                url: &pre_url,
            }
            .open_only()?;
            let _ = session.wait_settled(8.0);
            std::thread::sleep(Duration::from_millis(500));
        }
        let url = resolve(&shot.url);
        println!("=== Capturing screenshot {} ({}) ===", shot.slug, url);
        SinglePaneNav { session, url: &url }.open_only()?;
        let _ = session.wait_settled(14.0);
        if let Some(split) = shot.split_url.as_deref() {
            let split_kind = shot.split_kind.as_deref().unwrap_or("editor");
            let split_url = resolve(split);
            SplitLayoutStager {
                session,
                url: &split_url,
            }
            .split_beside(split_kind, None, &[]);
            let _ = session.wait_settled(10.0);
        }
        if let Some(cmd) = shot.terminal_command.as_deref() {
            let resolved_cmd = resolve(cmd);
            DemoTerminalRunner {
                session,
                command: &resolved_cmd,
            }
            .run()?;
        }
        for raw_step in &shot.steps {
            Self::run_step(session, raw_step, &shot.slug, paths, &resolve)?;
        }
        let wait = if shot.wait_sec.is_finite() && shot.wait_sec > 0.0 {
            Duration::try_from_secs_f64(shot.wait_sec.min(3600.0))
                .unwrap_or(Duration::from_millis(1500))
        } else {
            Duration::from_millis(1500)
        };
        std::thread::sleep(wait);
        if let Some(mode) = shot.command_bar_mode.as_deref() {
            Self::open_command_bar(session, mode)?;
        }
        if let Some(expect) = &shot.expect {
            DemoExpectVerifier { session, expect }.verify(&shot.slug)?;
            if expect.zero_errors {
                Self::audit_logs_since(data_dir, profile, log_offset, &shot.slug)?;
            }
        }
        let limit = shot.expect.as_ref().and_then(|e| e.max_visual_diff);
        Self::save_painted_frame(session, paths, &shot.output, &shot.slug, limit)
    }

    fn open_command_bar(session: &mut DemoSession, mode: &str) -> Result<()> {
        if mode == "edit" {
            session.call_checked("command_bar_edit_page", json!({}))?;
        } else {
            let normalized = match mode {
                "commands" | "path" => mode,
                _ => "default",
            };
            session.call_checked("open_command_bar", json!({ "mode": normalized }))?;
        }
        std::thread::sleep(Duration::from_millis(600));
        Ok(())
    }

    fn save_painted_frame(
        session: &mut DemoSession,
        paths: &DemoPaths<'_>,
        output: &str,
        label: &str,
        max_visual_diff: Option<f32>,
    ) -> Result<()> {
        let (bytes, surface) =
            DemoPageActions { session }.wait_pane_painted_frame((0.22, 0.14, 0.98, 0.94), 10.0)?;
        surface.verify_aspect_ratio(label)?;
        let out_path = paths.resolve(Path::new(output));
        if let Ok(existing_bytes) =
            vmux_path::BoundedFile::read_regular(&out_path, 32 * 1024 * 1024)
        {
            PngDiff::report_against_bytes(&existing_bytes, &surface, max_visual_diff, label)?;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        vmux_path::AtomicFile::write_with_mode(&out_path, &bytes, 0o644)?;
        println!("  -> {} ({} KB)", out_path.display(), bytes.len() / 1024);
        Ok(())
    }

    fn run_step(
        session: &mut DemoSession,
        raw_step: &StepSpec,
        slug: &str,
        paths: &DemoPaths<'_>,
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
                std::thread::sleep(hold);
            }
            "navigate" => {
                let url = step.url.as_deref().ok_or("navigate step requires url")?;
                SinglePaneNav { session, url }.open_only()?;
                let _ = session.wait_settled(12.0);
                if let Some(cmd) = step.terminal_command.as_deref() {
                    let resolved_cmd = resolve(cmd);
                    DemoTerminalRunner {
                        session,
                        command: &resolved_cmd,
                    }
                    .run()?;
                }
                std::thread::sleep(hold);
            }
            "split_beside" => {
                let url = step
                    .url
                    .as_deref()
                    .ok_or("split_beside step requires url")?;
                let kind = step.kind.as_deref().unwrap_or("editor");
                SplitLayoutStager { session, url }.split_beside(
                    kind,
                    step.direction.as_deref(),
                    &step.weights,
                );
                let _ = session.wait_settled(10.0);
                if let Some(cmd) = step.terminal_command.as_deref() {
                    let resolved_cmd = resolve(cmd);
                    DemoTerminalRunner {
                        session,
                        command: &resolved_cmd,
                    }
                    .run()?;
                }
                std::thread::sleep(hold);
            }
            _ => {
                DemoBrowserActions {
                    session,
                    step: &step,
                }
                .run(hold)?;
            }
        }
        let step_label = step
            .capture_slug
            .as_deref()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{slug}:{}", step.action));
        if let Some(expect) = &step.expect {
            DemoExpectVerifier { session, expect }.verify(&step_label)?;
        }
        if let Some(output) = step.capture_output.as_deref() {
            let limit = step.expect.as_ref().and_then(|e| e.max_visual_diff);
            Self::save_painted_frame(session, paths, output, &step_label, limit)?;
        }
        Ok(())
    }

    fn read_logs(data_dir: &Path, profile: &str) -> String {
        let mut combined = String::new();
        for dir in [
            data_dir.join("logs"),
            data_dir.join("test/logs"),
            data_dir.join("profiles").join(profile),
            data_dir.join("test/profiles").join(profile),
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

    fn audit_logs_since(data_dir: &Path, profile: &str, offset: usize, label: &str) -> Result<()> {
        let combined = Self::read_logs(data_dir, profile);
        let slice = combined.get(offset..).unwrap_or(combined.as_str());
        LogAudit(slice).verify_clean(label)
    }
}
