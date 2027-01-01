use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::process::{Child, Command, Stdio};

use super::Native;
use super::tailwind::NativeTailwind;
use crate::Result;
use crate::environment::{CommandSpec, EnvVar};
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
        let lock_env = || native.environment.lock().unwrap_or_else(|p| p.into_inner());
        lock_env()
            .values
            .insert(("VMUX_HOT_RELOAD").into(), ("1").into());
        let _tailwind_watcher = if let Some(tailwind) = &plan.tailwind {
            let runner = NativeTailwind(native.clone());
            let binary = OsString::try_from(&runner)?;
            NativeTailwind::try_from((&native, tailwind))?;
            if tailwind.target.input.is_file()
                && let Some(watch_args) = Option::<Vec<OsString>>::from(plan)
            {
                let mut watch_cmd =
                    Command::from(CommandSpec(&*lock_env(), &binary, &tailwind.target.root));
                watch_cmd.args(&watch_args).stdin(Stdio::null());
                let _ = ProcessGroupConfigured::from(&mut watch_cmd);
                Some(ChildGuard {
                    child: watch_cmd.spawn()?,
                })
            } else {
                None
            }
        } else {
            None
        };

        let mut _codegen_watcher = None;
        let mut _frontend_dev = None;
        if let Some(frontend) = &plan.frontend {
            {
                let mut env = lock_env();
                env.values.insert(
                    ("VMUX_BRIDGE_TOKEN").into(),
                    (&frontend.bridge_token).into(),
                );
                env.values
                    .insert(("VMUX_HOST_URL").into(), (&frontend.host_url).into());
            }
            if let Some(codegen) = &frontend.codegen
                && ReadSymlinkMetadata::try_from(codegen.src.clone()).is_ok()
            {
                let _ = usize::try_from(&TsRustSync {
                    src: &codegen.src,
                    out: &codegen.out,
                });
                if let Ok(exe) = env::current_exe() {
                    let mut watch = Command::from(CommandSpec(&*lock_env(), &exe, &plan.work_dir));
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
                let mut dev = Command::from(CommandSpec(&*lock_env(), program, &frontend.dir));
                dev.args(args)
                    .env("VMUX_BRIDGE_TOKEN", &frontend.bridge_token)
                    .env("VMUX_HOST_URL", &frontend.host_url)
                    .env("VITE_VMUX_TOKEN", &frontend.bridge_token)
                    .env("VITE_VMUX_URL", &frontend.host_url)
                    .env("NEXT_PUBLIC_VMUX_TOKEN", &frontend.bridge_token)
                    .env("NEXT_PUBLIC_VMUX_URL", &frontend.host_url)
                    .stdin(Stdio::null());
                let _ = ProcessGroupConfigured::from(&mut dev);
                _frontend_dev = Some(ChildGuard {
                    child: dev.spawn()?,
                });
                println!(
                    "Serving frontend at {} (Rust ECS host: {})",
                    frontend.url, frontend.host_url
                );
            }
        }

        let mut command = {
            let env = lock_env();
            let cargo = EnvVar::from((&*env, "CARGO_BIN"))
                .0
                .map(OsStr::to_os_string)
                .unwrap_or_else(|| OsString::from("cargo"));
            Command::from(CommandSpec(&*env, cargo, &plan.work_dir))
        };
        command.args(&plan.cargo_args);
        <()>::try_from(Execution::from(command))
    }
}
