use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::json;

use super::media::DarkWallpaperFile;
use super::process::ProcessControl;
use super::publish::DemoEnvConfig;
use super::screenshot_steps::{
    ScreenshotDataDir, ScreenshotFrameSink, ScreenshotLogAudit, ScreenshotStepRunner,
};
use crate::Result;
use crate::demo::run::batch::{DemoSessionConnector, ScreenshotBookmarkSeeder, SplitLayoutStager};
use crate::demo::run::qa::DemoExpectVerifier;
use crate::demo::run::session::{DemoSession, SettingsApplier, SinglePaneNav, SpaceRenamer};
use crate::demo::run::spec::{ScenarioCatalog, ScreenshotSpec};
use crate::demo::run::stage::DemoEnvMap;
use crate::demo::run::steps::DemoTerminalRunner;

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

struct MockHttpServer {
    child: Child,
    url: String,
}

impl MockHttpServer {
    fn spawn() -> Result<Self> {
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
        Ok(Self {
            child,
            url: format!("http://127.0.0.1:{port}"),
        })
    }

    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) struct ScreenshotRunner {
    pub(super) demo_app: PathBuf,
    pub(super) root: PathBuf,
    pub(super) wallpaper: PathBuf,
}

impl ScreenshotRunner {
    pub(super) fn capture_batch(
        &self,
        batch_id: &str,
        shots: &[ScreenshotSpec],
        catalog: &ScenarioCatalog,
        env_config: &DemoEnvConfig,
    ) -> Result<()> {
        let Some(first) = shots.first() else {
            return Ok(());
        };
        ProcessControl::ensure_display_unlocked()?;
        let cli_bin = self
            .demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let app_bin = self
            .demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.desktop_binary);
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-batch-{batch_id}"));
        let workspace_dir =
            ScreenshotDataDir(data_dir.clone()).stage(first, catalog, env_config)?;
        let app_cwd = (first.seed_git_repo || !first.seed_tasks.is_empty())
            .then_some(workspace_dir.as_path());
        let is_dark = first
            .settings
            .iter()
            .any(|(key, value)| key == "appearance.mode" && value == "dark");
        let is_synthetic_light = self
            .wallpaper
            .file_name()
            .is_some_and(|name| name == "frosted_wallpaper_light.png");
        let shot_wallpaper = if is_dark && is_synthetic_light {
            let dark_path = self.wallpaper.with_file_name("frosted_wallpaper_dark.png");
            <()>::try_from(DarkWallpaperFile(&dark_path))?;
            dark_path
        } else {
            self.wallpaper.clone()
        };
        let mock_http = if first.mock_http {
            Some(MockHttpServer::spawn()?)
        } else {
            None
        };
        let mock_http_url = mock_http
            .as_ref()
            .map(|server| server.url.clone())
            .unwrap_or_default();
        let env_map = BTreeMap::from(DemoEnvMap(
            &data_dir,
            &catalog.defaults.profile,
            &shot_wallpaper,
            env_config,
        ));
        let app = ProcessControl::spawn_app_in(&app_bin, &env_map, app_cwd)?;
        let log_audit = ScreenshotLogAudit {
            data_dir: data_dir.clone(),
            profile: catalog.defaults.profile.clone(),
        };
        let capture = ShotCapture {
            root: self.root.clone(),
            data_dir: data_dir.clone(),
            workspace_dir,
            mock_http_url,
        };
        let outcome = (|| -> Result<()> {
            let mut session = DemoSession::try_from(DemoSessionConnector {
                catalog,
                cli_bin: &cli_bin,
                env_map: &env_map,
                max_attempts: 96,
            })?;
            let mut prev_had_settings = false;
            let mut prev_had_command_bar = false;
            for shot in shots {
                ShotReset {
                    had_settings: prev_had_settings,
                    had_command_bar: prev_had_command_bar,
                }
                .apply(&mut session, catalog);
                let log_offset = log_audit.read_logs().len();
                capture.capture_one(&mut session, shot, &log_audit, log_offset)?;
                prev_had_settings = !shot.settings.is_empty();
                prev_had_command_bar = shot.command_bar_mode.is_some();
            }
            Ok(())
        })();
        if let Some(server) = mock_http {
            server.stop();
        }
        ProcessControl::new(&self.demo_app, &data_dir).stop_app(app);
        let _ = fs::remove_dir_all(&data_dir);
        outcome
    }
}

