use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::time::{UnixEpoch, WallClock};
use vmux_ecs::{Generation, GenerationPlugin};
use vmux_transport::DeviceId;

use crate::platform::LockedAuthorizationFile;
use crate::storage::authorization::{
    AuthenticateDevice, AuthorizationFile, AuthorizationWriteFn, PairDevice,
    RevalidateAuthorization, StoredAuthorizations, StoredDevice, Token, TokenHash,
};
pub use crate::storage::authorization::{
    AuthorizationOutcome, AuthorizedDevice, RemoteAuthorizationStore, RemoteAuthorizationStoreIo,
};
pub(crate) use crate::storage::authorization::{RemoteAuthorizationClient, RemoteAuthorizations};
pub use crate::storage::credential::{AccountRelayCredential, AccountRelayCredentialIo};

pub(crate) struct RemoteAuthPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Sync,
    Authenticate,
    Pair,
    Revalidate,
}

impl Plugin for RemoteAuthPlugin {
    fn build(&self, app: &mut App) {
        RemoteAuthorizations::add_channels(app);
        app.add_plugins(GenerationPlugin::<AuthorizationAuthority>::default())
            .configure_sets(
                Update,
                (
                    Phase::Sync,
                    Phase::Authenticate,
                    Phase::Pair,
                    Phase::Revalidate,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    sync_authority.in_set(Phase::Sync),
                    authenticate_devices.in_set(Phase::Authenticate),
                    pair_devices.in_set(Phase::Pair),
                    revalidate_authorizations.in_set(Phase::Revalidate),
                ),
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

impl From<PathBuf> for AuthorizationAuthority {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            disk_fingerprint: None,
            initialized: false,
            last_sync_error: None,
        }
    }
}

#[derive(Bundle)]
pub(crate) struct AuthorizationAuthorityBundle {
    authority: AuthorizationAuthority,
    generation: Generation<AuthorizationAuthority>,
    pairing: PairingCredential,
}

impl From<PathBuf> for AuthorizationAuthorityBundle {
    fn from(path: PathBuf) -> Self {
        Self {
            authority: AuthorizationAuthority::from(path),
            generation: Generation::<AuthorizationAuthority>::default(),
            pairing: PairingCredential::default(),
        }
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

fn sync_authority(
    mut authorities: Populated<(
        Entity,
        &mut AuthorizationAuthority,
        &mut Generation<AuthorizationAuthority>,
        &mut PairingCredential,
    )>,
    mut devices: Query<
        (
            Entity,
            &ChildOf,
            &AuthorizedDeviceId,
            &mut DeviceTokenHash,
            &mut AuthorizedAt,
        ),
        With<AuthorizedDeviceEntity>,
    >,
    pending_auth: Query<(), With<AuthenticateDevice>>,
    pending_pair: Query<(), With<PairDevice>>,
    pending_reval: Query<(), With<RevalidateAuthorization>>,
    mut commands: Commands,
) {
    let has_pending =
        !pending_auth.is_empty() || !pending_pair.is_empty() || !pending_reval.is_empty();
    for (authority_entity, mut authority, mut generation, mut pairing) in &mut authorities {
        if authority.initialized && !has_pending {
            continue;
        }
        authority.last_sync_error = None;
        let loaded = match Option::<(u64, StoredAuthorizations)>::try_from(&AuthorizationFile(
            authority.path.clone(),
        )) {
            Ok(Some((fingerprint, stored))) => {
                if authority.initialized && authority.disk_fingerprint == Some(fingerprint) {
                    continue;
                }
                (fingerprint, stored)
            }
            Ok(None) => {
                let result = (|| -> io::Result<(u64, StoredAuthorizations)> {
                    let _lock = LockedAuthorizationFile::try_from(authority.path.as_path())?.0;
                    if let Some(existing) = Option::<(u64, StoredAuthorizations)>::try_from(
                        AuthorizationFile(authority.path.clone()),
                    )? {
                        return Ok(existing);
                    }
                    let stored = StoredAuthorizations::default();
                    let file = AuthorizationFile(authority.path.clone());
                    let fingerprint = AuthorizationWriteFn::from(&file)(&stored)?;
                    Ok((fingerprint, stored))
                })();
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
        let mut incoming: HashMap<DeviceId, StoredDevice> = stored
            .devices
            .into_iter()
            .map(|device| (device.id.clone(), device))
            .collect();
        for (entity, parent, id, mut hash, mut authorized_at) in &mut devices {
            if parent.parent() != authority_entity {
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
                commands.entity(entity).despawn();
            }
        }
        for device in incoming.into_values() {
            commands.spawn((
                AuthorizedDeviceEntity,
                AuthorizedDeviceId(device.id),
                DeviceTokenHash(device.token_hash),
                AuthorizedAt(device.authorized_at_unix),
                ChildOf(authority_entity),
            ));
        }
        authority.disk_fingerprint = Some(fingerprint);
        authority.initialized = true;
        generation.value = generation.value.saturating_add(1);
    }
}

fn authenticate_devices(
    authority: Single<(Entity, &AuthorizationAuthority)>,
    devices: Query<(&ChildOf, &AuthorizedDeviceId, &DeviceTokenHash), With<AuthorizedDeviceEntity>>,
    mut device_auths: Populated<(Entity, &mut AuthenticateDevice)>,
    mut commands: Commands,
) {
    let (authority_entity, authority) = *authority;
    for (request_entity, mut request) in &mut device_auths {
        let outcome = if let Some(error) = &authority.last_sync_error {
            Err(io::Error::other(error.clone()))
        } else {
            let matched = devices.iter().any(|(parent, id, hash)| {
                parent.parent() == authority_entity
                    && id.0 == request.client_id
                    && hash.0 == request.device_token.as_str()
            });
            Ok(matched.then_some(AuthorizationOutcome::Accepted))
        };
        if let Some(response) = request.response.take() {
            let _ = response.send(outcome);
        }
        commands.entity(request_entity).despawn();
    }
}

fn pair_devices(
    mut authorities: Single<(
        Entity,
        &mut AuthorizationAuthority,
        &mut Generation<AuthorizationAuthority>,
        &mut PairingCredential,
    )>,
    mut devices: Query<
        (
            Entity,
            &ChildOf,
            &AuthorizedDeviceId,
            &mut DeviceTokenHash,
            &mut AuthorizedAt,
        ),
        With<AuthorizedDeviceEntity>,
    >,
    mut pairings: Populated<(Entity, &mut PairDevice)>,
    mut commands: Commands,
) {
    let (authority_entity, authority, generation, pairing) = &mut *authorities;
    for (request_entity, mut request) in &mut pairings {
        let mut reconciled: Option<Vec<StoredDevice>> = None;
        let outcome = if let Some(error) = &authority.last_sync_error {
            Err(io::Error::other(error.clone()))
        } else if pairing.0.is_empty() || Token(request.pairing_token.clone()) != *pairing.0 {
            Ok(None)
        } else {
            let device_token = Token::default().0;
            let token_hash = TokenHash::from(device_token.as_str());
            let authorized_at_unix = UnixEpoch::from(WallClock).secs;
            let next_pairing_token = Token::default().0;
            let locked = (|| -> io::Result<Option<(u64, StoredAuthorizations, bool)>> {
                let _lock = LockedAuthorizationFile::try_from(authority.path.as_path())?.0;
                let Some((fingerprint, mut stored)) =
                    Option::<(u64, StoredAuthorizations)>::try_from(AuthorizationFile(
                        authority.path.clone(),
                    ))?
                else {
                    return Ok(None);
                };
                if stored.pairing_token.is_empty()
                    || Token(request.pairing_token.clone()) != *stored.pairing_token
                {
                    return Ok(Some((fingerprint, stored, false)));
                }
                stored.pairing_token = next_pairing_token.clone();
                stored
                    .devices
                    .retain(|device| device.id != request.client_id);
                stored.devices.push(StoredDevice {
                    id: request.client_id.clone(),
                    token_hash: token_hash.clone(),
                    authorized_at_unix,
                });
                stored.devices.sort_by(|left, right| left.id.cmp(&right.id));
                let file = AuthorizationFile(authority.path.clone());
                let fingerprint = AuthorizationWriteFn::from(&file)(&stored)?;
                Ok(Some((fingerprint, stored, true)))
            })();
            match locked {
                Err(error) => Err(error),
                Ok(None) => {
                    reconciled = Some(Vec::new());
                    pairing.0.clear();
                    authority.disk_fingerprint = None;
                    generation.value = generation.value.saturating_add(1);
                    Ok(None)
                }
                Ok(Some((fingerprint, stored, paired))) => {
                    reconciled = Some(stored.devices);
                    pairing.0 = stored.pairing_token;
                    authority.disk_fingerprint = Some(fingerprint);
                    generation.value = generation.value.saturating_add(1);
                    Ok(paired.then_some(AuthorizationOutcome::Paired { device_token }))
                }
            }
        };
        if let Some(stored_devices) = reconciled {
            let mut incoming: HashMap<DeviceId, StoredDevice> = stored_devices
                .into_iter()
                .map(|device| (device.id.clone(), device))
                .collect();
            for (entity, parent, id, mut hash, mut authorized_at) in &mut devices {
                if parent.parent() != *authority_entity {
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
                    commands.entity(entity).despawn();
                }
            }
            for device in incoming.into_values() {
                commands.spawn((
                    AuthorizedDeviceEntity,
                    AuthorizedDeviceId(device.id),
                    DeviceTokenHash(device.token_hash),
                    AuthorizedAt(device.authorized_at_unix),
                    ChildOf(*authority_entity),
                ));
            }
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(outcome);
        }
        commands.entity(request_entity).despawn();
    }
}

fn revalidate_authorizations(
    authority: Single<(Entity, &AuthorizationAuthority)>,
    devices: Query<(&ChildOf, &AuthorizedDeviceId, &DeviceTokenHash), With<AuthorizedDeviceEntity>>,
    mut revalidations: Populated<(Entity, &mut RevalidateAuthorization)>,
    mut commands: Commands,
) {
    let (authority_entity, authority) = *authority;
    for (request_entity, mut request) in &mut revalidations {
        let outcome = if let Some(error) = &authority.last_sync_error {
            Err(io::Error::other(error.clone()))
        } else {
            Ok(devices.iter().any(|(parent, id, hash)| {
                parent.parent() == authority_entity
                    && id.0 == request.client_id
                    && hash.0 == request.device_token.as_str()
            }))
        };
        if let Some(response) = request.response.take() {
            let _ = response.send(outcome);
        }
        commands.entity(request_entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::task::Waker;

    use tokio::sync::{mpsc, oneshot};
    use vmux_test::TempDir;

    use super::*;
    use crate::storage::authorization::RevokeDeviceFn;
    use crate::wake::ServiceWake;

    struct AuthorityFixture {
        _directory: TempDir,
        store: RemoteAuthorizationStore,
        app: App,
        authority: Entity,
    }

    impl AuthorityFixture {
        fn new() -> Self {
            let directory = TempDir::new("vmux-svc-auth").unwrap();
            let store = RemoteAuthorizationStore::from(directory.join("authorizations.ron"));
            let (wake, _) = mpsc::unbounded_channel();
            let (_client, receivers) =
                RemoteAuthorizations::open_with_waker(Waker::from(ServiceWake(wake)));
            let bundle = (
                AuthorizationAuthorityBundle::from(store.path.clone()),
                receivers,
            );
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                RemoteAuthPlugin,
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
        ) -> io::Result<Option<AuthorizationOutcome>> {
            let (response, mut receiver) = oneshot::channel();
            self.app.world_mut().spawn(PairDevice {
                client_id,
                pairing_token,
                response: Some(response),
            });
            self.app.update();
            receiver.try_recv().unwrap()
        }

        fn authorizes(&mut self, client_id: DeviceId, device_token: &str) -> io::Result<bool> {
            let (response, mut receiver) = oneshot::channel();
            self.app.world_mut().spawn(RevalidateAuthorization {
                client_id,
                device_token: device_token.to_string(),
                response: Some(response),
            });
            self.app.update();
            receiver.try_recv().unwrap()
        }

        fn revoke(&mut self, client_id: DeviceId) -> io::Result<bool> {
            let io = RemoteAuthorizationStoreIo(&self.store);
            RevokeDeviceFn::from(&io)(&client_id)
        }
    }

    #[test]
    fn pairing_issues_a_device_token_and_rotates_the_pairing_token() {
        let mut fixture = AuthorityFixture::new();
        let pairing_token = fixture.pairing_token();
        let initial_generation = fixture.generation();
        let client = DeviceId::from("phone-a");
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
                .pair(DeviceId::from("phone-b"), pairing_token)
                .unwrap(),
            None
        );
    }

    #[test]
    fn each_device_has_an_independent_revocable_token() {
        let mut fixture = AuthorityFixture::new();
        let first = DeviceId::from("phone-a");
        let second = DeviceId::from("phone-b");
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
        let client = DeviceId::from("phone-a");
        let pairing = fixture.pairing_token();
        let AuthorizationOutcome::Paired { device_token } =
            fixture.pair(client.clone(), pairing).unwrap().unwrap()
        else {
            panic!("pairing failed")
        };
        let generation_before = fixture.generation();

        assert!(
            RevokeDeviceFn::from(&RemoteAuthorizationStoreIo(&fixture.store))(&client).unwrap()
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
            pairing_token: Token::default().0,
            devices: Vec::new(),
        };
        let file = AuthorizationFile(path.clone());
        AuthorizationWriteFn::from(&file)(&rotated).unwrap();
        assert_eq!(
            fixture
                .pair(DeviceId::from("phone-rotated"), stale_pairing.clone())
                .unwrap(),
            None
        );
        assert!(fixture.device_ids().is_empty());
        assert_eq!(fixture.pairing_token(), rotated.pairing_token);

        let before_delete = fixture.pairing_token();
        fs::remove_file(&path).unwrap();
        assert_eq!(
            fixture
                .pair(DeviceId::from("phone-deleted"), before_delete.clone())
                .unwrap(),
            None
        );
        assert!(fixture.device_ids().is_empty());
        assert_ne!(fixture.pairing_token(), before_delete);
    }
}
