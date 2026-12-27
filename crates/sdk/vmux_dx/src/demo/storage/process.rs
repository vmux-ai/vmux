use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::demo::run::telemetry::{ProcessSample, SamplePhase};
use crate::platform::demo::{
    AppCommandConfigured, AppStopped, DisplayUnlocked, MatchingPids, SampledProcesses,
};

pub(crate) struct ProcessControl {
    demo_app: PathBuf,
    data_dir: PathBuf,
}

impl ProcessControl {
    pub(crate) fn new(demo_app: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            demo_app: demo_app.into(),
            data_dir: data_dir.into(),
        }
    }

    pub(crate) fn ensure_display_unlocked() -> Result<()> {
        let _ = DisplayUnlocked::try_from(())?;
        Ok(())
    }

    pub(crate) fn spawn_app_in(
        app_bin: &Path,
        env_map: &BTreeMap<String, String>,
        cwd: Option<&Path>,
    ) -> Result<Child> {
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

    pub(crate) fn sample_processes(
        &self,
        root_pid: u32,
        desktop_binary: &str,
        phase: SamplePhase,
    ) -> Option<ProcessSample> {
        SampledProcesses::from((
            root_pid,
            self.demo_app.as_path(),
            self.data_dir.as_path(),
            desktop_binary,
            phase,
        ))
        .0
    }

    pub(crate) fn matching_pids(&self) -> Vec<u32> {
        MatchingPids::from((self.demo_app.as_path(), self.data_dir.as_path())).0
    }

    pub(crate) fn stop_app(&self, app: Child) {
        let _ = AppStopped::from((app, self.demo_app.as_path(), self.data_dir.as_path()));
    }
}

pub(crate) struct IsolatedVmBoot {
    pub(crate) cli_bin: PathBuf,
    pub(crate) data_dir: PathBuf,
    pub(crate) repo_root: PathBuf,
}

impl IsolatedVmBoot {
    pub(crate) fn boot(
        &self,
        env_map: &BTreeMap<String, String>,
        home_dir: Option<&Path>,
    ) -> Result<PathBuf> {
        let cdir = self.data_dir.join("test").join("containers");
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
            vmux_path::AtomicFile::write_with_mode(
                cdir.join("settings.ron"),
                settings.as_bytes(),
                0o644,
            )?;
        }

        let start_status = Command::new(&self.cli_bin)
            .args(["container", "start"])
            .envs(env_map)
            .status()?;
        if !start_status.success() {
            return Err("vmux container start failed".into());
        }
        let sock = cdir.join("docker.sock");
        let compose_file = self
            .repo_root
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
                return Ok(sock);
            }
            thread::sleep(Duration::from_millis(500));
        }
        Err("isolated container http://127.0.0.1:8080/ did not respond".into())
    }
}
