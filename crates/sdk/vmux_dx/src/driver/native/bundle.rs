use std::io::{self, Write};
use std::process::Command;

use crate::Result;
use crate::bundle::BundlePlan;
use crate::driver::fs::DxFsIo;
use crate::execution::Execution;
use crate::ts_codegen::TsRustSync;

use super::Native;

impl Native {
    pub fn bundle(&self, plan: &BundlePlan) -> Result<()> {
        if let Some(frontend) = &plan.frontend {
            if let Some(codegen) = &frontend.codegen
                && DxFsIo::path_exists(&codegen.src)
            {
                TsRustSync {
                    src: &codegen.src,
                    out: &codegen.out,
                }
                .write_if_changed()?;
            }
            if let Some((program, args)) = frontend.build_command.split_first() {
                let mut fe_build = self.env_command(program, &frontend.dir);
                fe_build.args(args);
                Execution::new(fe_build).run()?;
            }
            if !DxFsIo::path_exists(&frontend.dist) {
                return Err(format!(
                    "Frontend build did not produce expected dist path '{}'",
                    frontend.dist.display()
                )
                .into());
            }
            self.env_set("VMUX_FRONTEND_DIST", frontend.dist.as_os_str());
        }

        if let Some(tailwind) = &plan.tailwind {
            self.prepare_tailwind()?;
            self.compile_tailwind(tailwind)?;
        }

        let cargo = self.get("CARGO_BIN", "cargo");
        let mut build: Command = self.env_command(&cargo, &plan.work_dir);
        build.args(&plan.cargo_args);
        Execution::new(build).run()?;

        if let Some(packager_args) = &plan.packager_args {
            let mut packager: Command = self.env_command(&cargo, &plan.work_dir);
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
