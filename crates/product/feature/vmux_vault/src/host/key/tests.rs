use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use bevy_tasks::block_on;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::{Cwd, Generation, OperationBundle, OperationRetained};
use vmux_test::{Driver, TempDir};

use crate::storage::key_port::{LoadKeyRequest, ObserveKeyRequest};
use crate::storage::keys::{KeyWriteReceipt, NativeKeyFixture};

use super::*;

struct KeyFiles {
    directory: PathBuf,
    reads: Arc<AtomicUsize>,
    writes: Arc<AtomicUsize>,
    generates: Arc<AtomicUsize>,
    read_gate: Mutex<Option<mpsc::Receiver<()>>>,
    generate_gate: Mutex<Option<mpsc::Receiver<()>>>,
    write_gate: Mutex<Option<mpsc::Receiver<()>>>,
    fail_write: AtomicBool,
}

impl KeyFiles {
    fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            reads: Arc::new(AtomicUsize::new(0)),
            writes: Arc::new(AtomicUsize::new(0)),
            generates: Arc::new(AtomicUsize::new(0)),
            read_gate: Mutex::new(None),
            generate_gate: Mutex::new(None),
            write_gate: Mutex::new(None),
            fail_write: AtomicBool::new(false),
        }
    }

    fn wait(gate: &Mutex<Option<mpsc::Receiver<()>>>) -> Result<(), String> {
        let gate = gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.recv_timeout(Duration::from_secs(3))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

impl NativeKeyFixture for KeyFiles {
    fn path(&self, vault_id: &str) -> PathBuf {
        self.directory.join(vault_id)
    }

    fn read(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Self::wait(&self.read_gate)?;
        std::fs::read(self.directory.join(vault_id))
            .map(Zeroizing::new)
            .map_err(|e| e.to_string())
    }

    fn observe(&self, vault_id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        match std::fs::read(self.directory.join(vault_id)) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn generate(&self) -> Result<Zeroizing<Vec<u8>>, String> {
        self.generates.fetch_add(1, Ordering::SeqCst);
        Self::wait(&self.generate_gate)?;
        Ok(Zeroizing::new(vec![9; 32]))
    }

    fn write(&self, vault_id: &str, key: &[u8]) -> Result<KeyWriteReceipt, String> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Self::wait(&self.write_gate)?;
        if self.fail_write.load(Ordering::SeqCst) {
            return Err("isolated durable write refused".into());
        }
        let path = self.directory.join(vault_id);
        let created = !path.exists();
        std::fs::write(path, key).map_err(|e| e.to_string())?;
        Ok(KeyWriteReceipt { created })
    }
}

struct Scenario {
    app: App,
    namespace: Entity,
    _temp: TempDir,
    callers: Vec<std::thread::JoinHandle<()>>,
}

impl Scenario {
    fn new(files: Arc<KeyFiles>) -> Self {
        let temp = TempDir::new("vmux-vault-key").unwrap();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::GenerationPlugin::<VaultNamespace>::default(),
            vmux_ecs::GenerationPlugin::<VaultKey>::default(),
            KeyAuthorityPlugin,
        ));
        let namespace = app
            .world_mut()
            .spawn((
                Name::new("Isolated key namespace"),
                Cwd(temp.path().to_path_buf()),
                RepositoryDirectory(temp.path().join("repository")),
                KeyNamespace(NativeKeyAccess::fixture(files.directory.clone(), files)),
                Generation::<VaultNamespace>::default(),
                KeyAdmission::default(),
            ))
            .id();
        Self {
            app,
            namespace,
            _temp: temp,
            callers: Vec::new(),
        }
    }

    fn caller(&mut self) -> KeyPort {
        let operation = self
            .app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.vault.caller")
                    .unwrap()
                    .running(),
                OperationRetained,
                KeyCanceled(Arc::new(AtomicBool::new(false))),
                KeyPermissions {
                    load: true,
                    observe: true,
                    create: true,
                    store: true,
                },
            ))
            .id();
        let world = self.app.world_mut();
        let mut query = world
            .query_filtered::<(&Generation<VaultNamespace>, &mut KeyAdmission), With<KeyNamespace>>(
            );
        let (generation, mut admission) = query.get_mut(world, self.namespace).unwrap();
        admission.0 = admission.0.wrapping_add(1).max(1);
        let (port, ingress) = KeyPortIo::open(
            KeyOrigin {
                operation,
                namespace: self.namespace,
                generation: generation.value,
                admission: admission.0,
            },
            None,
        );
        world.entity_mut(operation).insert((port.clone(), ingress));
        port
    }

    fn request<T: Send + 'static>(
        &mut self,
        port: KeyPort,
        call: impl FnOnce(KeyPort) -> Result<T, String> + Send + 'static,
    ) -> mpsc::Receiver<Result<T, String>> {
        let (sender, receiver) = mpsc::channel();
        self.callers.push(std::thread::spawn(move || {
            let _ = sender.send(call(port));
        }));
        receiver
    }

    fn create_request(&mut self, origin: KeyOrigin, vault_id: &str) -> Entity {
        self.app
            .world_mut()
            .spawn((
                OperationBundle::try_new("vault.key.create")
                    .unwrap()
                    .running(),
                OperationRetained,
                KeyRequester(origin),
                VaultId(vault_id.to_string()),
                CreateKey,
                EcsKeyCall,
            ))
            .id()
    }

    fn store_request(&mut self, origin: KeyOrigin, vault_id: &str, key: &[u8]) -> Entity {
        self.app
            .world_mut()
            .spawn((
                OperationBundle::try_new("vault.key.store")
                    .unwrap()
                    .running(),
                OperationRetained,
                KeyRequester(origin),
                VaultId(vault_id.to_string()),
                StoreKey(Zeroizing::new(key.to_vec())),
                StoreKeyPending,
                EcsKeyCall,
            ))
            .id()
    }

    fn ecs_result(&mut self, request: Entity) -> Result<Zeroizing<Vec<u8>>, String> {
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get::<KeyOutcome>(request).is_some()
            })
            .expect("canonical key response did not complete");
        let outcome = self
            .app
            .world_mut()
            .entity_mut(request)
            .take::<KeyOutcome>()
            .unwrap();
        self.app.world_mut().despawn(request);
        outcome.result
    }

    fn result<T>(&mut self, receiver: &mpsc::Receiver<T>) -> T {
        let mut received = None;
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(5), |_| match receiver.try_recv() {
                Ok(result) => {
                    received = Some(result);
                    true
                }
                Err(mpsc::TryRecvError::Disconnected) => panic!("native caller disappeared"),
                Err(mpsc::TryRecvError::Empty) => false,
            })
            .expect("canonical key response did not complete");
        received.unwrap()
    }

    fn entered(&mut self, counter: &AtomicUsize) {
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(5), |_| {
                counter.load(Ordering::SeqCst) > 0
            })
            .expect("native request was not submitted");
    }

    fn owner(&mut self) -> Entity {
        let world = self.app.world_mut();
        world
            .query_filtered::<Entity, With<VaultKey>>()
            .single(world)
            .unwrap()
    }

    fn load_port(port: &KeyPort, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let (reply, response) = ChannelSender::bounded(1);
        port.load
            .send(LoadKeyRequest {
                origin: port.origin,
                vault_id: vault_id.to_string(),
                reply,
            })
            .map_err(|_| "Vault key operation retired".to_string())?;
        block_on(response.recv()).ok_or_else(|| "Vault key operation retired".to_string())?
    }

    fn observe_port(port: &KeyPort, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let (reply, response) = ChannelSender::bounded(1);
        port.observe
            .send(ObserveKeyRequest {
                origin: port.origin,
                vault_id: vault_id.to_string(),
                reply,
            })
            .map_err(|_| "Vault key operation retired".to_string())?;
        block_on(response.recv()).ok_or_else(|| "Vault key operation retired".to_string())?
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.app.world_mut().clear_entities();
        for caller in self.callers.drain(..) {
            let _ = caller.join();
        }
    }
}

