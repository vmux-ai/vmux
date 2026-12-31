use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use super::media::DarkWallpaperFile;
use super::process::ProcessControl;
use super::publish::DemoEnvConfig;
use super::screenshot_steps::{
    ScreenshotDataDir, ScreenshotFrameSink, ScreenshotLogAudit, ScreenshotStepRunner,
};
use crate::Result;
use crate::demo::run::batch::{DemoSessionConnector, ScreenshotBookmarkSeeder, SplitLayoutStager};
use crate::demo::run::qa::{DemoExpectVerifier, LogAudit};
use crate::demo::run::session::{
    DemoSession, DemoSettleWait, DemoToolCall, SettingsApplier, SinglePaneNav, SpaceRenamer,
};
use crate::demo::run::spec::{ScenarioCatalog, ScreenshotSpec};
use crate::demo::run::stage::DemoEnvMap;
use crate::demo::run::steps::DemoTerminalRunner;
use crate::platform::demo::{AppStopped, DisplayUnlocked};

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

impl TryFrom<()> for MockHttpServer {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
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
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) struct ScreenshotRunner<'a> {
    pub(super) demo_app: &'a Path,
    pub(super) root: &'a Path,
    pub(super) wallpaper: &'a Path,
    pub(super) batch_id: &'a str,
    pub(super) shots: &'a [ScreenshotSpec],
    pub(super) catalog: &'a ScenarioCatalog,
    pub(super) env_config: &'a DemoEnvConfig,
}

impl TryFrom<ScreenshotRunner<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        ScreenshotRunner {
            demo_app,
            root,
            wallpaper,
            batch_id,
            shots,
            catalog,
            env_config,
        }: ScreenshotRunner<'_>,
    ) -> Result<Self> {
        let Some(first) = shots.first() else {
            return Ok(());
        };
        let _ = DisplayUnlocked::try_from(())?;
        let cli_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let app_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.desktop_binary);
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-batch-{batch_id}"));
        let workspace_dir = PathBuf::try_from(ScreenshotDataDir {
            data_dir: &data_dir,
            shot: first,
            catalog,
            env_config,
        })?;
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
            Self::try_from(DarkWallpaperFile(&dark_path))?;
            dark_path
        } else {
            wallpaper.to_path_buf()
        };
        let mock_http = if first.mock_http {
            Some(MockHttpServer::try_from(())?)
        } else {
            None
        };
        let mock_http_url = mock_http
            .as_ref()
            .map(|server| server.url.as_str())
            .unwrap_or_default();
        let env_map = BTreeMap::from(DemoEnvMap(
            &data_dir,
            &catalog.defaults.profile,
            &shot_wallpaper,
            env_config,
        ));
        let app = Child::try_from(ProcessControl {
            app_bin: &app_bin,
            env_map: &env_map,
            cwd: app_cwd,
        })?;
        let log_audit = ScreenshotLogAudit {
            data_dir: data_dir.clone(),
            profile: catalog.defaults.profile.clone(),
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
                let _ = bool::from(ShotReset {
                    session: &mut session,
                    catalog,
                    had_settings: prev_had_settings,
                    had_command_bar: prev_had_command_bar,
                });
                let log_offset = String::from(&log_audit).len();
                Self::try_from(ShotCapture {
                    root,
                    data_dir: &data_dir,
                    workspace_dir: &workspace_dir,
                    mock_http_url,
                    session: &mut session,
                    shot,
                    log_audit: &log_audit,
                    log_offset,
                })?;
                prev_had_settings = !shot.settings.is_empty();
                prev_had_command_bar = shot.command_bar_mode.is_some();
            }
            Ok(())
        })();
        drop(mock_http);
        let _ = AppStopped::from((app, demo_app, data_dir.as_path()));
        let _ = fs::remove_dir_all(&data_dir);
        outcome
    }
}

struct ShotReset<'a> {
    session: &'a mut DemoSession,
    catalog: &'a ScenarioCatalog,
    had_settings: bool,
    had_command_bar: bool,
}

