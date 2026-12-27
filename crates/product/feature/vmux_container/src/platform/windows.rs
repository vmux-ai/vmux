use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use bevy_app::{App, Plugin};

use super::runtime_discovery::{
    RuntimeTransport, Win32PipePath, WindowsRuntimeCandidates, WindowsRuntimeEnv,
};
use super::{
    ContainerEnvConfig, DiscoveredContainerRuntime, RegularLogOpenFlags, RuntimeCommandConfigured,
};
#[cfg(feature = "ui")]
use crate::ui::VmPage;
#[cfg(feature = "ui")]
use crate::ui::explorer::{HttpPage, SqlPage};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const ERROR_SEM_TIMEOUT: u32 = 121;
const ERROR_PIPE_BUSY: u32 = 231;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;
    fn GetLastError() -> u32;
}

struct NamedPipeProbe(bool);

impl From<&str> for NamedPipeProbe {
    fn from(endpoint: &str) -> Self {
        let wide = Win32PipePath::from(endpoint).0;
        if wide.len() <= 1 {
            return Self(false);
        }
        let ok = unsafe { WaitNamedPipeW(wide.as_ptr(), 1) };
        if ok != 0 {
            return Self(true);
        }
        let err = unsafe { GetLastError() };
        Self(matches!(err, ERROR_SEM_TIMEOUT | ERROR_PIPE_BUSY))
    }
}

struct WslCliProbe(bool);

impl From<&str> for WslCliProbe {
    fn from(cli: &str) -> Self {
        let mut command = Command::new(cli);
        command
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        Self(command.status().is_ok_and(|status| status.success()))
    }
}

pub(crate) const SUPPORTS_CONTAINER_VM: bool = false;

pub(crate) struct PlatformContainerUiPlugin {
    pub(crate) vm: bool,
    pub(crate) explorer: bool,
}

impl Plugin for PlatformContainerUiPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        #[cfg(feature = "ui")]
        {
            if self.vm {
                app.add_plugins(VmPage::plugin());
            }
            if self.explorer {
                app.add_plugins((HttpPage::plugin(), SqlPage::plugin()));
            }
        }
        #[cfg(not(feature = "ui"))]
        let _ = (app, self.vm, self.explorer);
    }
}

impl From<&mut OpenOptions> for RegularLogOpenFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        Self(())
    }
}

impl From<&ContainerEnvConfig> for DiscoveredContainerRuntime {
    fn from(env_config: &ContainerEnvConfig) -> Self {
        let env = WindowsRuntimeEnv {
            docker_host: env_config.docker_host.clone(),
            user_profile: env_config.user_profile.clone(),
            local_app_data: env_config.local_app_data.clone(),
        };
        for candidate in WindowsRuntimeCandidates::from(&env).0 {
            let reachable = match candidate.transport {
                RuntimeTransport::Tcp => true,
                RuntimeTransport::NamedPipe => NamedPipeProbe::from(candidate.endpoint.as_str()).0,
                RuntimeTransport::UnixSocket => Path::new(&candidate.endpoint).exists(),
                RuntimeTransport::CliBridge => candidate
                    .cli
                    .as_deref()
                    .is_some_and(|cli| WslCliProbe::from(cli).0),
            };
            if reachable {
                return Self(Some(candidate));
            }
        }
        Self(None)
    }
}

impl From<&mut Command> for RuntimeCommandConfigured {
    fn from(command: &mut Command) -> Self {
        command.creation_flags(CREATE_NO_WINDOW);
        Self(())
    }
}