#[test]
fn concurrent_accepted_loads_share_one_native_read() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    std::fs::write(temp.path().join("vault"), vec![7; 32]).unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let reads = files.reads.clone();
    let (release, gate) = mpsc::channel();
    *files.read_gate.lock().unwrap() = Some(gate);
    let mut scenario = Scenario::new(files);
    let mut replies = Vec::new();
    for _ in 0..8 {
        let port = scenario.caller();
        replies.push(scenario.request(port, |p| Scenario::load_port(&p, "vault")));
    }
    scenario.entered(&reads);
    Driver(&mut scenario.app).update_n(3);
    release.send(()).unwrap();
    for reply in replies {
        assert_eq!(*scenario.result(&reply).unwrap(), vec![7; 32]);
    }
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

#[test]
fn explicit_lock_refuses_silent_reopening_and_preserves_accepted_loans() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    std::fs::write(temp.path().join("vault"), vec![7; 32]).unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let reads = files.reads.clone();
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    let reply = scenario.request(port, |p| Scenario::load_port(&p, "vault"));
    let loan = scenario.result(&reply).unwrap();
    let owner = scenario.owner();
    scenario.app.world_mut().write_message(LockVault(owner));
    scenario.app.update();
    let port = scenario.caller();
    let reply = scenario.request(port, |p| Scenario::observe_port(&p, "vault"));
    assert!(scenario.result(&reply).is_err());
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    assert_eq!(*loan, vec![7; 32]);
    let port = scenario.caller();
    let reply = scenario.request(port, |p| Scenario::load_port(&p, "vault"));
    assert_eq!(*scenario.result(&reply).unwrap(), vec![7; 32]);
    assert_eq!(reads.load(Ordering::SeqCst), 2);
}

