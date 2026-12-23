use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Generation, GenerationPlugin};
use vmux_transport::DeviceId;

use crate::storage::authorization::{
    AuthenticateDevice, AuthorizationFile, PairDevice, ResetAuthorization, RevalidateAuthorization,
    RevokeAuthorization, StoredAuthorizations, StoredDevice, Token, TokenHash,
};
pub use crate::storage::authorization::{
    AuthorizationOutcome, AuthorizedDevice, RemoteAuthorizationStore, RemoteAuthorizationStoreIo,
};
pub(crate) use crate::storage::authorization::{RemoteAuthorizationClient, RemoteAuthorizations};
pub use crate::storage::credential::{AccountRelayCredential, AccountRelayCredentialIo};
use crate::wake::ServiceWake;

pub struct RemoteAuthorizationPlugin;

impl Plugin for RemoteAuthorizationPlugin {
    fn build(&self, app: &mut App) {
        RemoteAuthorizations::add_channels(app);
        app.add_plugins(GenerationPlugin::<AuthorizationAuthority>::default())
            .add_systems(
                Update,
                (
                    sync_authority,
                    ApplyDeferred,
                    process_authentications,
                    ApplyDeferred,
                    process_revalidations,
                    process_mutations,
                )
                    .chain(),
            );
    }
}

#[derive(Component, Debug)]
pub(crate) struct AuthorizationAuthority {
    path: PathBuf,
    disk_fingerprint: Option<u64>,
    initialized: bool,
    last_sync_error: Option<String>,
}

impl AuthorizationAuthority {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            disk_fingerprint: None,
            initialized: false,
            last_sync_error: None,
        }
    }
}

pub(crate) struct AuthorizationChannels(RemoteAuthorizationStore);

impl AuthorizationChannels {
    pub(crate) fn open(
        wake: tokio::sync::mpsc::UnboundedSender<()>,
    ) -> (RemoteAuthorizations, impl Bundle) {
        Self(RemoteAuthorizationStore::current()).open_with_store(wake)
    }

    #[cfg(test)]
    pub(crate) fn with_store(store: RemoteAuthorizationStore) -> Self {
        Self(store)
    }

    pub(crate) fn open_with_store(
        self,
        wake: tokio::sync::mpsc::UnboundedSender<()>,
    ) -> (RemoteAuthorizations, impl Bundle) {
        let (senders, receivers) = RemoteAuthorizations::open_with_waker(ServiceWake::waker(wake));
        (
            senders,
            (
                AuthorizationAuthority::new(self.0.path),
                Generation::<AuthorizationAuthority>::default(),
                PairingCredential::default(),
                receivers,
            ),
        )
    }
}

#[derive(Component, Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PairingCredential(String);

#[derive(Component)]
struct AuthorizedDeviceEntity;

#[derive(Component, Clone, Debug, Eq, PartialEq)]
struct AuthorizedDeviceId(DeviceId);

#[derive(Component, Clone, Debug, Eq, PartialEq)]
struct DeviceTokenHash(TokenHash);

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
struct AuthorizedAt(i64);

#[derive(SystemParam)]
struct AuthorizedDevices<'w, 's> {
    devices: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static AuthorizedDeviceId,
            &'static mut DeviceTokenHash,
            &'static mut AuthorizedAt,
        ),
        With<AuthorizedDeviceEntity>,
    >,
    commands: Commands<'w, 's>,
}

impl AuthorizedDevices<'_, '_> {
    fn matches(&self, authority: Entity, client_id: &DeviceId, token: &str) -> bool {
        self.devices.iter().any(|(_, parent, id, hash, _)| {
            parent.parent() == authority && id.0 == *client_id && hash.0.matches(token)
        })
    }

    fn reconcile(&mut self, authority: Entity, stored_devices: Vec<StoredDevice>) {
        let mut incoming: HashMap<DeviceId, StoredDevice> =
            HashMap::with_capacity(stored_devices.len());
        for device in stored_devices {
            incoming.insert(device.id.clone(), device);
        }
        for (entity, parent, id, mut hash, mut authorized_at) in &mut self.devices {
            if parent.parent() != authority {
                continue;
            }
            if let Some(updated) = incoming.remove(&id.0) {
                if hash.0 != updated.token_hash {
                    hash.0 = updated.token_hash;
                }
                if authorized_at.0 != updated.authorized_at_unix {
                    authorized_at.0 = updated.authorized_at_unix;
                }
            } else {
                self.commands.entity(entity).despawn();
            }
        }
        for device in incoming.into_values() {
            self.commands.spawn((
                AuthorizedDeviceEntity,
                AuthorizedDeviceId(device.id),
                DeviceTokenHash(device.token_hash),
                AuthorizedAt(device.authorized_at_unix),
                ChildOf(authority),
            ));
        }
    }

