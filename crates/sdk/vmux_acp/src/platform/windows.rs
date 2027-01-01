use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use vmux_path::EnvText;

use super::{AgentCommand, AgentProcessGroup, PathSeparator, TerminalSandboxSpec};
use crate::executable::{
    PathExtList, WindowsCommandSpec, WindowsExecutableLookup, WindowsInvocation,
};
use crate::transport::sandbox::{SandboxFailure, SandboxWrapped};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl From<()> for PathSeparator {
    fn from((): ()) -> Self {
        Self(';')
    }
}

impl From<&mut Command> for AgentProcessGroup {
    fn from(command: &mut Command) -> Self {
        command.creation_flags(CREATE_NO_WINDOW);
        Self(())
    }
}

impl From<(&str, &[String], &[(String, String)])> for AgentCommand {
    fn from((program, args, env): (&str, &[String], &[(String, String)])) -> Self {
        let path_env = env
            .iter()
            .rev()
            .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
            .map(|(_, value)| value.clone())
            .or_else(|| {
                Option::<OsString>::from(vmux_path::SystemPathEnv)
                    .map(|value| value.to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        let pathext = env
            .iter()
            .rev()
            .find(|(key, _)| key.eq_ignore_ascii_case("PATHEXT"))
            .map(|(_, value)| PathExtList::from(value.as_str()))
            .unwrap_or_else(|| PathExtList::from(EnvText::from("PATHEXT").0.as_deref()));
        let resolved = Option::<PathBuf>::from(&WindowsExecutableLookup {
            command: program.to_string(),
            path_env,
            pathext,
        })
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| program.to_string());
        let invocation = WindowsInvocation::try_from(WindowsCommandSpec {
            program: resolved.clone(),
            args: args.to_vec(),
        });
        let mut command = match invocation {
            Ok(plan) if plan.uses_cmd_wrapper => {
                let mut cmd = Command::new(&plan.program);
                cmd.args(["/d", "/s", "/c"]);
                if let Some(raw_line) = &plan.raw_cmd_line {
                    cmd.raw_arg(raw_line);
                }
                cmd
            }
            Ok(plan) => {
                let mut cmd = Command::new(&plan.program);
                cmd.args(&plan.args);
                cmd
            }
            Err(_) => {
                let mut cmd = Command::new(&resolved);
                cmd.args(args);
                cmd
            }
        };
        command.creation_flags(CREATE_NO_WINDOW);
        Self(command)
    }
}

impl TryFrom<TerminalSandboxSpec<'_>> for SandboxWrapped {
    type Error = SandboxFailure;

    fn try_from(spec: TerminalSandboxSpec<'_>) -> Result<Self, SandboxFailure> {
        let _ = spec.writable_roots;
        Ok(Self {
            command: spec.command,
            args: spec.args,
        })
    }
}
