use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};
use security_framework::passwords::{
    PasswordOptions, generic_password, set_generic_password_options,
};
use security_framework_sys::base::errSecItemNotFound;
use zeroize::Zeroizing;

use super::unix::{DirectoryAnchor, UnixPlatform};
use super::{McpCredentialPlatform, ProfilePlatform};
use crate::mcp_credentials::McpOauthCredentials;
use crate::safe_storage::{
    ProtectedFile, SafeStorage, SafeStorageContext, SafeStorageError, SafeStorageName,
};
use crate::{Product, ProfilePaths};

const ROOT_SERVICE: &str = Product::keychain_service();
const ROOT_ACCOUNT: &str = "root";
const ROOT_LABEL: &str = Product::keychain_label();

pub(crate) struct Platform;

impl Platform {
    fn keychain_options() -> PasswordOptions {
        let mut options = PasswordOptions::new_generic_password(ROOT_SERVICE, ROOT_ACCOUNT);
        options.set_access_synchronized(Some(false));
        options.set_label(ROOT_LABEL);
        options
    }

    fn read_keychain_silent() -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        let mut search = ItemSearchOptions::new();
        let results = search
            .class(ItemClass::generic_password())
            .service(ROOT_SERVICE)
            .account(ROOT_ACCOUNT)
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

    fn mcp_file(context: &SafeStorageContext, account: &str) -> ProtectedFile {
        context.protected_file(
            PathBuf::from("mcp").join(format!("{}.bin", SafeStorageName::of(account))),
        )
    }

    pub(crate) fn read_existing_account_envelope(
        context_dir: &Path,
        file_path: &Path,
    ) -> Result<Option<Vec<u8>>, String> {
        let parent = file_path.parent().ok_or("invalid credential path")?;
        for directory in [context_dir, parent] {
            match directory.symlink_metadata() {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
                Ok(_) => return Err("credential directory must not be a symlink".into()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.to_string()),
            }
        }
        let held = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(file_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let metadata = held.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() || metadata.len() > 4096 {
            return Err("invalid encrypted account credential file".into());
        }
        let mut envelope = Vec::new();
        held.take(4097)
            .read_to_end(&mut envelope)
            .map_err(|error| error.to_string())?;
        if envelope.len() > 4096 {
            return Err("invalid encrypted account credential file".into());
        }
        Ok(Some(envelope))
    }

    pub(crate) fn acquire_account_lock(
        context_dir: &Path,
        lock_path: &Path,
    ) -> Result<File, String> {
        let parent = lock_path.parent().ok_or("invalid credential path")?;
        for path in [context_dir, parent] {
            if let Ok(metadata) = path.symlink_metadata()
                && (!metadata.is_dir() || metadata.file_type().is_symlink())
            {
                return Err("credential directory must not be a symlink".into());
            }
        }
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        std::fs::set_permissions(parent, Permissions::from_mode(0o700))
            .map_err(|error| error.to_string())?;
        let held = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(lock_path)
            .map_err(|error| error.to_string())?;
        if !held
            .metadata()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            return Err("invalid credential lock file".into());
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match held.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::Error(error))
                    if error.kind() == io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(held)
    }
}

impl ProfilePlatform for Platform {
    fn data_base(home: PathBuf) -> PathBuf {
        home.join("Library/Application Support")
    }

    fn remote_app_data_base() -> Option<PathBuf> {
        Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support"))
    }

    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        UnixPlatform::apply_nofollow_nonblock(options);
    }

    fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()> {
        UnixPlatform::create_browser_profile_link(source, destination)
    }

    fn restrict_directory(path: &Path) -> io::Result<()> {
        UnixPlatform::restrict_directory(path)
    }

    fn downgrade_lock_to_shared(file: &File) -> io::Result<bool> {
        UnixPlatform::downgrade_lock_to_shared(file)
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

    fn read_safe_storage_root(
        context: &SafeStorageContext,
        silent: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        context.require_desktop_process()?;
        if silent {
            return Self::read_keychain_silent();
        }
        match generic_password(Self::keychain_options()) {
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
        set_generic_password_options(payload, Self::keychain_options()).map_err(|error| {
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
    ) -> Result<Option<McpOauthCredentials>, String> {
        let file = Self::mcp_file(backend, account);
        let Some(envelope) = file.read().map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        let plaintext = SafeStorage::open_mcp(backend, account, &envelope)
            .map_err(|error| error.to_string())?;
        McpOauthCredentials::try_from(plaintext.as_slice()).map(Some)
    }

    fn store_account(
        backend: &Self::Backend,
        _paths: &ProfilePaths,
        account: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        McpOauthCredentials::try_from(bytes)?;
        let file = Self::mcp_file(backend, account);
        let envelope =
            SafeStorage::seal_mcp(backend, account, bytes).map_err(|error| error.to_string())?;
        file.write(&envelope).map_err(|error| error.to_string())
    }

    fn remove_account(
        backend: &Self::Backend,
        _paths: &ProfilePaths,
        account: &str,
    ) -> Result<(), String> {
        Self::mcp_file(backend, account)
            .remove()
            .map_err(|error| error.to_string())
    }
}
