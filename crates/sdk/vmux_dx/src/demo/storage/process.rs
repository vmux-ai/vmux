use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use vmux_path::BoundedRegular;

use crate::Result;
use crate::demo::run::stage::ResolvedDemoPath;
use crate::platform::demo::AppCommandConfigured;

pub(super) struct BundleStager<'a> {
    pub(super) root: &'a Path,
    pub(super) app_bundle: Option<&'a Path>,
    pub(super) web_dist: Option<&'a Path>,
    pub(super) demo_app: &'a Path,
}

impl TryFrom<BundleStager<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        BundleStager {
            root,
            app_bundle,
            web_dist,
            demo_app,
        }: BundleStager<'_>,
    ) -> Result<Self> {
        let src_app = app_bundle
            .map(|path| PathBuf::from(ResolvedDemoPath(root, path)))
            .unwrap_or_else(|| root.join("target/debug/Vmux Dev.app"));
        let dist_dir = web_dist
            .map(|path| PathBuf::from(ResolvedDemoPath(root, path)))
            .unwrap_or_else(|| root.join("crates/sdk/vmux_ui/dist"));
        let index_css = dist_dir.join("assets/index.css");
        let css_text = String::try_from(BoundedRegular(index_css.as_ref(), 8 * 1024 * 1024))
            .map_err(|e| format!("missing compiled web bundle {}: {e}", index_css.display()))?;
        if css_text.len() <= 100_000 || !css_text.contains("vmux-side-sheet-left") {
            return Err("index.css failed bundle integrity assertion".into());
        }
        let _ = fs::remove_dir_all(demo_app);
        let cloned = Command::new("cp")
            .args(["-c", "-R"])
            .args([&src_app, &demo_app.to_path_buf()])
            .status()?;
        if !cloned.success() {
            return Err(format!("failed to clone {}", src_app.display()).into());
        }
        let shared = demo_app.join("Contents/Resources/webview-apps/_shared");
        fs::create_dir_all(&shared)?;
        let synced = Command::new("cp")
            .args(["-R", &format!("{}/.", dist_dir.display())])
            .arg(&shared)
            .status()?;
        if !synced.success() {
            return Err("failed to sync webview dist bundle".into());
        }
        Ok(())
    }
}

pub(crate) struct ProcessControl<'a> {
    pub(crate) app_bin: &'a Path,
    pub(crate) env_map: &'a BTreeMap<String, String>,
    pub(crate) cwd: Option<&'a Path>,
}

impl TryFrom<ProcessControl<'_>> for Child {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        ProcessControl {
            app_bin,
            env_map,
            cwd,
        }: ProcessControl<'_>,
    ) -> Result<Self> {
        let mut cmd = Command::new(app_bin);
        cmd.envs(env_map)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let _ = AppCommandConfigured::from(&mut cmd);
        Ok(cmd.spawn()?)
    }
}

pub(crate) struct IsolatedVmBoot(pub(crate) PathBuf);

impl
    TryFrom<(
        &Path,
        &Path,
        &Path,
        &BTreeMap<String, String>,
        Option<&Path>,
    )> for IsolatedVmBoot
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (cli_bin, data_dir, repo_root, env_map, home_dir): (
            &Path,
            &Path,
            &Path,
            &BTreeMap<String, String>,
            Option<&Path>,
        ),
    ) -> Result<Self> {
        let cdir = data_dir.join("test").join("containers");
        fs::create_dir_all(&cdir)?;
        if let Some(home) = home_dir {
            let src = home
                .join("Library")
                .join("Application Support")
                .join("Vmux")
                .join("containers");
            if src.is_dir() {
                for item in [
                    "alpine.tar.gz",
                    "data.raw",
                    "helpers",
                    "kernel.raw",
                    "rootfs",
                    "ssh-key",
                ] {
                    let from = src.join(item);
                    if from.exists() {
                        let _ = Command::new("cp")
                            .args(["-c", "-R"])
                            .arg(&from)
                            .arg(cdir.join(item))
                            .status();
                    }
                }
            }
            let settings = format!(
                "(\n    directory: {:?},\n    shared_directory: {:?},\n    cpus: 2,\n    memory_mib: 2048,\n    disk_gib: 32,\n)\n",
                cdir.display().to_string(),
                home.display().to_string(),
            );
            vmux_path::AtomicPublication::from((
                (cdir.join("settings.ron")).as_ref(),
                settings.as_bytes(),
                0o644,
            ))
            .result?;
        }

        let start_status = Command::new(cli_bin)
            .args(["container", "start"])
            .envs(env_map)
            .status()?;
        if !start_status.success() {
            return Err("vmux container start failed".into());
        }
        let sock = cdir.join("docker.sock");
        let compose_file = repo_root
            .join("examples")
            .join("containers")
            .join("compose.yaml");
        let up_status = Command::new("docker")
            .args(["compose", "-f"])
            .arg(&compose_file)
            .args(["up", "-d"])
            .envs(env_map)
            .env("DOCKER_HOST", format!("unix://{}", sock.display()))
            .status()?;
        if !up_status.success() {
            return Err("docker compose up -d failed".into());
        }
        for _ in 0..20 {
            let ready = Command::new("curl")
                .args(["-fsS", "-m", "2", "http://127.0.0.1:8080/"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if ready {
                println!("  [vm] Linux VM + vmux-demo-web-1 live on http://127.0.0.1:8080/");
                return Ok(Self(sock));
            }
            thread::sleep(Duration::from_millis(500));
        }
        Err("isolated container http://127.0.0.1:8080/ did not respond".into())
    }
}
