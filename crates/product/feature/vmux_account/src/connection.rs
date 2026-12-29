use std::fmt;
#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use std::fmt::Write;
#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use std::path::PathBuf;
#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use std::str;
#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use std::time::Instant;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use ring::signature::{Ed25519KeyPair, KeyPair};
use uuid::Uuid;
use vmux_job::JobSet;
#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use zeroize::Zeroizing;

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use crate::Failure;
use crate::Set;
#[cfg(feature = "cloud")]
use crate::cloud::transport::NativePeer;
#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use crate::wire::Request;
pub use vmux_contract::account::{
    Authorization, CancelConnectRequest, CloudAvailable, ConnectRequest, Connection,
    ConnectionError, DisconnectRequest, Disconnecting, Phase,
};

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
mod handshake;
mod intent;

pub(crate) struct ConnectionPlugin;

impl bevy_app::Plugin for ConnectionPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "cloud")]
        app.add_observer(attach_native_peer)
            .add_message::<crate::sync::ListRequest>()
            .add_message::<crate::sync::UploadRequest>();
        app.add_message::<ConnectRequest>()
            .add_message::<CancelConnectRequest>()
            .add_message::<DisconnectRequest>()
            .add_plugins(intent::IntentPlugin);
        #[cfg(any(feature = "cloud", all(test, feature = "local")))]
        app.add_message::<OpenRequest>()
            .add_message::<KeyRequest>()
            .add_message::<SendRequest>()
            .add_message::<PollRequest>()
            .configure_sets(
                Update,
                (Flow::Intent, Flow::Progress)
                    .chain()
                    .after(JobSet::Apply)
                    .before(Set::Receive),
            )
            .add_plugins(handshake::HandshakePlugin);
        #[cfg(not(any(feature = "cloud", all(test, feature = "local"))))]
        app.configure_sets(
            Update,
            Flow::Intent.after(JobSet::Apply).before(Set::Receive),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Flow {
    Intent,
    #[cfg(any(feature = "cloud", all(test, feature = "local")))]
    Progress,
}

#[derive(Component, Clone, PartialEq, Eq)]
#[component(immutable)]
pub struct Server {
    pub host: String,
    pub port: u16,
}

impl fmt::Display for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

#[cfg(feature = "cloud")]
fn attach_native_peer(
    trigger: On<Add<Connection>>,
    peers: Query<(), With<NativePeer>>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    if !peers.contains(entity) {
        commands.entity(entity).try_insert(NativePeer);
    }
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Message)]
pub(crate) struct OpenRequest {
    pub entity: Entity,
    pub server: Server,
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Message)]
pub(crate) struct KeyRequest {
    pub entity: Entity,
    pub data: PathBuf,
    pub scope: String,
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Message)]
pub(crate) struct SendRequest {
    pub entity: Entity,
    pub request: Request,
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Message)]
pub(crate) struct PollRequest {
    pub entity: Entity,
    pub seconds: u64,
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
pub(crate) struct KeyMaterial {
    pub id: Uuid,
    pub seed: Zeroizing<[u8; 32]>,
    pub reused: bool,
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct DeviceKey {
    pub id: Uuid,
    pub seed: Zeroizing<[u8; 32]>,
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
impl From<KeyMaterial> for DeviceKey {
    fn from(key: KeyMaterial) -> Self {
        Self {
            id: key.id,
            seed: key.seed,
        }
    }
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
pub(crate) struct PublicKeyHex(pub(crate) String);

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
impl TryFrom<&DeviceKey> for PublicKeyHex {
    type Error = String;

    fn try_from(device: &DeviceKey) -> Result<Self, Self::Error> {
        let key = Ed25519KeyPair::from_seed_unchecked(device.seed.as_ref())
            .map_err(|_| "invalid device key".to_string())?;
        Ok(Self(HexText::from(key.public_key().as_ref()).0))
    }
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
pub(crate) struct ChallengeSignature(pub(crate) String);

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
impl TryFrom<(&DeviceKey, &str)> for ChallengeSignature {
    type Error = String;

    fn try_from((device, nonce): (&DeviceKey, &str)) -> Result<Self, Self::Error> {
        let nonce = ChallengeNonce::try_from(nonce)?;
        let key = Ed25519KeyPair::from_seed_unchecked(device.seed.as_ref())
            .map_err(|_| "invalid device key".to_string())?;
        Ok(Self(HexText::from(key.sign(&nonce.0).as_ref()).0))
    }
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
struct HexText(String);

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
impl From<&[u8]> for HexText {
    fn from(bytes: &[u8]) -> Self {
        let mut text = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(text, "{byte:02x}");
        }
        Self(text)
    }
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
struct ChallengeNonce([u8; 32]);

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
impl TryFrom<&str> for ChallengeNonce {
    type Error = String;

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        let err = || "invalid account challenge".to_string();
        if text.len() != 64 || !text.is_ascii() {
            return Err(err());
        }
        let mut bytes = [0u8; 32];
        for (slot, pair) in bytes.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
            let segment = str::from_utf8(pair).map_err(|_| err())?;
            *slot = u8::from_str_radix(segment, 16).map_err(|_| err())?;
        }
        Ok(Self(bytes))
    }
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct KeyPrepared(pub Option<Result<KeyMaterial, String>>);

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct TransportReady;

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct Grant {
    pub code: String,
    pub expires: Instant,
    pub interval: u64,
}

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct Authorized;

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct Waiting;

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct Slowed;

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct PollReady;

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct SessionToken(pub String);

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct Registered;

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct Challenge(pub String);

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct Verified;

#[derive(Component)]
pub(crate) struct RemoteAccount(pub Uuid);

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
#[derive(Component)]
pub(crate) struct Rejected(pub Failure);

#[derive(Component)]
pub(super) struct PendingBinding(pub(super) Uuid);