    fn revoke(
        &mut self,
        authority_entity: Entity,
        authority: &mut AuthorizationAuthority,
        generation: &mut Generation<AuthorizationAuthority>,
        pairing: &PairingCredential,
        client_id: &DeviceId,
    ) -> std::io::Result<bool> {
        let outcome = AuthorizationFile::with_lock(&authority.path, || {
            let Some((_, mut stored)) = AuthorizationFile::read_or_migrate_locked(&authority.path)?
            else {
                return Ok(None);
            };
            let before = stored.devices.len();
            stored.devices.retain(|device| device.id != *client_id);
            if stored.devices.len() == before {
                return Ok(None);
            }
            stored.devices.sort_by(|left, right| left.id.cmp(&right.id));
            if stored.pairing_token.is_empty() {
                stored.pairing_token = pairing.0.clone();
            }
            let fingerprint = AuthorizationFile::write(&authority.path, &stored)?;
            Ok(Some((fingerprint, stored)))
        })?;
        let Some((fingerprint, stored)) = outcome else {
            return Ok(false);
        };
        self.reconcile(authority_entity, stored.devices);
        authority.disk_fingerprint = Some(fingerprint);
        {
            let g = generation;
            g.value = g.value.saturating_add(1);
            g.value
        };
        Ok(true)
    }

    fn reset(
        &mut self,
        authority_entity: Entity,
        authority: &mut AuthorizationAuthority,
        generation: &mut Generation<AuthorizationAuthority>,
        pairing: &mut PairingCredential,
    ) -> std::io::Result<()> {
        AuthorizationFile::with_lock(&authority.path, || {
            AuthorizationFile::remove(&authority.path)
        })?;
        for (entity, parent, _, _, _) in &self.devices {
            if parent.parent() == authority_entity {
                self.commands.entity(entity).despawn();
            }
        }
        pairing.0.clear();
        authority.disk_fingerprint = None;
        authority.initialized = false;
        {
            let g = generation;
            g.value = g.value.saturating_add(1);
            g.value
        };
        Ok(())
    }
}

fn sync_authority(
    mut authorities: Query<(
        Entity,
        &mut AuthorizationAuthority,
        &mut Generation<AuthorizationAuthority>,
        &mut PairingCredential,
    )>,
    mut devices: AuthorizedDevices,
    pending_auth: Query<(), With<AuthenticateDevice>>,
    pending_pair: Query<(), With<PairDevice>>,
    pending_reval: Query<(), With<RevalidateAuthorization>>,
    pending_revoke: Query<(), With<RevokeAuthorization>>,
    pending_reset: Query<(), With<ResetAuthorization>>,
) {
    let has_pending = !pending_auth.is_empty()
        || !pending_pair.is_empty()
        || !pending_reval.is_empty()
        || !pending_revoke.is_empty()
        || !pending_reset.is_empty();
    for (authority_entity, mut authority, mut generation, mut pairing) in &mut authorities {
        if authority.initialized && !has_pending {
            continue;
        }
        authority.last_sync_error = None;
        let loaded = match AuthorizationFile::read(&authority.path) {
            Ok(Some((fingerprint, stored))) => {
                if authority.initialized && authority.disk_fingerprint == Some(fingerprint) {
                    continue;
                }
                (fingerprint, stored)
            }
            Ok(None) => {
                let result = AuthorizationFile::with_lock(&authority.path, || {
                    if let Some(existing) =
                        AuthorizationFile::read_or_migrate_locked(&authority.path)?
                    {
                        return Ok(existing);
                    }
                    let stored = StoredAuthorizations::new();
                    let fingerprint = AuthorizationFile::write(&authority.path, &stored)?;
                    Ok((fingerprint, stored))
                });
                match result {
                    Ok(loaded) => loaded,
                    Err(error) => {
                        authority.last_sync_error = Some(error.to_string());
                        continue;
                    }
                }
            }
            Err(error) => {
                authority.last_sync_error = Some(error.to_string());
                continue;
            }
        };
        let (fingerprint, stored) = loaded;
        pairing.0 = stored.pairing_token;
        devices.reconcile(authority_entity, stored.devices);
        authority.disk_fingerprint = Some(fingerprint);
        authority.initialized = true;
        {
            let g = &mut generation;
            g.value = g.value.saturating_add(1);
            g.value
        };
    }
}

