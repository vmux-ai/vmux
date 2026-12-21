use std::process::{Child, Stdio};

use crate::Result;
use crate::driver::fs::DxFsIo;
use crate::execution::Execution;
use crate::platform::{DxPlatform, Host};
use crate::serve::ServePlan;
use crate::signals::SignalDriver;
use crate::ts_codegen::TsRustSync;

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
                watch_cmd.args(&watch_args).stdin(Stdio::null());
                Host::configure_process_group(&mut watch_cmd);
                let child = watch_cmd.spawn()?;
                Some(ChildGuard { child })
            } else {
                None
            }
        } else {
            None
        };

        let mut _codegen_watcher = None;
        let mut _frontend_dev = None;
        if let Some(frontend) = &plan.frontend {
            self.env_set("VMUX_BRIDGE_TOKEN", &frontend.bridge_token);
            self.env_set("VMUX_HOST_URL", &frontend.host_url);
            if let Some(codegen) = &frontend.codegen
                && DxFsIo::path_exists(&codegen.src)
            {
                let _ = TsRustSync {
                    src: &codegen.src,
                    out: &codegen.out,
                }
                .write_if_changed();
                if let Ok(exe) = std::env::current_exe() {
                    let mut watch = self.env_command(&exe, &plan.work_dir);
                    watch
                        .args(["dx", "codegen", "--from-rust"])
                        .arg(&codegen.src)
                        .arg("--out")
                        .arg(&codegen.out)
                        .arg("--watch")
                        .stdin(Stdio::null());
                    Host::configure_process_group(&mut watch);
                    if let Ok(child) = watch.spawn() {
                        _codegen_watcher = Some(ChildGuard { child });
                    }
                }
            }
            if let Some((program, args)) = frontend.dev_command.split_first() {
                let mut dev = self.env_command(program, &frontend.dir);
                dev.args(args)
                    .env("VMUX_BRIDGE_TOKEN", &frontend.bridge_token)
                    .env("VMUX_HOST_URL", &frontend.host_url)
                    .env("VITE_VMUX_TOKEN", &frontend.bridge_token)
                    .env("VITE_VMUX_URL", &frontend.host_url)
                    .env("NEXT_PUBLIC_VMUX_TOKEN", &frontend.bridge_token)
                    .env("NEXT_PUBLIC_VMUX_URL", &frontend.host_url)
                    .stdin(Stdio::null());
                Host::configure_process_group(&mut dev);
                let child = dev.spawn()?;
                _frontend_dev = Some(ChildGuard { child });
                println!(
                    "Serving frontend at {} (Rust ECS host: {})",
                    frontend.url, frontend.host_url
                );
            }
        }

        let cargo = self.get("CARGO_BIN", "cargo");
        let mut command = self.env_command(cargo, &plan.work_dir);
        command.args(&plan.cargo_args);
        Execution::new(command).run()
    }
}
