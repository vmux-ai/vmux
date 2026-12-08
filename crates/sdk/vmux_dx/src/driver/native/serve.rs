use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};

use crate::Result;
use crate::execution::Execution;
use crate::serve::ServePlan;
use crate::signals::SignalDriver;

use super::Native;

struct ChildGuard {
    child: Child,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        SignalDriver::terminate_group(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Native {
    pub fn serve(&self, plan: &ServePlan) -> Result<()> {
        self.env_set("VMUX_HOT_RELOAD", "1");
        let _tailwind_watcher = if let Some(tailwind) = &plan.tailwind {
            let binary = self.prepare_tailwind()?;
            self.compile_tailwind(tailwind)?;
            if tailwind.target.input.is_file()
                && let Some(watch_args) = plan.tailwind_watch_args()
            {
                let mut watch_cmd = self.env_command(&binary, &tailwind.target.root);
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

        let cargo = self.get("CARGO_BIN", "cargo");
        let mut command = self.env_command(cargo, &plan.work_dir);
        command.args(&plan.cargo_args);
        Execution::new(command).run()
    }
}
