use std::io::{self, Write};
use std::process::Command;

use vmux_job::Job;

use super::Native;
use super::tailwind::NativeTailwind;
use crate::Result;
use crate::bundle::BundlePlan;
use crate::execution::Execution;
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::ts_codegen::TsRustSync;

pub(crate) struct NativeBundle(pub(crate) Native);

impl NativeBundle {
    pub(crate) fn run(&self, plan: &BundlePlan) -> Result<()> {
        if let Some(frontend) = &plan.frontend {
            if let Some(codegen) = &frontend.codegen
                && ReadSymlinkMetadata(codegen.src.clone()).run().is_ok()
            {
                TsRustSync {
                    src: &codegen.src,
                    out: &codegen.out,
                }
                .write_if_changed()?;
            }
            if let Some((program, args)) = frontend.build_command.split_first() {
                let mut fe_build = self.0.env_command(program, &frontend.dir);
                fe_build.args(args);
                Execution::new(fe_build).run()?;
            }
            if ReadSymlinkMetadata(frontend.dist.clone()).run().is_err() {
                return Err(format!(
                    "Frontend build did not produce expected dist path '{}'",
                    frontend.dist.display()
                )
                .into());
            }
            self.0
                .env_set("VMUX_FRONTEND_DIST", frontend.dist.as_os_str());
        }

        if let Some(tailwind) = &plan.tailwind {
            let runner = NativeTailwind(self.0.clone());
            runner.prepare()?;
            runner.compile(tailwind)?;
        }

        let cargo = self.0.get("CARGO_BIN", "cargo");
        let mut build: Command = self.0.env_command(&cargo, &plan.work_dir);
        build.args(&plan.cargo_args);
        Execution::new(build).run()?;

        if let Some(packager_args) = &plan.packager_args {
            let mut packager: Command = self.0.env_command(&cargo, &plan.work_dir);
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
        if let Some(frontend) = &plan.frontend {
            writeln!(stdout, "Frontend dist: {}", frontend.dist.display())?;
        }
        Ok(())
    }
}
