use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use vmux_profile::ServicePaths;

use super::systemd_unit::{ServiceUnit, ServiceUnitSpec, SystemdUnitFile, SystemdUserDir};

pub(super) struct SystemdAgent {
    profile: String,
}

impl SystemdAgent {
    pub(super) fn current() -> Self {
        Self::for_profile(ServicePaths::build_profile())
    }

    pub(super) fn for_profile(profile: impl Into<String>) -> Self {
        Self {
            profile: profile.into(),
        }
    }

    pub(super) fn install(&self, binary_path: &Path) -> io::Result<PathBuf> {
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let spec = ServiceUnitSpec::for_profile(
            &self.profile,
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
        Ok(unit_path)
    }

    pub(super) fn uninstall(&self) -> io::Result<PathBuf> {
        let unit_name = ServiceUnitSpec::unit_name_for_profile(&self.profile);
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
        Ok(unit_path)
    }

    pub(super) fn ensure_running(&self, binary_path: &Path) -> io::Result<()> {
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let spec = ServiceUnitSpec::for_profile(
            &self.profile,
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
        Ok(())
    }

    pub(super) fn stop(&self) -> io::Result<()> {
        let unit_name = ServiceUnitSpec::unit_name_for_profile(&self.profile);
        let unit_path = SystemdUserDir::current()?.unit_path(&unit_name);
        if unit_path.exists() {
            let args = ["--user", "stop", &unit_name];
            let status = Command::new("systemctl").args(args).status()?;
            if !status.success() {
                tracing::warn!(?args, code = ?status.code(), "systemctl exited nonzero");
            }
        }
        Ok(())
    }
}
