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
use super::unix::UnixOpenFlags;
use super::unix::{DirectoryAnchor, UnixAccountFile, UnixFileDescriptor, UnixPath};
use super::{McpCredentialPlatform, ProfilePlatform};
use crate::account_credentials::AccountCredentialsError;
use crate::mcp_credentials::{McpCredentialStorageError, McpOauthCredentials};
use crate::safe_storage::{SafeStorage, SafeStorageContext, SafeStorageError, SafeStorageName};
use crate::{Product, ProfilePaths};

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

pub(crate) struct Platform;

impl ProfilePlatform for Platform {
    fn native_home() -> PathBuf {
        vmux_path::UserHome::current().map_or_else(|| PathBuf::from("/"), PathBuf::from)
    }

    fn data_base(home: PathBuf) -> PathBuf {
        home.join("Library/Application Support")
    }

    fn remote_app_data_base() -> Option<PathBuf> {
        Some(PathBuf::from(vmux_path::UserHome::current()?).join("Library/Application Support"))
    }

    #[cfg(feature = "logging")]
    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        UnixOpenFlags::NOFOLLOW_NONBLOCK.apply(options);
    }

    fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()> {
        UnixPath::new(source).create_browser_profile_link(destination)
    }

    fn downgrade_lock_to_shared(file: &File) -> io::Result<bool> {
        UnixFileDescriptor::of(file).downgrade_lock_to_shared()
    }

    fn relocate_no_replace(source: &Path, target: &Path) -> io::Result<()> {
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
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn read_existing_account_envelope(
        context_dir: &Path,
        file_path: &Path,
    ) -> Result<Option<Vec<u8>>, AccountCredentialsError> {
        UnixAccountFile::new(context_dir, file_path).read_existing_envelope()
    }

    fn acquire_account_lock(
        context_dir: &Path,
        lock_path: &Path,
    ) -> Result<File, AccountCredentialsError> {
        UnixAccountFile::new(context_dir, lock_path).acquire_lock()
    }

    fn read_safe_storage_root(
        context: &SafeStorageContext,
        silent: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        context.require_desktop_process()?;
        if silent {
            return MacosKeychain::ROOT.read_silent();
        }
        match generic_password(MacosKeychain::ROOT.options()) {
            Ok(payload) => Ok(Some(Zeroizing::new(payload))),
            Err(error) if error.code() == errSecItemNotFound => Ok(None),
            Err(error) => Err(SafeStorageError::KeychainDenied(format!(
                "failed to unlock Vmux Safe Storage: {error}"
            ))),
        }
    }

    fn write_safe_storage_root(
        context: &SafeStorageContext,
        payload: &[u8],
    ) -> Result<(), SafeStorageError> {
        context.require_desktop_process()?;
        set_generic_password_options(payload, MacosKeychain::ROOT.options()).map_err(|error| {
            SafeStorageError::KeychainDenied(format!(
                "failed to store Vmux Safe Storage root key: {error}"
            ))
        })
    }

    fn safe_storage_root_exists_silently() -> bool {
        let mut search = ItemSearchOptions::new();
        match search
            .class(ItemClass::generic_password())
            .service(ROOT_SERVICE)
            .account(ROOT_ACCOUNT)
            .load_attributes(true)
            .search()
        {
            Ok(results) => !results.is_empty(),
            Err(error) => error.code() != errSecItemNotFound,
        }
    }
}

impl McpCredentialPlatform for Platform {
    type Backend = SafeStorageContext;

    fn create_backend(paths: &ProfilePaths) -> Self::Backend {
        SafeStorageContext::at(paths.application_data())
    }

    fn load_account(
        backend: &Self::Backend,
        _paths: &ProfilePaths,
        account: &str,
    ) -> Result<Option<McpOauthCredentials>, McpCredentialStorageError> {
        let file = backend.protected_file(
            PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
        );
        let Some(envelope) = file.read()? else {
            return Ok(None);
        };
        let plaintext = SafeStorage::open_mcp(backend, account, &envelope)?;
        McpOauthCredentials::try_from(plaintext.as_slice()).map(Some)
    }

    fn store_account(
        backend: &Self::Backend,
        _paths: &ProfilePaths,
        account: &str,
        bytes: &[u8],
    ) -> Result<(), McpCredentialStorageError> {
        McpOauthCredentials::try_from(bytes)?;
        let file = backend.protected_file(
            PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
        );
        let envelope = SafeStorage::seal_mcp(backend, account, bytes)?;
        file.write(&envelope)
            .map_err(McpCredentialStorageError::from)
    }

    fn remove_account(
        backend: &Self::Backend,
        _paths: &ProfilePaths,
        account: &str,
    ) -> Result<(), McpCredentialStorageError> {
        backend
            .protected_file(
                PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
            )
            .remove()
            .map_err(McpCredentialStorageError::from)
    }
}