impl From<ShotReset<'_>> for bool {
    fn from(
        ShotReset {
            session,
            catalog,
            had_settings,
            had_command_bar,
        }: ShotReset<'_>,
    ) -> Self {
        if had_command_bar {
            let _ = <(bool, String)>::try_from(DemoToolCall(
                session,
                "browser_key",
                json!({ "key": "Escape" }),
            ));
            thread::sleep(Duration::from_millis(200));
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
            let _ = usize::from(SettingsApplier {
                session,
                pairs: &defaults,
            });
            thread::sleep(Duration::from_millis(400));
        }
        had_command_bar || had_settings
    }
}

struct ShotCapture<'a> {
    root: &'a Path,
    data_dir: &'a Path,
    workspace_dir: &'a Path,
    mock_http_url: &'a str,
    session: &'a mut DemoSession,
    shot: &'a ScreenshotSpec,
    log_audit: &'a ScreenshotLogAudit,
    log_offset: usize,
}

impl TryFrom<ShotCapture<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        ShotCapture {
            root,
            data_dir,
            workspace_dir,
            mock_http_url,
            session,
            shot,
            log_audit,
            log_offset,
        }: ShotCapture<'_>,
    ) -> Result<Self> {
        let resolve = |raw: &str| {
            raw.replace("{repo}", &root.display().to_string())
                .replace("{workspace}", &workspace_dir.display().to_string())
                .replace("{mock_http}", mock_http_url)
                .replace("{data_dir}", &data_dir.display().to_string())
        };
        let _ = bool::from(SpaceRenamer {
            session,
            name: shot.space_name.as_deref(),
        });
        if !shot.settings.is_empty() {
            let _ = usize::from(SettingsApplier {
                session,
                pairs: &shot.settings,
            });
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
            Self::try_from(SinglePaneNav {
                session,
                url: &pre_url,
            })?;
            let _ = Option::<Value>::from(DemoSettleWait(session, 8.0));
            thread::sleep(Duration::from_millis(500));
        }
        let url = resolve(&shot.url);
        println!("=== Capturing screenshot {} ({}) ===", shot.slug, url);
        Self::try_from(SinglePaneNav { session, url: &url })?;
        let _ = Option::<Value>::from(DemoSettleWait(session, 14.0));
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
            let _ = Option::<Value>::from(DemoSettleWait(session, 10.0));
        }
        if let Some(cmd) = shot.terminal_command.as_deref() {
            let resolved_cmd = resolve(cmd);
            Self::try_from(DemoTerminalRunner {
                session,
                command: &resolved_cmd,
            })?;
        }
        for raw_step in &shot.steps {
            Self::try_from(ScreenshotStepRunner {
                root,
                slug: &shot.slug,
                session,
                raw_step,
                resolve: &resolve,
            })?;
        }
        let wait = if shot.wait_sec.is_finite() && shot.wait_sec > 0.0 {
            Duration::try_from_secs_f64(shot.wait_sec.min(3600.0))
                .unwrap_or(Duration::from_millis(1500))
        } else {
            Duration::from_millis(1500)
        };
        thread::sleep(wait);
        if let Some(mode) = shot.command_bar_mode.as_deref() {
            Self::try_from(ScreenshotFrameSink::CommandBar { session, mode })?;
        }
        if let Some(expect) = &shot.expect {
            Self::try_from(DemoExpectVerifier {
                session,
                expect,
                label: &shot.slug,
            })?;
            if expect.zero_errors {
                let combined = String::from(log_audit);
                let slice = combined.get(log_offset..).unwrap_or(combined.as_str());
                Self::try_from(LogAudit(slice, &shot.slug))?;
            }
        }
        let limit = shot.expect.as_ref().and_then(|e| e.max_visual_diff);
        Self::try_from(ScreenshotFrameSink::SaveFrame {
            root,
            session,
            output: &shot.output,
            label: &shot.slug,
            max_visual_diff: limit,
        })
    }
}
