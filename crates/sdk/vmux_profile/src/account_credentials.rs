use std::error::Error;
use std::path::PathBuf;
use std::{fmt, io};
use zeroize::Zeroizing;

use crate::platform::{AccountLock, ExistingAccountEnvelope};
use crate::safe_storage::{
    OpenedAccount, ProtectedFile, ProtectedFileSaved, ResolvedRootKey, SafeStorageCipher,
    SafeStorageContext, SafeStorageError, SafeStorageName, SealedAccount, SilentRootKey,
};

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

impl Error for AccountCredentialsError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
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

impl From<io::Error> for AccountCredentialsError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

pub struct AccountCredentials {
    context: SafeStorageContext,
    scope: String,
}

impl From<(PathBuf, String)> for AccountCredentials {
    fn from((data, scope): (PathBuf, String)) -> Self {
        Self {
            context: SafeStorageContext::from(data),
            scope,
        }
    }
}

impl TryFrom<&AccountCredentials> for Option<Zeroizing<Vec<u8>>> {
    type Error = AccountCredentialsError;

    fn try_from(credentials: &AccountCredentials) -> Result<Self, Self::Error> {
        <()>::try_from(&credentials.context)?;
        let name = SafeStorageName::of(&credentials.scope);
        let file = ProtectedFile::from((
            &credentials.context,
            PathBuf::from("account").join(format!("{name}.bin")),
        ));
        let Some(envelope) =
            ExistingAccountEnvelope::try_from((credentials.context.as_ref(), file.as_ref()))?.0
        else {
            return Ok(None);
        };
        let Some(root) = SilentRootKey::try_from(&credentials.context)?.0 else {
            return Ok(None);
        };
        let cipher = SafeStorageCipher::from(root);
        let bytes =
            OpenedAccount::try_from((&cipher, credentials.scope.as_str(), envelope.as_slice()))?.0;
        if bytes.len() != 48 {
            return Err(AccountCredentialsError::InvalidDeviceKeyLength);
        }
        Ok(Some(bytes))
    }
}

impl AccountCredentials {
    pub fn load_or_create(
        &self,
        proposed: &[u8],
    ) -> Result<(Zeroizing<Vec<u8>>, bool), AccountCredentialsError> {
        <()>::try_from(&self.context)?;
        if proposed.len() != 48 {
            return Err(AccountCredentialsError::InvalidDeviceKeyLength);
        }
        let name = SafeStorageName::of(&self.scope);
        let file = ProtectedFile::from((
            &self.context,
            PathBuf::from("account").join(format!("{name}.bin")),
        ));
        let lock = ProtectedFile::from((
            &self.context,
            PathBuf::from("account").join(format!("{name}.lock")),
        ));
        let _held = AccountLock::try_from((self.context.as_ref(), lock.as_ref()))?.0;
        if let Some(envelope) =
            ExistingAccountEnvelope::try_from((self.context.as_ref(), file.as_ref()))?.0
        {
            let cipher =
                SafeStorageCipher::from(ResolvedRootKey::try_from((&self.context, false))?.0);
            let bytes =
                OpenedAccount::try_from((&cipher, self.scope.as_str(), envelope.as_slice()))?.0;
            if bytes.len() != 48 {
                return Err(AccountCredentialsError::InvalidDeviceKeyLength);
            }
            return Ok((bytes, true));
        }
        let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((&self.context, true))?.0);
        let encrypted = SealedAccount::try_from((&cipher, self.scope.as_str(), proposed))?.0;
        let _ = ProtectedFileSaved::try_from((&file, encrypted.as_slice()))?;
        Ok((Zeroizing::new(proposed.to_vec()), false))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use ring::rand::{SecureRandom, SystemRandom};

    use super::*;

    #[test]
    fn missing_enrollment_is_read_without_creating_a_directory_or_key() {
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path().join("absent");
        let credentials = AccountCredentials {
            context: SafeStorageContext::from((data.clone(), true)),
            scope: "existing-only".into(),
        };
        assert!(
            Option::<Zeroizing<Vec<u8>>>::try_from(&credentials)
                .unwrap()
                .is_none()
        );
        assert!(!data.exists());
    }

    #[test]
    fn existing_enrollment_decrypts_without_replacing_its_envelope_and_corruption_is_preserved() {
        let directory = tempfile::tempdir().unwrap();
        let credentials = AccountCredentials {
            context: SafeStorageContext::from((directory.path().to_path_buf(), true)),
            scope: "existing-only".into(),
        };
        let mut proposed = Zeroizing::new([0u8; 48]);
        SecureRandom::fill(&SystemRandom::new(), proposed.as_mut()).unwrap();
        credentials.load_or_create(proposed.as_ref()).unwrap();
        let file = ProtectedFile::from((
            &credentials.context,
            PathBuf::from("account").join(format!("{}.bin", SafeStorageName::of("existing-only"))),
        ));
        let before = fs::read(file.as_ref()).unwrap();
        assert_eq!(
            &*Option::<Zeroizing<Vec<u8>>>::try_from(&credentials)
                .unwrap()
                .unwrap(),
            proposed.as_ref()
        );
        assert_eq!(fs::read(file.as_ref()).unwrap(), before);
        fs::write(file.as_ref(), b"corrupt envelope").unwrap();
        assert!(Option::<Zeroizing<Vec<u8>>>::try_from(&credentials).is_err());
        assert_eq!(fs::read(file.as_ref()).unwrap(), b"corrupt envelope");
    }
}
