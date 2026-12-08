use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Output;

use bevy_ecs::prelude::Component;
use vmux_job::Job;
use vmux_job::blocking::Lane;

use crate::environment::Environment;
use crate::execution::Execution;

use crate::ci::io::IoJob;

#[derive(Clone)]
pub(crate) struct Capture {
    pub(crate) root: PathBuf,
    pub(crate) environment: Environment,
    pub(crate) program: OsString,
    pub(crate) arguments: Vec<OsString>,
    pub(crate) input: Option<Vec<u8>>,
}

impl IoJob for Capture {
    type Data = Captured;
}

impl Job for Capture {
    type Output = Result<Captured, String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let mut command = self.environment.command(self.program, &self.root);
        command.args(self.arguments);
        Execution::new(command)
            .output_any(self.input.as_deref())
            .map(Captured)
            .map_err(|error| error.to_string())
    }
}

#[derive(Component, Clone)]
pub(crate) struct Captured(pub Output);

pub(crate) struct CapturedText<'a>(pub(crate) &'a Captured);

impl<'a> CapturedText<'a> {
    pub(crate) fn text(self) -> Result<&'a str, String> {
        if !self.0.0.status.success() {
            return Err(format!(
                "CI subprocess failed: {}",
                String::from_utf8_lossy(&self.0.0.stderr)
            ));
        }
        std::str::from_utf8(&self.0.0.stdout).map_err(|error| error.to_string())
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

    fn run(self) -> Self::Output {
        Ok(ProbedCapture(self.0.run().map(|captured| captured.0)))
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProbedCapture(pub Result<Output, String>);

pub(crate) struct ProbedText<'a>(pub(crate) &'a ProbedCapture);

impl<'a> ProbedText<'a> {
    pub(crate) fn text(self) -> Result<&'a str, String> {
        match &self.0.0 {
            Ok(output) => {
                if !output.status.success() {
                    return Err(format!(
                        "CI subprocess failed: {}",
                        String::from_utf8_lossy(&output.stderr)
                    ));
                }
                std::str::from_utf8(&output.stdout).map_err(|error| error.to_string())
            }
            Err(error) => Err(error.clone()),
        }
    }
}