#[test]
fn canceled_before_admission_never_reads_native_storage() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let reads = files.reads.clone();
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    scenario
        .app
        .world()
        .get::<KeyCanceled>(port.origin.operation)
        .unwrap()
        .0
        .store(true, Ordering::Release);
    let reply = scenario.request(port, |p| Scenario::load_port(&p, "vault"));
    assert!(scenario.result(&reply).is_err());
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

#[test]
fn retired_namespace_drains_native_context_before_release() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    std::fs::write(temp.path().join("vault"), vec![7; 32]).unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let reads = files.reads.clone();
    let weak = Arc::downgrade(&files);
    let (release, gate) = mpsc::channel();
    *files.read_gate.lock().unwrap() = Some(gate);
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    let reply = scenario.request(port, |p| Scenario::load_port(&p, "vault"));
    scenario.entered(&reads);
    scenario.app.world_mut().despawn(scenario.namespace);
    assert!(scenario.result(&reply).is_err());
    assert!(weak.upgrade().is_some());
    release.send(()).unwrap();
    Driver(&mut scenario.app)
        .drive_until(Duration::from_secs(5), |_| weak.upgrade().is_none())
        .expect("native context remained after drain");
    assert!(
        scenario
            .app
            .world_mut()
            .query_filtered::<Entity, With<UnlockedKey>>()
            .iter(scenario.app.world())
            .next()
            .is_none()
    );
}

#[test]
fn failed_durable_creation_never_grants_an_unlocked_key() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    files.fail_write.store(true, Ordering::SeqCst);
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    let request = scenario.create_request(port.origin, "vault");
    assert!(scenario.ecs_result(request).is_err());
    assert!(!temp.path().join("vault").exists());
    let port = scenario.caller();
    let reply = scenario.request(port, |p| Scenario::observe_port(&p, "vault"));
    assert!(scenario.result(&reply).is_err());
}

