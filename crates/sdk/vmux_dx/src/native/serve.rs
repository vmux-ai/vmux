use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::process::{Child, Stdio};

use super::Native;
use super::tailwind::NativeTailwind;
use crate::Result;
use crate::execution::Execution;
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::platform::{ProcessGroupConfigured, SignalGroupTerminated};
use crate::serve::ServePlan;
use crate::ts_codegen::TsRustSync;

struct ChildGuard {
    child: Child,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        let _ = SignalGroupTerminated::from(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) struct NativeServe<'a>(pub(crate) Native, pub(crate) &'a ServePlan);

impl TryFrom<NativeServe<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(NativeServe(native, plan): NativeServe<'_>) -> Result<Self> {
        native.env_set("VMUX_HOT_RELOAD", "1");
        let _tailwind_watcher = if let Some(tailwind) = &plan.tailwind {
            let runner = NativeTailwind(native.clone());
            let binary = runner.prepare()?;
            runner.compile(tailwind)?;
            if tailwind.target.input.is_file()
                && let Some(watch_args) = Option::<Vec<OsString>>::from(plan)
            {
                let mut watch_cmd = native.env_command(&binary, &tailwind.target.root);
                watch_cmd.args(&watch_args).stdin(Stdio::null());
                let _ = ProcessGroupConfigured::from(&mut watch_cmd);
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
            native.env_set("VMUX_BRIDGE_TOKEN", &frontend.bridge_token);
            native.env_set("VMUX_HOST_URL", &frontend.host_url);
            if let Some(codegen) = &frontend.codegen
                && ReadSymlinkMetadata::try_from(codegen.src.clone()).is_ok()
            {
                let _ = TsRustSync {
                    src: &codegen.src,
                    out: &codegen.out,
                }
                .write_if_changed();
                if let Ok(exe) = env::current_exe() {
                    let mut watch = native.env_command(&exe, &plan.work_dir);
                    watch
                        .args(["dx", "codegen", "--from-rust"])
                        .arg(&codegen.src)
                        .arg("--out")
                        .arg(&codegen.out)
                        .arg("--watch")
                        .stdin(Stdio::null());
                    let _ = ProcessGroupConfigured::from(&mut watch);
                    if let Ok(child) = watch.spawn() {
                        _codegen_watcher = Some(ChildGuard { child });
                    }
                }
            }
            if let Some((program, args)) = frontend.dev_command.split_first() {
                let mut dev = native.env_command(program, &frontend.dir);
                dev.args(args)
                    .env("VMUX_BRIDGE_TOKEN", &frontend.bridge_token)
                    .env("VMUX_HOST_URL", &frontend.host_url)
                    .env("VITE_VMUX_TOKEN", &frontend.bridge_token)
                    .env("VITE_VMUX_URL", &frontend.host_url)
                    .env("NEXT_PUBLIC_VMUX_TOKEN", &frontend.bridge_token)
                    .env("NEXT_PUBLIC_VMUX_URL", &frontend.host_url)
                    .stdin(Stdio::null());
                let _ = ProcessGroupConfigured::from(&mut dev);
                let child = dev.spawn()?;
                _frontend_dev = Some(ChildGuard { child });
                println!(
                    "Serving frontend at {} (Rust ECS host: {})",
                    frontend.url, frontend.host_url
                );
            }
        }

        let cargo = native.get("CARGO_BIN", "cargo");
        let mut command = native.env_command(cargo, &plan.work_dir);
        command.args(&plan.cargo_args);
        Execution::new(command).run()
    }
}
