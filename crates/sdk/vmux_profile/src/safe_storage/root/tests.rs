use super::*;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use crate::mcp_credentials::{
    McpCredentialStorage, McpCredentialsLoaded, McpCredentialsRemoved, McpCredentialsStored,
    McpOauthCredentials,
};
use crate::safe_storage::cipher::{SafeStorageCipher, UnwrappedVaultKey, WrappedVaultKey};
use crate::safe_storage::file::{ProtectedFileBytes, ProtectedFileRemoved};
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, mpsc};
use std::thread;
use std::time::Duration;

struct Fixture {
    directory: tempfile::TempDir,
    context: SafeStorageContext,
    source: Arc<NativeRoot>,
}

struct NativeRoot {
    payload: Mutex<Option<Zeroizing<Vec<u8>>>>,
    reads: AtomicUsize,
    authorizations: AtomicUsize,
    writes: AtomicUsize,
    denied: AtomicBool,
    locked_silent: AtomicBool,
    blocked: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl Fixture {
    fn new(payload: Option<Vec<u8>>) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let source = Arc::new(NativeRoot::new(payload));
        let context =
            SafeStorageContext::fixture(directory.path().join("safe-storage"), source.clone());
        Self {
            directory,
            context,
            source,
        }
    }

    fn root_key(&self, create: bool) -> Result<RootKey, SafeStorageError> {
        ResolvedRootKey::try_from((&self.context, create)).map(|resolved| resolved.0)
    }

    fn root_key_silent(&self) -> Result<Option<RootKey>, SafeStorageError> {
        SilentRootKey::try_from(&self.context).map(|resolved| resolved.0)
    }
}

impl NativeRoot {
    fn new(payload: Option<Vec<u8>>) -> Self {
        Self {
            payload: Mutex::new(payload.map(Zeroizing::new)),
            reads: AtomicUsize::new(0),
            authorizations: AtomicUsize::new(0),
            writes: AtomicUsize::new(0),
            denied: AtomicBool::new(false),
            locked_silent: AtomicBool::new(false),
            blocked: Mutex::new(None),
        }
    }

    fn payload(byte: u8) -> Vec<u8> {
        let mut payload = b"vmux-safe-storage-root-v1\0".to_vec();
        payload.extend_from_slice(&[byte; 32]);
        payload
    }

    fn block(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (entered, observed) = mpsc::channel();
        let (release, resumed) = mpsc::channel();
        *self.blocked.lock().unwrap() = Some((entered, resumed));
        (observed, release)
    }
}

impl RootFixture for NativeRoot {
    fn read(&self, silent: bool) -> Result<Option<Zeroizing<Vec<u8>>>, SafeStorageError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        if !silent {
            self.authorizations.fetch_add(1, Ordering::SeqCst);
        }
        if let Some((entered, release)) = self.blocked.lock().unwrap().take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        if self.denied.swap(false, Ordering::SeqCst) {
            return Err(SafeStorageError::KeychainDenied("fixture denied".into()));
        }
        if silent && self.locked_silent.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let payload = self.payload.lock().unwrap();
        if payload.is_none() {
            thread::sleep(Duration::from_millis(10));
        }
        Ok(payload
            .as_ref()
            .map(|payload| Zeroizing::new(payload.to_vec())))
    }

    fn write(&self, payload: &[u8]) -> Result<(), SafeStorageError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        *self.payload.lock().unwrap() = Some(Zeroizing::new(payload.to_vec()));
        Ok(())
    }

    fn exists_silently(&self) -> bool {
        self.locked_silent.load(Ordering::SeqCst)
    }
}

#[test]
fn native_root_payload_preserves_the_existing_versioned_format() {
    let payload = NativeRoot::payload(7);
    let fixture = Fixture::new(Some(payload.clone()));
    let key = fixture.root_key(false).unwrap();
    assert_eq!(RootKeyPayload::from(&key).0.as_slice(), payload);
    assert_eq!(&*key.0, &[7; 32]);
    assert_eq!(
        fs::read(fixture.context.as_ref().join("version")).unwrap(),
        b"1\n"
    );
    assert!(RootKey::try_from(key.0.as_slice()).is_err());
    assert!(RootKey::try_from(b"vmux-safe-storage-root-v1\0".as_slice()).is_err());
}