#[test]
fn generated_key_is_published_after_durable_write_only() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let writes = files.writes.clone();
    let (release, gate) = mpsc::channel();
    *files.write_gate.lock().unwrap() = Some(gate);
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    let request = scenario.create_request(port.origin, "vault");
    scenario.entered(&writes);
    let owner = scenario.owner();
    assert!(scenario.app.world().get::<UnlockedKey>(owner).is_none());
    release.send(()).unwrap();
    let key = scenario.ecs_result(request).unwrap();
    assert_eq!(
        std::fs::read(temp.path().join("vault")).unwrap(),
        key.to_vec()
    );
    let port = scenario.caller();
    let reply = scenario.request(port, |p| Scenario::observe_port(&p, "vault"));
    assert_eq!(*scenario.result(&reply).unwrap(), *key);
}

#[test]
fn namespace_replacement_serializes_the_physical_key_path_until_drain() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    std::fs::write(temp.path().join("vault"), vec![7; 32]).unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let reads = files.reads.clone();
    let (release, gate) = mpsc::channel();
    *files.read_gate.lock().unwrap() = Some(gate);
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    let first = scenario.request(port, |p| Scenario::load_port(&p, "vault"));
    scenario.entered(&reads);
    {
        let g = &mut scenario
            .app
            .world_mut()
            .get_mut::<Generation<VaultNamespace>>(scenario.namespace)
            .unwrap();
        g.value = g.value.saturating_add(1);
        g.value
    };
    let port = scenario.caller();
    let replacement = scenario.request(port, |p| Scenario::load_port(&p, "vault"));
    assert!(scenario.result(&first).is_err());
    Driver(&mut scenario.app).update_n(3);
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    release.send(()).unwrap();
    assert_eq!(*scenario.result(&replacement).unwrap(), vec![7; 32]);
    assert_eq!(reads.load(Ordering::SeqCst), 2);
}

#[test]
fn a_revoked_store_permission_refuses_without_native_write() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let writes = files.writes.clone();
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    scenario
        .app
        .world_mut()
        .get_mut::<KeyPermissions>(port.origin.operation)
        .unwrap()
        .store = false;
    let request = scenario.store_request(port.origin, "vault", &[8; 32]);
    assert!(scenario.ecs_result(request).is_err());
    assert_eq!(writes.load(Ordering::SeqCst), 0);
}

#[test]
fn locking_during_native_read_discards_the_late_key() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    std::fs::write(temp.path().join("vault"), vec![7; 32]).unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let reads = files.reads.clone();
    let (release, gate) = mpsc::channel();
    *files.read_gate.lock().unwrap() = Some(gate);
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    let reply = scenario.request(port, |p| Scenario::load_port(&p, "vault"));
    scenario.entered(&reads);
    let owner = scenario.owner();
    scenario.app.world_mut().write_message(LockVault(owner));
    assert!(scenario.result(&reply).is_err());
    release.send(()).unwrap();
    Driver(&mut scenario.app)
        .drive_until(Duration::from_secs(5), |world| {
            world.get::<KeyLoading>(owner).is_none()
        })
        .unwrap();
    let port = scenario.caller();
    let reply = scenario.request(port, |p| Scenario::observe_port(&p, "vault"));
    assert!(scenario.result(&reply).is_err());
    assert!(scenario.app.world().get::<UnlockedKey>(owner).is_none());
}

#[test]
fn a_fresh_manifest_identity_cannot_receive_an_old_native_completion() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    std::fs::write(temp.path().join("vault"), vec![7; 32]).unwrap();
    std::fs::write(temp.path().join("replacement"), vec![8; 32]).unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let reads = files.reads.clone();
    let (release, gate) = mpsc::channel();
    *files.read_gate.lock().unwrap() = Some(gate);
    let mut scenario = Scenario::new(files);
    let port = scenario.caller();
    let old = scenario.request(port, |p| Scenario::load_port(&p, "vault"));
    scenario.entered(&reads);
    scenario
        .app
        .world_mut()
        .entity_mut(scenario.namespace)
        .insert(KeyManifest("replacement".into()));
    assert!(scenario.result(&old).is_err());
    let port = scenario.caller();
    let current = scenario.request(port, |p| Scenario::load_port(&p, "replacement"));
    assert_eq!(*scenario.result(&current).unwrap(), vec![8; 32]);
    release.send(()).unwrap();
    for _ in 0..20 {
        scenario.app.update();
        std::thread::sleep(Duration::from_millis(1));
    }
    let owner = scenario.owner();
    assert_eq!(
        scenario.app.world().get::<VaultId>(owner).unwrap().0,
        "replacement"
    );
    let port = scenario.caller();
    let current = scenario.request(port, |p| Scenario::observe_port(&p, "replacement"));
    assert_eq!(*scenario.result(&current).unwrap(), vec![8; 32]);
}

