use std::fs::File;
#[cfg(feature = "logging")]
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};
use security_framework::passwords::{
    PasswordOptions, generic_password, set_generic_password_options,
};
use security_framework_sys::base::errSecItemNotFound;
use zeroize::Zeroizing;

#[cfg(feature = "logging")]
use super::NofollowNonblockApplied;
#[cfg(feature = "logging")]
use super::unix::UnixOpenFlags;
use super::unix::{DirectoryAnchor, UnixAccountFile, UnixFileDescriptor, UnixPath};
use super::{
    AccountLock, BrowserProfileLinkCreated, CurrentRemoteApp, DataBase, ExistingAccountEnvelope,
    LockDowngradedToShared, NativeHome, RelocatedNoReplace, SafeStorageRootData,
    SafeStorageRootExistsSilently, SafeStorageRootWritten,
};
use crate::account_credentials::AccountCredentialsError;
use crate::safe_storage::{SafeStorageContext, SafeStorageError};
use crate::{Product, RemoteAppPaths};

const ROOT_SERVICE: &str = Product::keychain_service();
const ROOT_ACCOUNT: &str = "root";
const ROOT_LABEL: &str = Product::keychain_label();

struct MacosKeychain {
    service: &'static str,
    account: &'static str,
    label: &'static str,
}

impl MacosKeychain {
    const ROOT: Self = Self {
        service: ROOT_SERVICE,
        account: ROOT_ACCOUNT,
        label: ROOT_LABEL,
    };

    fn options(&self) -> PasswordOptions {
        let mut options = PasswordOptions::new_generic_password(self.service, self.account);
        options.set_access_synchronized(Some(false));
        options.set_label(self.label);
        options
    }

    fn read_silent(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        let mut search = ItemSearchOptions::new();
        let results = search
            .class(ItemClass::generic_password())
            .service(self.service)
            .account(self.account)
            .load_data(true)
            .skip_authenticated_items(true)
            .search();
        let Ok(results) = results else {
            return Ok(None);
        };
        Ok(results.into_iter().find_map(|result| match result {
            SearchResult::Data(payload) => Some(Zeroizing::new(payload)),
            _ => None,
        }))
    }
}

impl From<()> for NativeHome {
    fn from((): ()) -> Self {
        Self(vmux_path::UserHome::current().map_or_else(|| PathBuf::from("/"), PathBuf::from))
    }
}

impl From<PathBuf> for DataBase {
    fn from(home: PathBuf) -> Self {
        Self(home.join("Library/Application Support"))
    }
}

impl TryFrom<CurrentRemoteApp> for RemoteAppPaths {
    type Error = ();

    fn try_from(CurrentRemoteApp: CurrentRemoteApp) -> Result<Self, Self::Error> {
        let home = vmux_path::UserHome::current().ok_or(())?;
        let base = PathBuf::from(home).join("Library/Application Support");
        Ok(Self::at(base.join(Product::remote_data_name())))
    }
}

#[cfg(feature = "logging")]
impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        UnixOpenFlags::NOFOLLOW_NONBLOCK.apply(options);
        Self(())
    }
}

impl TryFrom<(&Path, &Path)> for BrowserProfileLinkCreated {
    type Error = io::Error;

    fn try_from((source, destination): (&Path, &Path)) -> io::Result<Self> {
        UnixPath::new(source).create_browser_profile_link(destination)?;
        Ok(Self(()))
    }
}

impl TryFrom<&File> for LockDowngradedToShared {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        UnixFileDescriptor::of(file)
            .downgrade_lock_to_shared()
            .map(Self)
    }
}

impl TryFrom<(&Path, &Path)> for RelocatedNoReplace {
    type Error = io::Error;

    fn try_from((source, target): (&Path, &Path)) -> io::Result<Self> {
        let source = DirectoryAnchor::open(source)?;
        let target = DirectoryAnchor::open(target)?;
        let status = unsafe {
            libc::renameatx_np(
                source.raw_fd(),
                source.name_ptr(),
                target.raw_fd(),
                target.name_ptr(),
                libc::RENAME_EXCL,
            )
        };
        if status == 0 {
            Ok(Self(()))
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

impl TryFrom<(&Path, &Path)> for ExistingAccountEnvelope {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, file_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        UnixAccountFile::new(context_dir, file_path)
            .read_existing_envelope()
            .map(Self)
    }
}

impl TryFrom<(&Path, &Path)> for AccountLock {
    type Error = AccountCredentialsError;

    fn try_from((context_dir, lock_path): (&Path, &Path)) -> Result<Self, Self::Error> {
        UnixAccountFile::new(context_dir, lock_path)
            .acquire_lock()
            .map(Self)
    }
}

impl TryFrom<(&SafeStorageContext, bool)> for SafeStorageRootData {
    type Error = SafeStorageError;

    fn try_from((context, silent): (&SafeStorageContext, bool)) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
        if silent {
            return MacosKeychain::ROOT.read_silent().map(Self);
        }
        match generic_password(MacosKeychain::ROOT.options()) {
            Ok(payload) => Ok(Self(Some(Zeroizing::new(payload)))),
            Err(error) if error.code() == errSecItemNotFound => Ok(Self(None)),
            Err(error) => Err(SafeStorageError::KeychainDenied(format!(
                "failed to unlock Vmux Safe Storage: {error}"
            ))),
        }
    }
}

impl TryFrom<(&SafeStorageContext, &[u8])> for SafeStorageRootWritten {
    type Error = SafeStorageError;

    fn try_from((context, payload): (&SafeStorageContext, &[u8])) -> Result<Self, Self::Error> {
        context.require_desktop_process()?;
        set_generic_password_options(payload, MacosKeychain::ROOT.options()).map_err(|error| {
            SafeStorageError::KeychainDenied(format!(
                "failed to store Vmux Safe Storage root key: {error}"
            ))
        })?;
        Ok(Self(()))
    }
}

impl From<()> for SafeStorageRootExistsSilently {
    fn from((): ()) -> Self {
        let mut search = ItemSearchOptions::new();
        let exists = match search
            .class(ItemClass::generic_password())
            .service(ROOT_SERVICE)
            .account(ROOT_ACCOUNT)
            .load_attributes(true)
            .search()
        {
            Ok(results) => !results.is_empty(),
            Err(error) => error.code() != errSecItemNotFound,
        };
        Self(exists)
    }
}
