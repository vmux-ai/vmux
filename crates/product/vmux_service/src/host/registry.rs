use std::error::Error;
use std::fmt;
use std::io;

use vmux_profile::SessionEnvironment;

use crate::DaemonBinary;
use crate::bundle::AppBundle;

#[derive(Debug)]
pub enum Backend {
    SmAppService,
    Launchctl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationStep {
    CleanupLegacy,
    UnregisterMainApp,
    UnregisterEmbeddedAgent,
    RegisterEmbeddedAgent,
    KickstartEmbeddedAgent,
    EnsureLaunchAgent,
}

impl From<&DaemonBinary> for Backend {
    fn from(binary: &DaemonBinary) -> Self {
        if AppBundle::try_from(binary.0.as_path()).is_ok() {
            Self::SmAppService
        } else {
            Self::Launchctl
        }
    }
}

impl AsRef<[RegistrationStep]> for Backend {
    fn as_ref(&self) -> &[RegistrationStep] {
        match self {
            Self::SmAppService => &[
                RegistrationStep::CleanupLegacy,
                RegistrationStep::UnregisterMainApp,
                RegistrationStep::UnregisterEmbeddedAgent,
                RegistrationStep::RegisterEmbeddedAgent,
                RegistrationStep::KickstartEmbeddedAgent,
            ],
            Self::Launchctl => &[RegistrationStep::EnsureLaunchAgent],
        }
    }
}

pub type RequiresRegistrationFn<'a> = Box<dyn FnOnce(&str) -> bool + 'a>;

impl<'a> From<&'a Backend> for RequiresRegistrationFn<'a> {
    fn from(backend: &'a Backend) -> Self {
        Box::new(move |profile| {
            profile == "release"
                && !SessionEnvironment::requires_inherited_service_environment()
                && matches!(backend, Backend::SmAppService)
        })
    }
}

#[derive(Debug)]
pub enum SmError {
    NotEnabled,
    NotRegistered,
    RequiresApproval,
    Other(String),
}

impl fmt::Display for SmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotEnabled => write!(f, "SMAppService not enabled"),
            Self::NotRegistered => write!(f, "SMAppService not registered"),
            Self::RequiresApproval => write!(f, "SMAppService requires user approval"),
            Self::Other(s) => write!(f, "SMAppService: {s}"),
        }
    }
}

impl Error for SmError {}

#[derive(Debug)]
pub enum RegistrationError {
    Io(io::Error),
    SmAppService(SmError),
}

impl From<io::Error> for RegistrationError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<SmError> for RegistrationError {
    fn from(error: SmError) -> Self {
        Self::SmAppService(error)
    }
}