#[test]
fn concurrent_context_clones_authorize_once_and_share_envelope_access() {
    let fixture = Fixture::new(Some(NativeRoot::payload(11)));
    let barrier = Arc::new(Barrier::new(8));
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let context = fixture.context.clone();
        let barrier = barrier.clone();
        tasks.push(thread::spawn(move || {
            barrier.wait();
            let cipher =
                SafeStorageCipher::from(ResolvedRootKey::try_from((&context, false)).unwrap().0);
            WrappedVaultKey::try_from((&cipher, "vault", b"secret".as_slice()))
                .unwrap()
                .0
        }));
    }
    let cipher = SafeStorageCipher::from(fixture.root_key(false).unwrap());
    for task in tasks {
        let envelope = task.join().unwrap();
        assert_eq!(
            UnwrappedVaultKey::try_from((&cipher, "vault", envelope.as_slice()))
                .unwrap()
                .0
                .as_slice(),
            b"secret"
        );
    }
    assert_eq!(fixture.source.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn independent_contexts_do_not_share_unlocked_root_authority() {
    let first = Fixture::new(Some(NativeRoot::payload(17)));
    let second = Fixture::new(Some(NativeRoot::payload(29)));
    let first_cipher = SafeStorageCipher::from(first.root_key(false).unwrap());
    let envelope = WrappedVaultKey::try_from((&first_cipher, "vault", b"secret".as_slice()))
        .unwrap()
        .0;
    let second_cipher = SafeStorageCipher::from(second.root_key(false).unwrap());
    assert!(UnwrappedVaultKey::try_from((&second_cipher, "vault", envelope.as_slice())).is_err());
    assert_eq!(first.source.reads.load(Ordering::SeqCst), 1);
    assert_eq!(second.source.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn independent_root_creation_preserves_one_fixed_native_identity() {
    let fixture = Fixture::new(None);
    let second = SafeStorageContext::fixture(
        fixture.directory.path().join("second"),
        fixture.source.clone(),
    );
    let first = fixture.context.clone();
    let barrier = Arc::new(Barrier::new(2));
    let ready = barrier.clone();
    let task = thread::spawn(move || {
        ready.wait();
        let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((&first, true)).unwrap().0);
        WrappedVaultKey::try_from((&cipher, "vault", b"secret".as_slice()))
            .unwrap()
            .0
    });
    barrier.wait();
    let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((&second, true)).unwrap().0);
    assert_eq!(
        UnwrappedVaultKey::try_from((&cipher, "vault", task.join().unwrap().as_slice()))
            .unwrap()
            .0
            .as_slice(),
        b"secret"
    );
    assert_eq!(fixture.source.writes.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.source.reads.load(Ordering::SeqCst), 2);
}

#[test]
fn silent_missing_root_never_creates_or_caches_authority() {
    let fixture = Fixture::new(None);
    assert!(fixture.root_key_silent().unwrap().is_none());
    assert_eq!(fixture.source.writes.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.source.authorizations.load(Ordering::SeqCst), 0);
    *fixture.source.payload.lock().unwrap() = Some(Zeroizing::new(NativeRoot::payload(31)));
    let key = fixture.root_key_silent().unwrap().unwrap();
    assert_eq!(&*key.0, &[31; 32]);
    assert_eq!(fixture.source.reads.load(Ordering::SeqCst), 2);
}

#[test]
fn lost_root_refuses_replacement_for_every_encrypted_storage_domain() {
    for relative in [
        "version",
        "mcp/token.bin",
        "vault/key.bin",
        "account/device.bin",
    ] {
        let fixture = Fixture::new(None);
        let path = fixture.context.as_ref().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"existing encrypted state").unwrap();
        assert!(matches!(
            fixture.root_key(true),
            Err(SafeStorageError::MissingRoot)
        ));
        assert!(matches!(
            fixture.root_key_silent(),
            Err(SafeStorageError::MissingRoot)
        ));
        assert_eq!(fixture.source.writes.load(Ordering::SeqCst), 0);
        assert_eq!(fs::read(path).unwrap(), b"existing encrypted state");
    }
}

#[test]
fn locked_keychain_silent_read_returns_none_instead_of_missing_root() {
    let fixture = Fixture::new(Some(NativeRoot::payload(37)));
    let path = fixture.context.as_ref().join("vault/key.bin");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"existing encrypted state").unwrap();
    fixture.source.locked_silent.store(true, Ordering::SeqCst);

    assert!(fixture.root_key_silent().unwrap().is_none());
}

#[test]
fn denied_or_corrupt_root_reads_do_not_poison_the_context_cache() {
    for denied in [true, false] {
        let fixture = Fixture::new(Some(b"corrupt root".to_vec()));
        fixture.source.denied.store(denied, Ordering::SeqCst);
        assert!(fixture.root_key(false).is_err());
        *fixture.source.payload.lock().unwrap() = Some(Zeroizing::new(NativeRoot::payload(41)));
        assert_eq!(&*fixture.root_key(false).unwrap().0, &[41; 32]);
        assert_eq!(fixture.source.reads.load(Ordering::SeqCst), 2);
    }
}

