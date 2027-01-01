use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::str;

use bevy_ecs::prelude::Component;
use vmux_job::CancelToken;
use vmux_job::process::GIT_ISOLATED_ENV_VARS;

use super::Payload;
use crate::environment::{CommandSpec, Environment};
use crate::execution::Execution;

#[derive(Component, Clone)]
pub(crate) struct Capture {
    pub(crate) root: PathBuf,
    pub(crate) environment: Environment,
    pub(crate) program: OsString,
    pub(crate) arguments: Vec<OsString>,
    pub(crate) input: Option<Vec<u8>>,
}

impl<'a, R: Into<PathBuf>, A: AsRef<[&'a str]>> From<(R, &Environment, A)> for Capture {
    fn from((root, environment, arguments): (R, &Environment, A)) -> Self {
        let mut environment = environment.clone();
        for key in GIT_ISOLATED_ENV_VARS {
            environment.values.remove(OsStr::new(key));
        }
        environment
            .values
            .insert(("GIT_TERMINAL_PROMPT").into(), ("0").into());
        Self::from((root, &environment, "git", arguments))
    }
}

impl<'a, R: Into<PathBuf>, A: AsRef<[&'a str]>> From<(R, &Environment, &str, A)> for Capture {
    fn from((root, environment, program, arguments): (R, &Environment, &str, A)) -> Self {
        let mut values = Vec::new();
        for argument in arguments.as_ref() {
            values.push(OsString::from(argument));
        }
        Self {
            root: root.into(),
            environment: environment.clone(),
            program: program.into(),
            arguments: values,
            input: None,
        }
    }
}

impl TryFrom<(Capture, CancelToken)> for Payload<Output> {
    type Error = String;

    fn try_from((job, cancel): (Capture, CancelToken)) -> Result<Self, String> {
        let mut command = Command::from(CommandSpec(&job.environment, job.program, &job.root));
        command.args(job.arguments);
        Output::try_from(Execution::from((
            command,
            &cancel,
            job.input.as_deref(),
            false,
        )))
        .map(Self)
        .map_err(|error| error.to_string())
    }
}

#[derive(Component, Clone)]
pub(crate) struct Captured(pub Output);

impl From<Output> for Captured {
    fn from(output: Output) -> Self {
        Self(output)
    }
}

pub(crate) struct CapturedText<'a>(pub(crate) &'a str);

impl<'a> TryFrom<&'a Captured> for CapturedText<'a> {
    type Error = String;

    fn try_from(captured: &'a Captured) -> Result<Self, String> {
        if !captured.0.status.success() {
            return Err(format!(
                "CI subprocess failed: {}",
                String::from_utf8_lossy(&captured.0.stderr)
            ));
        }
        str::from_utf8(&captured.0.stdout)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProbeCapture {
    pub(crate) root: PathBuf,
    pub(crate) environment: Environment,
    pub(crate) program: OsString,
    pub(crate) arguments: Vec<OsString>,
    pub(crate) input: Option<Vec<u8>>,
}

impl From<Capture> for ProbeCapture {
    fn from(capture: Capture) -> Self {
        Self {
            root: capture.root,
            environment: capture.environment,
            program: capture.program,
            arguments: capture.arguments,
            input: capture.input,
        }
    }
}

impl From<ProbeCapture> for Capture {
    fn from(probe: ProbeCapture) -> Self {
        Self {
            root: probe.root,
            environment: probe.environment,
            program: probe.program,
            arguments: probe.arguments,
            input: probe.input,
        }
    }
}

impl TryFrom<(ProbeCapture, CancelToken)> for Payload<Result<Output, String>> {
    type Error = String;

    fn try_from((job, cancel): (ProbeCapture, CancelToken)) -> Result<Self, String> {
        Ok(Self(
            Payload::<Output>::try_from((Capture::from(job), cancel)).map(|value| value.0),
        ))
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProbedCapture(pub Result<Output, String>);

impl From<Result<Output, String>> for ProbedCapture {
    fn from(output: Result<Output, String>) -> Self {
        Self(output)
    }
}

pub(crate) struct ProbedText<'a>(pub(crate) &'a str);

impl<'a> TryFrom<&'a ProbedCapture> for ProbedText<'a> {
    type Error = String;

    fn try_from(captured: &'a ProbedCapture) -> Result<Self, String> {
        match &captured.0 {
            Ok(output) => {
                if !output.status.success() {
                    return Err(format!(
                        "CI subprocess failed: {}",
                        String::from_utf8_lossy(&output.stderr)
                    ));
                }
                str::from_utf8(&output.stdout)
                    .map(Self)
                    .map_err(|error| error.to_string())
            }
            Err(error) => Err(error.clone()),
        }
    }
}
