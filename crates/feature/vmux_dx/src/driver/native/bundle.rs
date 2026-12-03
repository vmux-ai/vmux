use std::ffi::OsStr;
use std::io::{self, Write};
use std::process::Command;

use crate::Result;
use crate::bundle::BundlePlan;
use crate::execution::Execution;

use super::Native;

impl Native {
    pub fn bundle(&mut self, plan: &BundlePlan) -> Result<()> {
        if let Some(tailwind) = &plan.tailwind {
            self.prepare_tailwind()?;
            self.compile_tailwind(tailwind)?;
        }

        let cargo = self
            .environment
            .get("CARGO_BIN")
            .unwrap_or(OsStr::new("cargo"))
            .to_owned();
        let mut build: Command = self.environment.command(&cargo, &plan.work_dir);
        build.args(&plan.cargo_args);
        Execution::new(build).run()?;

        if let Some(packager_args) = &plan.packager_args {
            let mut packager: Command = self.environment.command(&cargo, &plan.work_dir);
            packager.args(packager_args);
            Execution::new(packager).run()?;
        }

        let profile = if plan.release { "release" } else { "debug" };
        let mut stdout = io::stdout().lock();
        writeln!(
            stdout,
            "Bundled {} ({}, {})",
            plan.summary_binary_name,
            plan.platform.label(),
            profile
        )?;
        if let Some(tailwind) = &plan.tailwind {
            writeln!(stdout, "Stylesheet: {}", tailwind.target.output.display())?;
        }
        Ok(())
    }
}
