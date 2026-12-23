use std::fmt;
use std::path::PathBuf;
use zeroize::Zeroizing;

use crate::platform::{Platform, ProfilePlatform};
use crate::safe_storage::{SafeStorage, SafeStorageContext, SafeStorageError, SafeStorageName};

#[derive(Debug)]
pub enum AccountCredentialsError {
    SafeStorage(SafeStorageError),
    InvalidDeviceKeyLength,
    InvalidPath,
    SymlinkDirectory,
    InvalidEnvelopeFile,
    InvalidLockFile,
    UnsupportedPlatform,
    Io(String),
}

impl fmt::Display for AccountCredentialsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SafeStorage(error) => error.fmt(formatter),
            Self::InvalidDeviceKeyLength => formatter.write_str("invalid account device key"),
            Self::InvalidPath => formatter.write_str("invalid credential path"),
            Self::SymlinkDirectory => {
                formatter.write_str("credential directory must not be a symlink")
            }
            Self::InvalidEnvelopeFile => {
                formatter.write_str("invalid encrypted account credential file")
            }
            Self::InvalidLockFile => formatter.write_str("invalid credential lock file"),
            Self::UnsupportedPlatform => {
                formatter.write_str("account credentials are not supported on this platform")
            }
            Self::Io(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for AccountCredentialsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SafeStorage(error) => Some(error),
            _ => None,
        }
    }
}

impl From<SafeStorageError> for AccountCredentialsError {
    fn from(error: SafeStorageError) -> Self {
        Self::SafeStorage(error)
    }
}

impl From<std::io::Error> for AccountCredentialsError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

pub struct AccountCredentials {
    context: SafeStorageContext,
    scope: String,
}

impl AccountCredentials {
    pub fn at(data: PathBuf, scope: String) -> Self {
        Self {
            context: SafeStorageContext::at(data),
            scope,
        }
    }

    pub fn load_existing(&self) -> Result<Option<Zeroizing<Vec<u8>>>, AccountCredentialsError> {
        self.context.require_desktop_process()?;
        let name = SafeStorageName::of(&self.scope);
        let file = self
            .context
            .protected_file(PathBuf::from("account").join(format!("{name}.bin")));
        let Some(envelope) =
            Platform::read_existing_account_envelope(self.context.directory(), file.path())?
        else {
            return Ok(None);
        };
        let opened = SafeStorage::open_account_silent(&self.context, &self.scope, &envelope)?;
        let Some(bytes) = opened else {
            return Ok(None);
        };
        if bytes.len() != 48 {
            return Err(AccountCredentialsError::InvalidDeviceKeyLength);
        }
        Ok(Some(bytes))
    }

    pub fn load_or_create(
        &self,
        proposed: &[u8],
    ) -> Result<(Zeroizing<Vec<u8>>, bool), AccountCredentialsError> {
        self.context.require_desktop_process()?;
        if proposed.len() != 48 {
            return Err(AccountCredentialsError::InvalidDeviceKeyLength);
        }
        let name = SafeStorageName::of(&self.scope);
        let file = self
            .context
            .protected_file(PathBuf::from("account").join(format!("{name}.bin")));
        let lock = self
            .context
            .protected_file(PathBuf::from("account").join(format!("{name}.lock")));
        let _held = Platform::acquire_account_lock(self.context.directory(), lock.path())?;
        if let Some(envelope) =
            Platform::read_existing_account_envelope(self.context.directory(), file.path())?
        {
            let bytes = SafeStorage::open_account(&self.context, &self.scope, &envelope)?;
            if bytes.len() != 48 {
                return Err(AccountCredentialsError::InvalidDeviceKeyLength);
            }
            return Ok((bytes, true));
        }
        let encrypted = SafeStorage::seal_account(&self.context, &self.scope, proposed)?;
        file.write(&encrypted)?;
        Ok((Zeroizing::new(proposed.to_vec()), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_enrollment_is_read_without_creating_a_directory_or_key() {
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path().join("absent");
        let credentials = AccountCredentials {
            context: SafeStorageContext::for_environment(data.clone(), true),
            scope: "existing-only".into(),
        };
        assert!(credentials.load_existing().unwrap().is_none());
        assert!(!data.exists());
    }

    #[test]
    fn existing_enrollment_decrypts_without_replacing_its_envelope_and_corruption_is_preserved() {
        let directory = tempfile::tempdir().unwrap();
        let credentials = AccountCredentials {
            context: SafeStorageContext::for_environment(directory.path().to_path_buf(), true),
            scope: "existing-only".into(),
        };
        let mut proposed = Zeroizing::new([0u8; 48]);
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), proposed.as_mut())
            .unwrap();
        credentials.load_or_create(proposed.as_ref()).unwrap();
        let file = credentials.context.protected_file(
            PathBuf::from("account").join(format!("{}.bin", SafeStorageName::of("existing-only"))),
        );
        let before = std::fs::read(file.path()).unwrap();
        assert_eq!(
            &*credentials.load_existing().unwrap().unwrap(),
            proposed.as_ref()
        );
        assert_eq!(std::fs::read(file.path()).unwrap(), before);
        std::fs::write(file.path(), b"corrupt envelope").unwrap();
        assert!(credentials.load_existing().is_err());
        assert_eq!(std::fs::read(file.path()).unwrap(), b"corrupt envelope");
    }
}
