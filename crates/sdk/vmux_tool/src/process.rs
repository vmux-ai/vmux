use std::process::{Command, Output};
use std::time::Duration;

use vmux_job::process::{BoundedOutput, BoundedProcess, BoundedProcessOptions};
use vmux_path::Executable;

#[derive(Clone)]
pub struct Execute {
    pub program: String,
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub timeout: Duration,
}

impl vmux_job::Job for Execute {
    type Output = Result<Option<ProcessOutput>, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Process
    }

    fn run(self) -> Self::Output {
        if vmux_job::BlockingCancellation::canceled() {
            return Err("process execution canceled".into());
        }
        let Some(program) = Executable::find(&self.program) else {
            return Ok(None);
        };
        let mut command = Command::new(program.as_path());
        command
            .args(self.arguments)
            .envs(self.environment)
            .env("PATH", Executable::path_env());
        let options =
            BoundedProcessOptions::new(self.timeout.min(Duration::from_secs(1200)), 1024 * 1024)
                .with_grace(Duration::ZERO)
                .with_drain_timeout(Duration::from_millis(250));
        BoundedProcess::run(command, options, vmux_job::BlockingCancellation::canceled)
            .map(BoundedOutput::into_std_output)
            .map(|output| Some(ProcessOutput(output)))
            .map_err(|error| error.to_string())
    }
}

#[derive(bevy_ecs::prelude::Component)]
pub struct ProcessOutput(pub Output);

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_job::Job;

    struct EscapedPipe {
        directory: tempfile::TempDir,
    }

    impl EscapedPipe {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            std::fs::write(
                directory.path().join("holder.py"),
                r#"
import pathlib, sys, time
root = pathlib.Path(sys.argv[1])
root.joinpath('started').write_text('ready')
deadline = time.monotonic() + 8
while not root.joinpath('stop').exists() and time.monotonic() < deadline:
    time.sleep(0.005)
root.joinpath('finished').write_text('done')
"#,
            )
            .unwrap();
            Self { directory }
        }

        fn execute(&self, waiting_parent: bool) -> Execute {
            let script = r#"
import pathlib, subprocess, sys, time
root = pathlib.Path(sys.argv[1])
subprocess.Popen([sys.executable, str(root / 'holder.py'), str(root)], start_new_session=True)
while not root.joinpath('started').exists():
    time.sleep(0.005)
sys.stdout.write('parent-ready')
sys.stdout.flush()
if sys.argv[2] == 'wait':
    time.sleep(8)
"#;
            Execute {
                program: "python3".into(),
                arguments: vec![
                    "-c".into(),
                    script.into(),
                    self.directory.path().to_str().unwrap().into(),
                    if waiting_parent { "wait" } else { "exit" }.into(),
                ],
                environment: Vec::new(),
                timeout: if waiting_parent {
                    Duration::from_millis(750)
                } else {
                    Duration::from_secs(4)
                },
            }
        }
    }

    impl Drop for EscapedPipe {
        fn drop(&mut self) {
            std::fs::write(self.directory.path().join("stop"), "stop").unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while !self.directory.path().join("finished").exists() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "escaped fixture process did not finish"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn process_output_drain_cannot_wait_for_an_escaped_descendant_pipe() {
        for waiting_parent in [false, true] {
            let fixture = EscapedPipe::new();
            let start = std::time::Instant::now();
            let result = fixture.execute(waiting_parent).run();
            assert!(
                fixture.directory.path().join("started").exists(),
                "fixture must exercise inherited open pipes"
            );
            assert!(
                result.is_err(),
                "escaped output ownership must not be reported as successful drain"
            );
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "process timeout or completed-child drain must close owned pipes promptly"
            );
        }
    }

    #[test]
    fn native_process_capture_drains_both_streams_and_refuses_oversized_output() {
        let result = Execute {
            program: "python3".into(),
            arguments: vec![
                "-c".into(),
                "import sys; sys.stdout.write('stdout-end'); sys.stderr.write('stderr-end')".into(),
            ],
            environment: Vec::new(),
            timeout: Duration::from_secs(5),
        }
        .run()
        .unwrap()
        .expect("Python fixture executable is required");
        assert!(result.0.status.success());
        assert_eq!(result.0.stdout, b"stdout-end");
        assert_eq!(result.0.stderr, b"stderr-end");
        let result = Execute {
            program: "python3".into(),
            arguments: vec![
                "-c".into(),
                "import sys; sys.stdout.write('x' * (2 * 1024 * 1024))".into(),
            ],
            environment: Vec::new(),
            timeout: Duration::from_secs(5),
        }
        .run();
        assert!(result.is_err());
    }

    #[test]
    fn process_environment_is_scoped_to_the_requested_invocation() {
        let directory = tempfile::tempdir().unwrap();
        let inherited = std::env::var("GOBIN").unwrap_or_else(|_| "unconfigured".into());
        let destination = directory.path().join("installed-command");
        let result = Execute {
            program: "python3".into(),
            arguments: vec![
                "-c".into(),
                "import os, pathlib; pathlib.Path(os.environ['GOBIN']).write_bytes(b'scoped-install')".into(),
            ],
            environment: vec![("GOBIN".into(), destination.to_string_lossy().into_owned())],
            timeout: Duration::from_secs(5),
        }
        .run()
        .unwrap()
        .expect("Python fixture executable is required");
        assert!(result.0.status.success());
        assert_eq!(std::fs::read(destination).unwrap(), b"scoped-install");
        let result = Execute {
            program: "python3".into(),
            arguments: vec![
                "-c".into(),
                "import os, sys; sys.stdout.write(os.environ.get('GOBIN', 'unconfigured'))".into(),
            ],
            environment: Vec::new(),
            timeout: Duration::from_secs(5),
        }
        .run()
        .unwrap()
        .expect("Python fixture executable is required");
        assert_eq!(result.0.stdout, inherited.as_bytes());
    }
}
