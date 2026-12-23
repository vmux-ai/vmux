use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Output;

use bevy_ecs::prelude::Component;
use vmux_job::blocking::Lane;
use vmux_job::{CancelToken, Job};

use super::IoJob;
use crate::environment::Environment;
use crate::execution::Execution;

#[derive(Clone)]
pub(crate) struct Capture {
    pub(crate) root: PathBuf,
    pub(crate) environment: Environment,
    pub(crate) program: OsString,
    pub(crate) arguments: Vec<OsString>,
    pub(crate) input: Option<Vec<u8>>,
}

impl Capture {
    pub(crate) fn git(
        root: impl Into<PathBuf>,
        environment: &Environment,
        arguments: &[&str],
    ) -> Self {
        let mut environment = environment.clone();
        for key in vmux_job::process::GIT_ISOLATED_ENV_VARS {
            environment.remove(key);
        }
        environment.set("GIT_TERMINAL_PROMPT", "0");
        Self::process(root, &environment, "git", arguments)
    }

    pub(crate) fn process(
        root: impl Into<PathBuf>,
        environment: &Environment,
        program: &str,
        arguments: &[&str],
    ) -> Self {
        let mut values = Vec::new();
        for argument in arguments {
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

impl IoJob for Capture {
    type Data = Captured;
}

impl Job for Capture {
    type Output = Result<Captured, String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        let mut command = self.environment.command(self.program, &self.root);
        command.args(self.arguments);
        Execution::new(command)
            .with_cancel(cancel)
            .output_any(self.input.as_deref())
            .map(Captured)
            .map_err(|error| error.to_string())
    }
}

#[derive(Component, Clone)]
pub(crate) struct Captured(pub Output);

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
        std::str::from_utf8(&captured.0.stdout)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub(crate) struct ProbeCapture(pub Capture);

impl IoJob for ProbeCapture {
    type Data = ProbedCapture;
}

impl Job for ProbeCapture {
    type Output = Result<ProbedCapture, String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        Ok(ProbedCapture(
            self.0.run_with_cancel(cancel).map(|captured| captured.0),
        ))
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProbedCapture(pub Result<Output, String>);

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
                std::str::from_utf8(&output.stdout)
                    .map(Self)
                    .map_err(|error| error.to_string())
            }
            Err(error) => Err(error.clone()),
        }
    }
}