#[derive(SystemParam)]
struct DevicePairing<'w, 's> {
    devices: AuthorizedDevices<'w, 's>,
}

impl DevicePairing<'_, '_> {
    fn pair(
        &mut self,
        authority_entity: Entity,
        authority: &mut AuthorizationAuthority,
        generation: &mut Generation<AuthorizationAuthority>,
        pairing: &mut PairingCredential,
        presented_pairing_token: &str,
        client_id: &DeviceId,
    ) -> std::io::Result<Option<AuthorizationOutcome>> {
        let device_token = Token::generate();
        let token_hash = TokenHash::of(&device_token);
        let authorized_at_unix = chrono::Utc::now().timestamp();
        let next_pairing_token = Token::generate();
        let locked = AuthorizationFile::with_lock(&authority.path, || {
            let Some((fingerprint, mut stored)) =
                AuthorizationFile::read_or_migrate_locked(&authority.path)?
            else {
                return Ok(None);
            };
            if stored.pairing_token.is_empty()
                || !Token::secure_eq(presented_pairing_token, &stored.pairing_token)
            {
                return Ok(Some((fingerprint, stored, false)));
            }
            stored.pairing_token = next_pairing_token.clone();
            stored.devices.retain(|device| device.id != *client_id);
            stored.devices.push(StoredDevice {
                id: client_id.clone(),
                token_hash: token_hash.clone(),
                authorized_at_unix,
            });
            stored.devices.sort_by(|left, right| left.id.cmp(&right.id));
            let fingerprint = AuthorizationFile::write(&authority.path, &stored)?;
            Ok(Some((fingerprint, stored, true)))
        })?;
        let Some((fingerprint, stored, paired)) = locked else {
            self.devices.reconcile(authority_entity, Vec::new());
            pairing.0.clear();
            authority.disk_fingerprint = None;
            {
                let g = generation;
                g.value = g.value.saturating_add(1);
                g.value
            };
            return Ok(None);
        };
        self.devices.reconcile(authority_entity, stored.devices);
        pairing.0 = stored.pairing_token;
        authority.disk_fingerprint = Some(fingerprint);
        {
            let g = generation;
            g.value = g.value.saturating_add(1);
            g.value
        };
        if !paired {
            return Ok(None);
        }
        Ok(Some(AuthorizationOutcome::Paired { device_token }))
    }
}

fn process_authentications(
    mut authorities: Single<(
        Entity,
        &mut AuthorizationAuthority,
        &mut Generation<AuthorizationAuthority>,
        &mut PairingCredential,
    )>,
    mut pairing_ops: DevicePairing,
    mut device_auths: Query<(Entity, &mut AuthenticateDevice)>,
    mut pairings: Query<(Entity, &mut PairDevice)>,
    mut commands: Commands,
) {
    let (authority_entity, authority, generation, pairing) = &mut *authorities;
    for (request_entity, mut request) in &mut device_auths {
        let outcome = if let Some(error) = &authority.last_sync_error {
            Err(std::io::Error::other(error.clone()))
        } else {
            Ok(pairing_ops
                .devices
                .matches(*authority_entity, &request.client_id, &request.device_token)
                .then_some(AuthorizationOutcome::Accepted))
        };
        if let Some(response) = request.response.take() {
            let _ = response.send(outcome);
        }
        commands.entity(request_entity).despawn();
    }
    for (request_entity, mut request) in &mut pairings {
        let outcome = if let Some(error) = &authority.last_sync_error {
            Err(std::io::Error::other(error.clone()))
        } else if pairing.0.is_empty() || !Token::secure_eq(&request.pairing_token, &pairing.0) {
            Ok(None)
        } else {
            pairing_ops.pair(
                *authority_entity,
                authority,
                generation,
                pairing,
                &request.pairing_token,
                &request.client_id,
            )
        };
        if let Some(response) = request.response.take() {
            let _ = response.send(outcome);
        }
        commands.entity(request_entity).despawn();
    }
}