#[test]
fn lock_cutoff_refuses_pre_lock_port_even_after_later_unlock() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    std::fs::write(temp.path().join("vault"), vec![7; 32]).unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let mut scenario = Scenario::new(files);
    let first = scenario.caller();
    let pre_lock_idle = scenario.caller();
    let reply = scenario.request(first, |p| Scenario::load_port(&p, "vault"));
    assert_eq!(*scenario.result(&reply).unwrap(), vec![7; 32]);
    let owner = scenario.owner();
    scenario.app.world_mut().write_message(LockVault(owner));
    scenario.app.update();
    let post_lock = scenario.caller();
    let unlocked = scenario.request(post_lock, |p| Scenario::load_port(&p, "vault"));
    assert_eq!(*scenario.result(&unlocked).unwrap(), vec![7; 32]);
    let stale = scenario.request(pre_lock_idle, |p| Scenario::load_port(&p, "vault"));
    assert!(scenario.result(&stale).is_err());
}

#[test]
fn fresh_load_after_lock_waits_for_stale_read_drain_and_succeeds() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    std::fs::write(temp.path().join("vault"), vec![7; 32]).unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let reads = files.reads.clone();
    let (release, gate) = mpsc::channel();
    *files.read_gate.lock().unwrap() = Some(gate);
    let mut scenario = Scenario::new(files);
    let old_port = scenario.caller();
    let old_reply = scenario.request(old_port, |p| Scenario::load_port(&p, "vault"));
    scenario.entered(&reads);
    let owner = scenario.owner();
    scenario.app.world_mut().write_message(LockVault(owner));
    assert!(scenario.result(&old_reply).is_err());
    let fresh_port = scenario.caller();
    let fresh_reply = scenario.request(fresh_port, |p| Scenario::load_port(&p, "vault"));
    Driver(&mut scenario.app).update_n(3);
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    release.send(()).unwrap();
    assert_eq!(*scenario.result(&fresh_reply).unwrap(), vec![7; 32]);
    assert_eq!(reads.load(Ordering::SeqCst), 2);
}

#[test]
fn canceled_creator_with_load_only_waiter_refuses_native_write() {
    let temp = TempDir::new("vmux-vault-key").unwrap();
    let files = Arc::new(KeyFiles::new(temp.path().to_path_buf()));
    let generates = files.generates.clone();
    let writes = files.writes.clone();
    let (release, gate) = mpsc::channel();
    *files.generate_gate.lock().unwrap() = Some(gate);
    let mut scenario = Scenario::new(files);
    let creator = scenario.caller();
    let creator_op = creator.origin.operation;
    let create_req = scenario.create_request(creator.origin, "vault");
    scenario.entered(&generates);
    let reader = scenario.caller();
    scenario
        .app
        .world_mut()
        .get_mut::<KeyPermissions>(reader.origin.operation)
        .unwrap()
        .create = false;
    scenario
        .app
        .world_mut()
        .get_mut::<KeyPermissions>(reader.origin.operation)
        .unwrap()
        .store = false;
    let load_reply = scenario.request(reader, |p| Scenario::load_port(&p, "vault"));
    Driver(&mut scenario.app).update_n(3);
    scenario
        .app
        .world()
        .get::<KeyCanceled>(creator_op)
        .unwrap()
        .0
        .store(true, Ordering::Release);
    release.send(()).unwrap();
    assert!(scenario.ecs_result(create_req).is_err());
    assert!(scenario.result(&load_reply).is_err());
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    assert!(!temp.path().join("vault").exists());
}