#[test]
fn failed_marker_publication_is_not_acknowledged_as_an_unlocked_cache() {
    let fixture = Fixture::new(Some(NativeRoot::payload(43)));
    let marker = fixture.context.as_ref().join("version");
    fs::create_dir_all(&marker).unwrap();
    assert!(fixture.root_key(false).is_err());
    fs::remove_dir(marker).unwrap();
    assert_eq!(&*fixture.root_key(false).unwrap().0, &[43; 32]);
    assert_eq!(fixture.source.reads.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.source.writes.load(Ordering::SeqCst), 0);
}

#[test]
fn an_unlocked_context_cannot_bypass_another_contexts_desktop_access() {
    let fixture = Fixture::new(Some(NativeRoot::payload(47)));
    fixture.root_key(false).unwrap();
    let restricted = SafeStorageContext::from((fixture.directory.path().to_path_buf(), false));
    assert!(matches!(
        ResolvedRootKey::try_from((&restricted, false)),
        Err(SafeStorageError::DesktopProcessRequired)
    ));
    assert!(matches!(
        SilentRootKey::try_from(&restricted),
        Err(SafeStorageError::DesktopProcessRequired)
    ));
}

#[test]
fn native_io_retains_the_context_until_drain_then_releases_its_root() {
    let fixture = Fixture::new(Some(NativeRoot::payload(53)));
    let lifetime = Arc::downgrade(&fixture.context.access);
    let context = fixture.context.clone();
    let (entered, release) = fixture.source.block();
    let task = thread::spawn(move || ResolvedRootKey::try_from((&context, false)).unwrap().0);
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(fixture.context);
    assert!(lifetime.upgrade().is_some());
    release.send(()).unwrap();
    assert_eq!(&*task.join().unwrap().0, &[53; 32]);
    assert!(lifetime.upgrade().is_none());
}

#[test]
fn test_context_protected_io_preserves_the_production_namespace() {
    let directory = tempfile::tempdir().unwrap();
    let production = directory.path().join("safe-storage/vault/key.bin");
    fs::create_dir_all(production.parent().unwrap()).unwrap();
    fs::write(&production, b"production envelope").unwrap();
    let context = SafeStorageContext::from((directory.path().to_path_buf(), true));
    let cipher = SafeStorageCipher::from(ResolvedRootKey::try_from((&context, true)).unwrap().0);
    let envelope = WrappedVaultKey::try_from((&cipher, "test", b"test key".as_slice()))
        .unwrap()
        .0;
    let file = ProtectedFile::from((&context, "vault/key.bin"));
    ProtectedFileSaved::try_from((&file, envelope.as_slice())).unwrap();
    let stored = fs::read(directory.path().join("safe-storage-test/vault/key.bin")).unwrap();
    assert_eq!(
        UnwrappedVaultKey::try_from((&cipher, "test", stored.as_slice()))
            .unwrap()
            .0
            .as_slice(),
        b"test key"
    );
    let file = ProtectedFile::from((&context, "vault/key.bin"));
    ProtectedFileRemoved::try_from(&file).unwrap();
    assert!(ProtectedFileBytes::try_from(&file).unwrap().0.is_none());
    assert_eq!(fs::read(production).unwrap(), b"production envelope");
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
#[test]
fn cloned_mcp_storage_reuses_authorization_without_sharing_accounts() {
    let fixture = Fixture::new(Some(NativeRoot::payload(59)));
    let profile = crate::Profile::from("personal");
    let paths = crate::Paths::from((profile.clone(), fixture.directory.path().to_path_buf()));
    let storage = McpCredentialStorage::from((profile, paths, fixture.context.clone()));
    let credentials = McpOauthCredentials {
        access_token: "fixture-secret".into(),
        ..McpOauthCredentials::default()
    };
    let _ = McpCredentialsStored::try_from((&storage, "first", &credentials)).unwrap();
    let cloned = storage.clone();
    drop(storage);
    assert_eq!(
        McpCredentialsLoaded::try_from((&cloned, "first"))
            .unwrap()
            .0
            .unwrap()
            .access_token,
        "fixture-secret"
    );
    assert!(
        McpCredentialsLoaded::try_from((&cloned, "second"))
            .unwrap()
            .0
            .is_none()
    );
    assert!(!format!("{cloned:?}").contains("fixture-secret"));
    let _ = McpCredentialsRemoved::try_from((&cloned, "first")).unwrap();
    assert!(
        McpCredentialsLoaded::try_from((&cloned, "first"))
            .unwrap()
            .0
            .is_none()
    );
    assert_eq!(fixture.source.reads.load(Ordering::SeqCst), 1);
}
