use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};

use crate::Result;
use crate::execution::Execution;
use crate::serve::ServePlan;
use crate::signals::Signals;

use super::Native;

struct ChildGuard {
    child: Child,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        Signals::terminate_group(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Native {
    pub fn serve(&mut self, plan: &ServePlan) -> Result<()> {
        self.environment.set("VMUX_HOT_RELOAD", "1");
        let _tailwind_watcher = if let Some(tailwind) = &plan.tailwind {
            let binary = self.prepare_tailwind()?;
            self.compile_tailwind(tailwind)?;
            if tailwind.target.input.is_file()
                && let Some(watch_args) = plan.tailwind_watch_args()
            {
                let mut watch_cmd = self.environment.command(&binary, &tailwind.target.root);
                watch_cmd
                    .args(&watch_args)
                    .stdin(Stdio::null())
                    .process_group(0);
                let child = watch_cmd.spawn()?;
                Some(ChildGuard { child })
            } else {
                None
            }
        } else {
            None
        };

        let cargo = self
            .environment
            .get("CARGO_BIN")
            .unwrap_or(OsStr::new("cargo"))
            .to_owned();
        let mut command = self.environment.command(cargo, &plan.work_dir);
        command.args(&plan.cargo_args);
        Execution::new(command).run()
    }
}