fn process_revalidations(
    authority: Single<(Entity, &AuthorizationAuthority)>,
    devices: AuthorizedDevices,
    mut revalidations: Query<(Entity, &mut RevalidateAuthorization)>,
    mut commands: Commands,
) {
    let (authority_entity, authority) = *authority;
    for (request_entity, mut request) in &mut revalidations {
        let outcome = if let Some(error) = &authority.last_sync_error {
            Err(std::io::Error::other(error.clone()))
        } else {
            Ok(devices.matches(authority_entity, &request.client_id, &request.device_token))
        };
        if let Some(response) = request.response.take() {
            let _ = response.send(outcome);
        }
        commands.entity(request_entity).despawn();
    }
}

fn process_mutations(
    mut authorities: Single<(
        Entity,
        &mut AuthorizationAuthority,
        &mut Generation<AuthorizationAuthority>,
        &mut PairingCredential,
    )>,
    mut devices: AuthorizedDevices,
    mut revokes: Query<(Entity, &mut RevokeAuthorization)>,
    mut resets: Query<(Entity, &mut ResetAuthorization)>,
    mut commands: Commands,
) {
    let (authority_entity, authority, generation, pairing) = &mut *authorities;
    for (request_entity, mut request) in &mut revokes {
        let outcome = if let Some(error) = &authority.last_sync_error {
            Err(std::io::Error::other(error.clone()))
        } else {
            devices.revoke(
                *authority_entity,
                authority,
                generation,
                pairing,
                &request.client_id,
            )
        };
        if let Some(response) = request.response.take() {
            let _ = response.send(outcome);
        }
        commands.entity(request_entity).despawn();
    }
    for (request_entity, mut request) in &mut resets {
        let outcome = devices.reset(*authority_entity, authority, generation, pairing);
        if let Some(response) = request.response.take() {
            let _ = response.send(outcome);
        }
        commands.entity(request_entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::{mpsc, oneshot};

    use super::*;

    struct AuthorityFixture {
        _directory: tempfile::TempDir,
        store: RemoteAuthorizationStore,
        app: App,
        authority: Entity,
    }

    impl AuthorityFixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let store = RemoteAuthorizationStore::new(directory.path().join("authorizations.ron"));
            let (wake, _) = mpsc::unbounded_channel();
            let (_client, bundle) =
                AuthorizationChannels::with_store(store.clone()).open_with_store(wake);
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                RemoteAuthorizationPlugin,
            ));
            let authority = app.world_mut().spawn(bundle).id();
            app.update();
            Self {
                _directory: directory,
                store,
                app,
                authority,
            }
        }

        fn pairing_token(&self) -> String {
            self.app
                .world()
                .get::<PairingCredential>(self.authority)
                .unwrap()
                .0
                .clone()
        }

        fn generation(&self) -> u64 {
            self.app
                .world()
                .get::<Generation<AuthorizationAuthority>>(self.authority)
                .unwrap()
                .value
        }

        fn device_ids(&mut self) -> Vec<DeviceId> {
            let authority = self.authority;
            let mut query = self
                .app
                .world_mut()
                .query_filtered::<(&ChildOf, &AuthorizedDeviceId), With<AuthorizedDeviceEntity>>();
            let mut ids = Vec::new();
            for (parent, id) in query.iter(self.app.world()) {
                if parent.parent() == authority {
                    ids.push(id.0.clone());
                }
            }
            ids.sort();
            ids
        }

        fn pair(
            &mut self,
            client_id: DeviceId,
            pairing_token: String,
        ) -> std::io::Result<Option<AuthorizationOutcome>> {
            let (response, mut receiver) = oneshot::channel();
            self.app.world_mut().spawn(PairDevice {
                client_id,
                pairing_token,
                response: Some(response),
            });
            self.app.update();
            receiver.try_recv().unwrap()
        }

        fn authorizes(&mut self, client_id: DeviceId, device_token: &str) -> std::io::Result<bool> {
            let (response, mut receiver) = oneshot::channel();
            self.app.world_mut().spawn(RevalidateAuthorization {
                client_id,
                device_token: device_token.to_string(),
                response: Some(response),
            });
            self.app.update();
            receiver.try_recv().unwrap()
        }

        fn revoke(&mut self, client_id: DeviceId) -> std::io::Result<bool> {
            let (response, mut receiver) = oneshot::channel();
            self.app.world_mut().spawn(RevokeAuthorization {
                client_id,
                response: Some(response),
            });
            self.app.update();
            receiver.try_recv().unwrap()
        }
    }

    #[test]
    fn pairing_issues_a_device_token_and_rotates_the_pairing_token() {
        let mut fixture = AuthorityFixture::new();
        let pairing_token = fixture.pairing_token();
        let initial_generation = fixture.generation();
        let client = DeviceId::new("phone-a");
        let outcome = fixture
            .pair(client.clone(), pairing_token.clone())
            .unwrap()
            .unwrap();
        let AuthorizationOutcome::Paired { device_token } = outcome else {
            panic!("pairing did not issue a device token")
        };

        assert!(fixture.authorizes(client.clone(), &device_token).unwrap());
        assert_eq!(fixture.device_ids(), vec![client]);
        assert_ne!(fixture.pairing_token(), pairing_token);
        assert!(fixture.generation() > initial_generation);
        assert_eq!(
            fixture
                .pair(DeviceId::new("phone-b"), pairing_token)
                .unwrap(),
            None
        );
    }

    #[test]
    fn each_device_has_an_independent_revocable_token() {
        let mut fixture = AuthorityFixture::new();
        let first = DeviceId::new("phone-a");
        let second = DeviceId::new("phone-b");
        let first_pairing = fixture.pairing_token();
        let AuthorizationOutcome::Paired {
            device_token: first_token,
        } = fixture.pair(first.clone(), first_pairing).unwrap().unwrap()
        else {
            panic!("first pairing failed")
        };
        let second_pairing = fixture.pairing_token();
        let AuthorizationOutcome::Paired {
            device_token: second_token,
        } = fixture
            .pair(second.clone(), second_pairing)
            .unwrap()
            .unwrap()
        else {
            panic!("second pairing failed")
        };

        assert!(fixture.revoke(first.clone()).unwrap());
        assert!(!fixture.authorizes(first, &first_token).unwrap());
        assert!(fixture.authorizes(second.clone(), &second_token).unwrap());
        assert_eq!(fixture.device_ids(), vec![second]);
    }

    #[test]
    fn external_store_revocation_reconciles_canonical_entities() {
        let mut fixture = AuthorityFixture::new();
        let client = DeviceId::new("phone-a");
        let pairing = fixture.pairing_token();
        let AuthorizationOutcome::Paired { device_token } =
            fixture.pair(client.clone(), pairing).unwrap().unwrap()
        else {
            panic!("pairing failed")
        };
        let generation_before = fixture.generation();

        assert!(
            RemoteAuthorizationStoreIo(&fixture.store)
                .revoke(&client)
                .unwrap()
        );
        assert!(!fixture.authorizes(client, &device_token).unwrap());
        assert!(fixture.device_ids().is_empty());
        assert!(fixture.generation() > generation_before);
    }

    #[test]
    fn pairing_rejects_token_when_store_file_is_rotated_or_deleted_under_toctou() {
        let mut fixture = AuthorityFixture::new();
        let stale_pairing = fixture.pairing_token();
        let path = fixture.store.path.clone();

        let rotated = StoredAuthorizations {
            version: 1,
            pairing_token: Token::generate(),
            devices: Vec::new(),
        };
        AuthorizationFile::write(&path, &rotated).unwrap();
        assert_eq!(
            fixture
                .pair(DeviceId::new("phone-rotated"), stale_pairing.clone())
                .unwrap(),
            None
        );
        assert!(fixture.device_ids().is_empty());
        assert_eq!(fixture.pairing_token(), rotated.pairing_token);

        let before_delete = fixture.pairing_token();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            fixture
                .pair(DeviceId::new("phone-deleted"), before_delete.clone())
                .unwrap(),
            None
        );
        assert!(fixture.device_ids().is_empty());
        assert_ne!(fixture.pairing_token(), before_delete);
    }
}
