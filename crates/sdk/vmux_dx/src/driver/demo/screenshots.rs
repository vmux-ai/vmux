use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use crate::Result;
use crate::demo::browser_actions::DemoBrowserActions;
use crate::demo::qa::{DemoExpectVerifier, LogAudit, PngDiff};
use crate::demo::quality::PngSurface;
use crate::demo::session::{
    DemoPageActions, DemoSession, ScreenshotStager, SinglePaneNav, SpaceRenamer,
};
use crate::demo::spec::{BookmarkSeed, ScenarioCatalog, ScreenshotSpec};
use crate::demo::stage::DemoPaths;
use crate::demo::steps::DemoTerminalRunner;

use super::DemoDriver;
use super::mcp::DemoMcp;
use super::media::MediaDriver;
use super::process::ProcessDriver;
use super::seed::SeedDriver;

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

pub(super) struct ScreenshotDriver;

impl ScreenshotDriver {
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
        let workspace_dir = Self::stage_data_dir(&data_dir, shot, catalog)?;
        let app_cwd =
            (shot.seed_git_repo || !shot.seed_tasks.is_empty()).then_some(workspace_dir.as_path());
        let is_dark = shot
            .settings
            .iter()
            .any(|(key, value)| key == "appearance.mode" && value == "dark");
        let shot_wallpaper = if is_dark {
            let dark_path = wallpaper.with_file_name("frosted_wallpaper_dark.png");
            MediaDriver::ensure_dark_wallpaper(&dark_path)?;
            dark_path
        } else {
            wallpaper.to_path_buf()
        };
        let (mock_http_child, mock_http_url) = if shot.mock_http {
            let (child, url) = Self::spawn_mock_http()?;
            (Some(child), url)
        } else {
            (None, String::new())
        };
        let env_map = DemoPaths(&data_dir).build_env(&catalog.defaults.profile, &shot_wallpaper);
        let app = ProcessDriver::spawn_app_in(&app_bin, &env_map, app_cwd)?;
        std::thread::sleep(Duration::from_secs(5));
        let outcome = (|| -> Result<()> {
            let mut session = DemoSession::new(DemoMcp::connect(
                &cli_bin,
                &catalog.defaults.profile,
                &env_map,
            )?);
            if session.wait_settled(24.0).is_none() {
                return Err(format!("desktop never settled for screenshot {}", shot.slug).into());
            }
            Self::capture_one(
                &mut session,
                shot,
                &catalog.defaults.profile,
                root,
                &data_dir,
                &workspace_dir,
                &mock_http_url,
                &paths,
            )
        })();
        if let Some(mut child) = mock_http_child {
            let _ = child.kill();
            let _ = child.wait();
        }
        ProcessDriver::stop_app(app, demo_app, &data_dir);
        let _ = fs::remove_dir_all(&data_dir);
        outcome
    }

    fn stage_data_dir(
        data_dir: &Path,
        shot: &ScreenshotSpec,
        catalog: &ScenarioCatalog,
    ) -> Result<PathBuf> {
        let _ = fs::remove_dir_all(data_dir);
        fs::create_dir_all(data_dir)?;
        DemoDriver::seed_config(data_dir, catalog, None)?;
        if shot.seed_extensions {
            SeedDriver::seed_extensions(data_dir, &catalog.defaults.profile)?;
        }
        if shot.seed_vault {
            SeedDriver::seed_vault(data_dir)?;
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
    ) -> Result<()> {
        let resolve = |raw: &str| {
            raw.replace("{repo}", &root.display().to_string())
                .replace("{workspace}", &workspace_dir.display().to_string())
                .replace("{mock_http}", mock_http_url)
        };
        SpaceRenamer(session).rename_active(shot.space_name.as_deref());
        if !shot.settings.is_empty() {
            ScreenshotStager(session).apply_settings(&shot.settings);
            std::thread::sleep(Duration::from_millis(800));
        }
        if !shot.bookmark_folders.is_empty() || !shot.bookmarks.is_empty() {
            Self::seed_bookmark_folders(session, &shot.bookmark_folders, &shot.bookmarks);
            std::thread::sleep(Duration::from_millis(400));
        }
        for pre in &shot.pre_urls {
            SinglePaneNav(session).open_only(&resolve(pre))?;
            let _ = session.wait_settled(8.0);
            std::thread::sleep(Duration::from_millis(900));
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
        for raw_step in &shot.steps {
            Self::run_step(session, raw_step, &shot.slug, &resolve)?;
        }
        let wait = if shot.wait_sec.is_finite() && shot.wait_sec > 0.0 {
            Duration::try_from_secs_f64(shot.wait_sec.min(3600.0))
                .unwrap_or(Duration::from_millis(2500))
        } else {
            Duration::from_millis(2500)
        };
        std::thread::sleep(wait);
        if let Some(mode) = shot.command_bar_mode.as_deref() {
            if mode == "edit" {
                session.call_checked("command_bar_edit_page", serde_json::json!({}))?;
            } else {
                let normalized = match mode {
                    "commands" | "path" => mode,
                    _ => "default",
                };
                session.call_checked(
                    "open_command_bar",
                    serde_json::json!({ "mode": normalized }),
                )?;
            }
            std::thread::sleep(Duration::from_millis(900));
        }
        if let Some(expect) = &shot.expect {
            DemoExpectVerifier(session).verify(expect, &shot.slug)?;
            if expect.zero_errors {
                Self::audit_logs(data_dir, profile, &shot.slug)?;
            }
        }
        DemoPageActions { session }.wait_pane_painted((0.22, 0.14, 0.98, 0.94), 10.0)?;
        let bytes = DemoPageActions { session }.screenshot_bytes()?;
        let surface = PngSurface::decode(&bytes)?;
        surface.verify_aspect_ratio(&shot.slug)?;
        let out_path = paths.resolve(Path::new(&shot.output));
        if let Ok(existing_bytes) =
            vmux_path::BoundedFile::read_regular(&out_path, 32 * 1024 * 1024)
        {
            let limit = shot.expect.as_ref().and_then(|e| e.max_visual_diff);
            PngDiff::report_against_bytes(&existing_bytes, &surface, limit, &shot.slug)?;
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
        raw_step: &crate::demo::spec::StepSpec,
        slug: &str,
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
                .unwrap_or(Duration::from_millis(800))
        } else {
            Duration::from_millis(800)
        };
        if step.action == "verify_state" {
            let _ = session.wait_settled(10.0);
            std::thread::sleep(hold);
        } else {
            DemoBrowserActions { session }.run(&step, hold)?;
        }
        if let Some(expect) = &step.expect {
            DemoExpectVerifier(session).verify(expect, &format!("{slug}:{}", step.action))?;
        }
        Ok(())
    }

    fn audit_logs(data_dir: &Path, profile: &str, label: &str) -> Result<()> {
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
        LogAudit(&combined).verify_clean(label)
    }

    fn seed_bookmark_folders(
        session: &mut DemoSession,
        folders: &[String],
        items: &[BookmarkSeed],
    ) {
        let mut folder_ids = BTreeMap::<String, String>::new();
        let mut ordered_ids = Vec::new();
        for spec in folders {
            if !spec.contains('/') {
                let _ = session.call("bookmark_folder_create", json!({ "name": spec }));
            }
        }
        if !folders.is_empty() {
            std::thread::sleep(Duration::from_millis(350));
            Self::collect_folder_ids(session, &mut folder_ids, &mut ordered_ids);
            let mut created_nested = false;
            for spec in folders {
                let Some((parent_path, child_name)) = spec.rsplit_once('/') else {
                    continue;
                };
                if let Some(parent_uuid) = folder_ids.get(parent_path).cloned() {
                    let _ = session.call(
                        "bookmark_folder_create",
                        json!({ "name": child_name, "parent": parent_uuid }),
                    );
                    created_nested = true;
                }
            }
            if created_nested {
                std::thread::sleep(Duration::from_millis(350));
                folder_ids.clear();
                ordered_ids.clear();
                Self::collect_folder_ids(session, &mut folder_ids, &mut ordered_ids);
            }
        }
        let mut fallback_idx = 0usize;
        for bm in items {
            if bm.pinned {
                let _ = session.call("bookmark_pin", json!({ "url": bm.url, "title": bm.title }));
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
                let _ = session.call("bookmark_add", args);
            }
        }
    }

    fn collect_folder_ids(
        session: &mut DemoSession,
        folder_ids: &mut BTreeMap<String, String>,
        ordered_ids: &mut Vec<String>,
    ) {
        let Ok((false, txt)) = session.call("bookmark_list", json!({})) else {
            return;
        };
        let Ok(val) = serde_json::from_str::<Value>(&txt) else {
            return;
        };
        let Some(roots) = val.get("roots").and_then(Value::as_array) else {
            return;
        };
        let mut stack: Vec<(String, &Value)> = roots
            .iter()
            .rev()
            .map(|node| (String::new(), node))
            .collect();
        while let Some((prefix, node)) = stack.pop() {
            if node.get("kind").and_then(Value::as_str) != Some("folder") {
                continue;
            }
            let Some(name) = node.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(uuid) = node.get("uuid").and_then(Value::as_str) else {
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
}
