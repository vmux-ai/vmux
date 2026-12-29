use std::error::Error;
use std::fmt;
use std::io;

use crate::DaemonBinary;
use crate::bundle::AppBundle;
use crate::platform::DetachedSpawnPrepared;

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

impl Backend {
    pub fn for_binary(binary: &DaemonBinary) -> Self {
        if AppBundle::try_from(binary.0.as_path()).is_ok() {
            Self::SmAppService
        } else {
            Self::Launchctl
        }
    }

    pub fn requires_registration(binary: &DaemonBinary, profile: &str) -> bool {
        profile == "release"
            && !vmux_profile::SessionEnvironment::requires_inherited_service_environment()
            && AppBundle::try_from(binary.0.as_path()).is_ok()
    }

    pub fn prepare_detached_spawn(binary: &DaemonBinary) {
        let _ = DetachedSpawnPrepared::from(binary);
    }

    pub fn registration_steps(&self) -> &'static [RegistrationStep] {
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
