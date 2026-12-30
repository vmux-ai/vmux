#[cfg(any(feature = "host", feature = "service"))]
use std::path::Path;
#[cfg(feature = "host")]
use std::str;

#[cfg(feature = "host")]
use vmux_profile::{CredentialStore, CredentialValue, CredentialWritten, Profile};

#[cfg(feature = "service")]
use super::TerminalSandboxSpec;
#[cfg(feature = "service")]
use super::seatbelt::SeatbeltProfile;
#[cfg(feature = "host")]
use super::{CredentialPresence, CredentialRead, CredentialStorageSupport, CredentialWrite};
#[cfg(feature = "service")]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped};

#[cfg(feature = "service")]
impl TryFrom<TerminalSandboxSpec<'_>> for SandboxWrapped {
    type Error = SandboxFailure;

    fn try_from(spec: TerminalSandboxSpec<'_>) -> Result<Self, SandboxFailure> {
        if !Path::new(SeatbeltProfile::BINARY).is_file() {
            return Err(SandboxFailure::ApplyFailed(format!(
                "{} not found",
                SeatbeltProfile::BINARY
            )));
        }
        let profile = SeatbeltProfile(spec.writable_roots);
        let mut args = Vec::with_capacity(spec.writable_roots.len() * 2 + spec.args.len() + 4);
        args.push("-p".to_string());
        args.push(String::from(&profile));
        for (index, root) in spec.writable_roots.iter().enumerate() {
            args.push("-D".to_string());
            args.push(format!("WRITABLE_ROOT_{index}={}", root.to_string_lossy()));
        }
        args.push("--".to_string());
        args.push(spec.command);
        args.extend(spec.args);
        Ok(Self {
            command: SeatbeltProfile::BINARY.to_string(),
            args,
        })
    }
}

#[cfg(feature = "host")]
impl From<()> for CredentialStorageSupport {
    fn from((): ()) -> Self {
        Self(true)
    }
}

#[cfg(feature = "host")]
impl From<&str> for CredentialPresence {
    fn from(variable: &str) -> Self {
        let store = CredentialStore::from("acp");
        Self(matches!(
            CredentialValue::try_from((&store, variable)),
            Ok(CredentialValue(Some(key))) if !key.is_empty()
        ))
    }
}

#[cfg(feature = "host")]
impl TryFrom<(&Path, &str)> for CredentialRead {
    type Error = String;

    fn try_from((application_data, variable): (&Path, &str)) -> Result<Self, String> {
        let store =
            CredentialStore::from((Profile::current(), application_data.to_path_buf(), "acp"));
        match CredentialValue::try_from((&store, variable))
            .map_err(|error| error.to_string())?
            .0
        {
            Some(value) => Ok(Self(str::from_utf8(&value).ok().map(str::to_owned))),
            None => Ok(Self(None)),
        }
    }
}

#[cfg(feature = "host")]
impl TryFrom<(&str, &[u8])> for CredentialWrite {
    type Error = String;

    fn try_from((variable, value): (&str, &[u8])) -> Result<Self, String> {
        let store = CredentialStore::from("acp");
        CredentialWritten::try_from((&store, variable, value))
            .map(|_| Self(()))
            .map_err(|error| error.to_string())
    }
}