struct ShotReset {
    had_settings: bool,
    had_command_bar: bool,
}

impl ShotReset {
    fn apply(&self, session: &mut DemoSession, catalog: &ScenarioCatalog) {
        if self.had_command_bar {
            let _ = session.call("browser_key", json!({ "key": "Escape" }));
            thread::sleep(Duration::from_millis(200));
        }
        if self.had_settings {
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
            thread::sleep(Duration::from_millis(400));
        }
    }
}

struct ShotCapture {
    root: PathBuf,
    data_dir: PathBuf,
    workspace_dir: PathBuf,
    mock_http_url: String,
}

impl ShotCapture {
    fn capture_one(
        &self,
        session: &mut DemoSession,
        shot: &ScreenshotSpec,
        log_audit: &ScreenshotLogAudit,
        log_offset: usize,
    ) -> Result<()> {
        let resolve = |raw: &str| {
            raw.replace("{repo}", &self.root.display().to_string())
                .replace("{workspace}", &self.workspace_dir.display().to_string())
                .replace("{mock_http}", &self.mock_http_url)
                .replace("{data_dir}", &self.data_dir.display().to_string())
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
            thread::sleep(Duration::from_millis(500));
        }
        if !shot.bookmark_folders.is_empty() || !shot.bookmarks.is_empty() {
            let _ = usize::from(ScreenshotBookmarkSeeder {
                session,
                folders: &shot.bookmark_folders,
                items: &shot.bookmarks,
            });
            thread::sleep(Duration::from_millis(350));
        }
        for pre in &shot.pre_urls {
            let pre_url = resolve(pre);
            SinglePaneNav {
                session,
                url: &pre_url,
            }
            .open_only()?;
            let _ = session.wait_settled(8.0);
            thread::sleep(Duration::from_millis(500));
        }
        let url = resolve(&shot.url);
        println!("=== Capturing screenshot {} ({}) ===", shot.slug, url);
        SinglePaneNav { session, url: &url }.open_only()?;
        let _ = session.wait_settled(14.0);
        if let Some(split) = shot.split_url.as_deref() {
            let split_kind = shot.split_kind.as_deref().unwrap_or("editor");
            let split_url = resolve(split);
            let _ = bool::from(SplitLayoutStager {
                session,
                url: &split_url,
                kind: split_kind,
                direction: None,
                weights: &[],
            });
            let _ = session.wait_settled(10.0);
        }
        if let Some(cmd) = shot.terminal_command.as_deref() {
            let resolved_cmd = resolve(cmd);
            <()>::try_from(DemoTerminalRunner {
                session,
                command: &resolved_cmd,
            })?;
        }
        let step_runner = ScreenshotStepRunner {
            root: self.root.clone(),
            slug: shot.slug.clone(),
        };
        for raw_step in &shot.steps {
            step_runner.run_step(session, raw_step, &resolve)?;
        }
        let wait = if shot.wait_sec.is_finite() && shot.wait_sec > 0.0 {
            Duration::try_from_secs_f64(shot.wait_sec.min(3600.0))
                .unwrap_or(Duration::from_millis(1500))
        } else {
            Duration::from_millis(1500)
        };
        thread::sleep(wait);
        if let Some(mode) = shot.command_bar_mode.as_deref() {
            ScreenshotFrameSink::open_command_bar(session, mode)?;
        }
        if let Some(expect) = &shot.expect {
            <()>::try_from(DemoExpectVerifier {
                session,
                expect,
                label: &shot.slug,
            })?;
            if expect.zero_errors {
                log_audit.audit_since(log_offset, &shot.slug)?;
            }
        }
        let limit = shot.expect.as_ref().and_then(|e| e.max_visual_diff);
        ScreenshotFrameSink {
            root: self.root.clone(),
        }
        .save_painted_frame(session, &shot.output, &shot.slug, limit)
    }
}
