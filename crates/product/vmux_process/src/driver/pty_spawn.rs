use std::time::Duration;

use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};

use crate::LoginShellEnvironment;
use crate::platform::{Platform, ProcessPlatform};

pub(crate) struct PtySpawn;

impl PtySpawn {
    pub(crate) fn build_command(
        command: &str,
        args: &[String],
        cwd: &str,
        env: &[(String, String)],
    ) -> Result<CommandBuilder, String> {
        let mut cmd = Platform::build_pty_command_base(command, args, cwd, env)?;
        let paths = vmux_profile::ProfilePaths::current();
        if paths.isolated() {
            let _ = std::fs::create_dir_all(paths.tool_home());
        }
        LoginShellEnvironment::apply_pty_isolation(&mut cmd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("LANG", "en_US.UTF-8");
        cmd.env("LC_CTYPE", "UTF-8");
        for (key, value) in env {
            cmd.env(key, value);
        }
        Platform::finalize_pty_command_env(&mut cmd, cwd);
        Ok(cmd)
    }

    pub(crate) fn open_pair(cols: u16, rows: u16) -> Result<portable_pty::PtyPair, String> {
        let pty_system = NativePtySystem::default();
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        let mut attempts = 0;
        loop {
            match pty_system.openpty(size) {
                Ok(pair) => return Ok(pair),
                Err(_) if attempts < 2 => {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(format!("failed to open PTY: {error}")),
            }
        }
    }
}
