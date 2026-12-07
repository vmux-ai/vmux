use std::collections::BTreeMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::Result;

pub(crate) struct ProcessDriver;

impl ProcessDriver {
    pub(crate) fn spawn_app(app_bin: &Path, env_map: &BTreeMap<String, String>) -> Result<Child> {
        let mut cmd = Command::new(app_bin);
        cmd.envs(env_map)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        cmd.process_group(0);
        Ok(cmd.spawn()?)
    }

    pub(crate) fn stop_app(mut app: Child, demo_app: &Path, data_dir: &Path) {
        #[cfg(unix)]
        {
            let pid = app.id() as libc::pid_t;
            unsafe {
                libc::killpg(pid, libc::SIGTERM);
            }
            thread::sleep(Duration::from_millis(800));
            unsafe {
                libc::killpg(pid, libc::SIGKILL);
            }
        }
        let _ = app.kill();
        let _ = app.wait();
        let _ = Command::new("pkill")
            .args(["-f", &demo_app.display().to_string()])
            .status();
        let _ = Command::new("pkill")
            .args(["-f", &data_dir.display().to_string()])
            .status();
    }

    pub(crate) fn boot_isolated_vm(
        cli_bin: &Path,
        data_dir: &Path,
        repo_root: &Path,
        env_map: &BTreeMap<String, String>,
    ) -> Result<PathBuf> {
        let cdir = data_dir.join("test").join("containers");
        fs::create_dir_all(&cdir)?;
        if let Some(home) = std::env::var_os("HOME") {
            let src = PathBuf::from(&home)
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
            let settings = json!({
                "directory": cdir.display().to_string(),
                "shared_directory": PathBuf::from(&home).display().to_string(),
                "cpus": 2,
                "memory_mib": 2048,
                "disk_gib": 32
            });
            fs::write(cdir.join("settings.json"), settings.to_string())?;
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
                return Ok(sock);
            }
            thread::sleep(Duration::from_millis(500));
        }
        Err("isolated container http://127.0.0.1:8080/ did not respond".into())
    }
}
