use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, TaskPool};
use vmux_ecs::{
    Generation, Operation, OperationRetained, OperationTarget, OperationTargetRevision,
};
use zeroize::Zeroizing;

use crate::driver::vault::{
    ActiveVaultOperation, ProcessOutcome, VaultOperationOutcome, VaultWake,
};
use crate::host::connect::{
    ConnectActive, ConnectFolderMode, ConnectInitOnly, ConnectPendingClaim, ConnectRemoteMode,
    ConnectionPlugin,
};
use crate::host::key::{
    AcceptedStorage, KeyAdmission, KeyAuthorityPlugin, KeyCanceled, KeyNamespace, KeyPermissions,
    RepositoryDirectory, VaultNamespace,
};
use crate::storage::keys::{KeyWriteReceipt, NativeKeyAccess, NativeKeyFixture};
use crate::storage::{VaultRepositoryPath, VaultStorage};

use super::{RecoveryUnlockMode, RecoveryUnlockRequest, SyncActive, SyncPendingClaim, SyncPlugin};

mod lifecycle;
mod merge;

struct IsolatedKeyFixture {
    directory: PathBuf,
    fixed_key: Option<Vec<u8>>,
    stored: std::sync::Mutex<Option<Vec<u8>>>,
}

impl IsolatedKeyFixture {
    fn fixed(directory: PathBuf, byte: u8) -> Arc<Self> {
        Arc::new(Self {
            directory,
            fixed_key: Some(vec![byte; 32]),
            stored: std::sync::Mutex::new(None),
        })
    }

    fn empty(directory: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            directory,
            fixed_key: None,
            stored: std::sync::Mutex::new(None),
        })
    }

    fn stored_bytes(&self) -> Option<Vec<u8>> {
        self.stored.lock().unwrap().clone()
    }
}

impl NativeKeyFixture for IsolatedKeyFixture {
    fn path(&self, vault_id: &str) -> PathBuf {
        self.directory.join(vault_id)
    }

    fn read(&self, _vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        if let Some(key) = self.stored.lock().unwrap().clone() {
            return Ok(Zeroizing::new(key));
        }
        if let Some(key) = &self.fixed_key {
            return Ok(Zeroizing::new(key.clone()));
        }
        Err("key unavailable".to_string())
    }

    fn observe(&self, _vault_id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        if let Some(key) = self.stored.lock().unwrap().clone() {
            return Ok(Some(Zeroizing::new(key)));
        }
        Ok(self.fixed_key.clone().map(Zeroizing::new))
    }

    fn generate(&self) -> Result<Zeroizing<Vec<u8>>, String> {
        if let Some(key) = &self.fixed_key {
            return Ok(Zeroizing::new(key.clone()));
        }
        Ok(Zeroizing::new(vec![19; 32]))
    }

    fn write(&self, _vault_id: &str, key: &[u8]) -> Result<KeyWriteReceipt, String> {
        let mut guard = self.stored.lock().unwrap();
        let created = guard.is_none();
        *guard = Some(key.to_vec());
        Ok(KeyWriteReceipt { created })
    }
}

struct VaultHarness {
    app: App,
    namespace: Entity,
    storage: VaultStorage,
    _key_dir: tempfile::TempDir,
}

