use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use vmux_profile::ServicePaths;

use super::systemd_unit::{ServiceUnit, ServiceUnitSpec, SystemdUnitFile, SystemdUserDir};

pub(super) struct SystemdAgent {
    pub(super) profile: String,
}

impl Default for SystemdAgent {
    fn default() -> Self {
        Self::from(ServicePaths::build_profile())
    }
}

impl From<&str> for SystemdAgent {
    fn from(profile: &str) -> Self {
        Self {
            profile: profile.to_string(),
        }
    }
}

pub(super) struct SystemdInstalled(pub(super) PathBuf);

impl TryFrom<(&SystemdAgent, &Path)> for SystemdInstalled {
    type Error = io::Error;

    fn try_from((agent, binary_path): (&SystemdAgent, &Path)) -> io::Result<Self> {
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let spec = ServiceUnitSpec::for_profile(
            &agent.profile,
            binary_path,
            &ServicePaths::current().log(),
        );
        let unit = ServiceUnit::try_from(&spec)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let unit_path = SystemdUserDir::current()?.unit_path(&spec.unit_name);
        SystemdUnitFile::new(unit_path.clone()).reconcile(&unit)?;
        for args in [
            &["--user", "daemon-reload"][..],
            &["--user", "enable", "--now", &spec.unit_name][..],
        ] {
            let status = Command::new("systemctl").args(args).status()?;
            if !status.success() {
                tracing::warn!(?args, code = ?status.code(), "systemctl exited nonzero");
            }
        }
        Ok(Self(unit_path))
    }
}

pub(super) struct SystemdUninstalled(pub(super) PathBuf);

impl TryFrom<&SystemdAgent> for SystemdUninstalled {
    type Error = io::Error;

    fn try_from(agent: &SystemdAgent) -> io::Result<Self> {
        let unit_name = ServiceUnitSpec::unit_name_for_profile(&agent.profile);
        let unit_path = SystemdUserDir::current()?.unit_path(&unit_name);
        if unit_path.exists() {
            let disable_args = ["--user", "disable", "--now", &unit_name];
            if let Ok(status) = Command::new("systemctl").args(disable_args).status()
                && !status.success()
            {
                tracing::warn!(args = ?disable_args, code = ?status.code(), "systemctl exited nonzero");
            }
            SystemdUnitFile::new(unit_path.clone()).remove()?;
            let reload_args = ["--user", "daemon-reload"];
            if let Ok(status) = Command::new("systemctl").args(reload_args).status()
                && !status.success()
            {
                tracing::warn!(args = ?reload_args, code = ?status.code(), "systemctl exited nonzero");
            }
        }
        Ok(Self(unit_path))
    }
}

#[derive(Clone, Copy)]
pub(super) struct SystemdRunning;

impl TryFrom<(&SystemdAgent, &Path)> for SystemdRunning {
    type Error = io::Error;

    fn try_from((agent, binary_path): (&SystemdAgent, &Path)) -> io::Result<Self> {
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let spec = ServiceUnitSpec::for_profile(
            &agent.profile,
            binary_path,
            &ServicePaths::current().log(),
        );
        let unit = ServiceUnit::try_from(&spec)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let unit_path = SystemdUserDir::current()?.unit_path(&spec.unit_name);
        let rewrote = SystemdUnitFile::new(unit_path).reconcile(&unit)?;
        if rewrote {
            let args = ["--user", "daemon-reload"];
            let status = Command::new("systemctl").args(args).status()?;
            if !status.success() {
                tracing::warn!(?args, code = ?status.code(), "systemctl exited nonzero");
            }
        }
        let args = ["--user", "restart", &spec.unit_name];
        let status = Command::new("systemctl").args(args).status()?;
        if !status.success() {
            tracing::warn!(?args, code = ?status.code(), "systemctl exited nonzero");
        }
        Ok(Self)
    }
}

#[derive(Clone, Copy)]
pub(super) struct SystemdStopped;

impl TryFrom<&SystemdAgent> for SystemdStopped {
    type Error = io::Error;

    fn try_from(agent: &SystemdAgent) -> io::Result<Self> {
        let unit_name = ServiceUnitSpec::unit_name_for_profile(&agent.profile);
        let unit_path = SystemdUserDir::current()?.unit_path(&unit_name);
        if unit_path.exists() {
            let args = ["--user", "stop", &unit_name];
            let status = Command::new("systemctl").args(args).status()?;
            if !status.success() {
                tracing::warn!(?args, code = ?status.code(), "systemctl exited nonzero");
            }
        }
        Ok(Self)
    }
}