impl VaultHarness {
    fn new(root: &Path, repository: PathBuf, fixture: Arc<IsolatedKeyFixture>) -> Self {
        IoTaskPool::get_or_init(TaskPool::new);
        let key_dir = tempfile::tempdir().unwrap();
        let storage = VaultStorage {
            root: root.to_path_buf(),
            repository: repository.clone(),
        };
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::GenerationPlugin::<VaultNamespace>::default(),
            vmux_ecs::GenerationPlugin::<crate::host::key::VaultKey>::default(),
            KeyAuthorityPlugin,
            SyncPlugin,
            ConnectionPlugin,
        ));
        let namespace = app
            .world_mut()
            .spawn((
                Name::new("Vault harness"),
                vmux_ecs::Cwd(root.to_path_buf()),
                RepositoryDirectory(repository),
                AcceptedStorage(storage.clone()),
                KeyNamespace(NativeKeyAccess::fixture(
                    key_dir.path().to_path_buf(),
                    fixture,
                )),
                Generation::<VaultNamespace>::default(),
                KeyAdmission::default(),
            ))
            .id();
        Self {
            app,
            namespace,
            storage,
            _key_dir: key_dir,
        }
    }

    fn spawn_base(&mut self, name: &'static str, permissions: KeyPermissions) -> Entity {
        let canceled = Arc::new(AtomicBool::new(false));
        let op = self
            .app
            .world_mut()
            .spawn((
                Operation::bundle(name).unwrap().running(),
                OperationRetained,
                OperationTarget::new(self.namespace),
                ActiveVaultOperation,
                AcceptedStorage(self.storage.clone()),
                KeyCanceled(canceled),
                permissions,
                VaultWake(None),
            ))
            .id();
        let world = self.app.world_mut();
        let mut query = world
            .query_filtered::<(&Generation<VaultNamespace>, &mut KeyAdmission), With<KeyNamespace>>(
            );
        let (generation, mut admission) = query.get_mut(world, self.namespace).unwrap();
        let gen_value = generation.value;
        admission.0 = admission.0.wrapping_add(1).max(1);
        let (port, ingress) = crate::storage::keys::port::KeyPortIo::open(
            crate::storage::keys::port::KeyOrigin {
                operation: op,
                namespace: self.namespace,
                generation: gen_value,
                admission: admission.0,
            },
            None,
        );
        world
            .entity_mut(op)
            .insert((OperationTargetRevision(gen_value), port, ingress));
        op
    }

    fn run_until_outcome(&mut self, op: Entity) -> Result<String, String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            self.app.update();
            if let Some(outcome) = self
                .app
                .world_mut()
                .entity_mut(op)
                .take::<VaultOperationOutcome>()
            {
                self.app.world_mut().despawn(op);
                self.app.update();
                return outcome.0.map(|output| output.message);
            }
            assert!(Instant::now() < deadline, "vault operation did not finish");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn initialize(&mut self) -> Result<String, String> {
        let op = self.spawn_base(
            "test.vault.init",
            KeyPermissions {
                load: true,
                observe: false,
                create: true,
                store: true,
            },
        );
        self.app.world_mut().entity_mut(op).insert((
            ConnectActive,
            ConnectInitOnly,
            ConnectPendingClaim,
        ));
        self.run_until_outcome(op)
    }

    fn connect_remote(&mut self, remote: &str) -> Result<String, String> {
        let op = self.spawn_base(
            "test.vault.connect",
            KeyPermissions {
                load: true,
                observe: false,
                create: true,
                store: true,
            },
        );
        self.app.world_mut().entity_mut(op).insert((
            ConnectActive,
            ConnectRemoteMode(remote.to_string()),
            ConnectPendingClaim,
        ));
        self.run_until_outcome(op)
    }

    fn connect_folder(&mut self, folder: &Path) -> Result<String, String> {
        let op = self.spawn_base(
            "test.vault.folder",
            KeyPermissions {
                load: true,
                observe: false,
                create: true,
                store: true,
            },
        );
        self.app.world_mut().entity_mut(op).insert((
            ConnectActive,
            ConnectFolderMode {
                folder: folder.to_path_buf(),
                require_existing: false,
            },
            ConnectPendingClaim,
        ));
        self.run_until_outcome(op)
    }

    fn sync(&mut self) -> Result<String, String> {
        let op = self.spawn_sync_op();
        self.run_until_outcome(op)
    }

    fn spawn_sync_op(&mut self) -> Entity {
        let op = self.spawn_base(
            "test.vault.sync",
            KeyPermissions {
                load: true,
                observe: false,
                create: false,
                store: false,
            },
        );
        self.app
            .world_mut()
            .entity_mut(op)
            .insert((SyncActive, SyncPendingClaim));
        op
    }

    fn unlock_recovery(&mut self, recovery_key: &str) -> Result<String, String> {
        let op = self.spawn_base(
            "test.vault.unlock",
            KeyPermissions {
                load: false,
                observe: false,
                create: false,
                store: true,
            },
        );
        self.app.world_mut().entity_mut(op).insert((
            SyncActive,
            RecoveryUnlockRequest(recovery_key.to_string()),
            RecoveryUnlockMode,
            SyncPendingClaim,
        ));
        self.run_until_outcome(op)
    }

    fn prepare_repo(root: &Path) -> PathBuf {
        let repo = root.join(".vmux-vault");
        VaultRepositoryPath::at(&repo).ensure().unwrap();
        Self::git(&repo, &["config", "user.name", "Vmux Test"]).unwrap();
        Self::git(&repo, &["config", "user.email", "vmux@example.com"]).unwrap();
        Self::git(&repo, &["config", "commit.gpgSign", "false"]).unwrap();
        repo
    }

    fn create_bare(path: &Path) {
        let output = Command::new("git")
            .args(["init", "--bare", path.to_string_lossy().as_ref()])
            .output()
            .unwrap();
        assert!(output.status.success());
    }

    fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
        let output = Command::new("git")
            .current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        ProcessOutcome::from_output(output).text()
    }
}
