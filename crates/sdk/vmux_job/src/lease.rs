use std::collections::HashMap;
use std::hash::Hash;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::Clock;

#[vmux_ecs::system_set]
pub enum LeaseSet {
    Expire,
    Release,
    Renew,
    Acquire,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LeaseKey<T: Clone + Eq + Hash + Send + Sync + 'static>(pub T);

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LeaseHolder(pub String);

impl From<String> for LeaseHolder {
    fn from(holder: String) -> Self {
        Self(holder)
    }
}

impl From<&str> for LeaseHolder {
    fn from(holder: &str) -> Self {
        Self(holder.to_string())
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeaseExpiry {
    pub expires_at_ms: u64,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LeaseState {
    Active,
    Expired,
    Released,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaseDenialReason {
    HeldByOther { current_holder: String },
    NotFound,
    NotActive { state: LeaseState },
    InvalidTtl,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct AcquireLeaseRequest<T: Clone + Eq + Hash + Send + Sync + 'static> {
    pub key: T,
    pub holder: String,
    pub ttl_ms: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RenewLeaseRequest<T: Clone + Eq + Hash + Send + Sync + 'static> {
    pub key: T,
    pub holder: String,
    pub ttl_ms: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ReleaseLeaseRequest<T: Clone + Eq + Hash + Send + Sync + 'static> {
    pub key: T,
    pub holder: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct LeaseGranted<T: Clone + Eq + Hash + Send + Sync + 'static> {
    pub entity: Entity,
    pub key: T,
    pub holder: String,
    pub expires_at_ms: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct LeaseDenied<T: Clone + Eq + Hash + Send + Sync + 'static> {
    pub key: T,
    pub holder: String,
    pub reason: LeaseDenialReason,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct LeaseExpired<T: Clone + Eq + Hash + Send + Sync + 'static> {
    pub entity: Entity,
    pub key: T,
    pub holder: String,
    pub expired_at_ms: u64,
}

#[derive(Resource)]
struct LeaseRegistered<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

#[vmux_ecs::phantom_default]
pub struct LeasePlugin<T: Clone + Eq + Hash + Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Clone + Eq + Hash + Send + Sync + 'static> Plugin for LeasePlugin<T> {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<LeaseRegistered<T>>() {
            return;
        }
        app.init_resource::<Clock>()
            .insert_resource(LeaseRegistered::<T>(PhantomData))
            .add_message::<AcquireLeaseRequest<T>>()
            .add_message::<RenewLeaseRequest<T>>()
            .add_message::<ReleaseLeaseRequest<T>>()
            .add_message::<LeaseGranted<T>>()
            .add_message::<LeaseDenied<T>>()
            .add_message::<LeaseExpired<T>>()
            .configure_sets(
                Update,
                (
                    LeaseSet::Expire,
                    LeaseSet::Release,
                    LeaseSet::Renew,
                    LeaseSet::Acquire,
                )
                    .chain(),
            )
            .add_systems(Update, expire_leases::<T>.in_set(LeaseSet::Expire))
            .add_systems(Update, release_leases::<T>.in_set(LeaseSet::Release))
            .add_systems(Update, renew_leases::<T>.in_set(LeaseSet::Renew))
            .add_systems(
                Update,
                (acquire_leases::<T>, ApplyDeferred)
                    .chain()
                    .in_set(LeaseSet::Acquire),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn expire_leases<T: Clone + Eq + Hash + Send + Sync + 'static>(
    clock: Res<Clock>,
    mut leases: Query<(
        Entity,
        &LeaseKey<T>,
        &LeaseHolder,
        &LeaseExpiry,
        &mut LeaseState,
    )>,
    mut expired: MessageWriter<LeaseExpired<T>>,
) {
    let now_ms = clock.unix_millis().max(0) as u64;
    for (entity, key, holder, expiry, mut state) in &mut leases {
        if *state != LeaseState::Active || now_ms < expiry.expires_at_ms {
            continue;
        }
        *state = LeaseState::Expired;
        expired.write(LeaseExpired {
            entity,
            key: key.0.clone(),
            holder: holder.0.clone(),
            expired_at_ms: now_ms,
        });
    }
}

fn release_leases<T: Clone + Eq + Hash + Send + Sync + 'static>(
    mut requests: MessageReader<ReleaseLeaseRequest<T>>,
    mut leases: Query<(&LeaseKey<T>, &LeaseHolder, &mut LeaseState)>,
    mut denied: MessageWriter<LeaseDenied<T>>,
) {
    for request in requests.read() {
        let mut matched = false;
        for (key, holder, mut state) in &mut leases {
            if key.0 != request.key {
                continue;
            }
            matched = true;
            if *state != LeaseState::Active {
                denied.write(LeaseDenied {
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    reason: LeaseDenialReason::NotActive { state: *state },
                });
            } else if holder.0 != request.holder {
                denied.write(LeaseDenied {
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    reason: LeaseDenialReason::HeldByOther {
                        current_holder: holder.0.clone(),
                    },
                });
            } else {
                *state = LeaseState::Released;
            }
            break;
        }
        if !matched {
            denied.write(LeaseDenied {
                key: request.key.clone(),
                holder: request.holder.clone(),
                reason: LeaseDenialReason::NotFound,
            });
        }
    }
}

fn renew_leases<T: Clone + Eq + Hash + Send + Sync + 'static>(
    clock: Res<Clock>,
    mut requests: MessageReader<RenewLeaseRequest<T>>,
    mut leases: Query<(
        Entity,
        &LeaseKey<T>,
        &LeaseHolder,
        &mut LeaseExpiry,
        &LeaseState,
    )>,
    mut granted: MessageWriter<LeaseGranted<T>>,
    mut denied: MessageWriter<LeaseDenied<T>>,
) {
    let now_ms = clock.unix_millis().max(0) as u64;
    for request in requests.read() {
        if request.ttl_ms == 0 {
            denied.write(LeaseDenied {
                key: request.key.clone(),
                holder: request.holder.clone(),
                reason: LeaseDenialReason::InvalidTtl,
            });
            continue;
        }
        let mut matched = false;
        for (entity, key, holder, mut expiry, state) in &mut leases {
            if key.0 != request.key {
                continue;
            }
            matched = true;
            if *state != LeaseState::Active {
                denied.write(LeaseDenied {
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    reason: LeaseDenialReason::NotActive { state: *state },
                });
            } else if holder.0 != request.holder {
                denied.write(LeaseDenied {
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    reason: LeaseDenialReason::HeldByOther {
                        current_holder: holder.0.clone(),
                    },
                });
            } else {
                let expires_at_ms = now_ms.saturating_add(request.ttl_ms);
                expiry.expires_at_ms = expires_at_ms;
                granted.write(LeaseGranted {
                    entity,
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    expires_at_ms,
                });
            }
            break;
        }
        if !matched {
            denied.write(LeaseDenied {
                key: request.key.clone(),
                holder: request.holder.clone(),
                reason: LeaseDenialReason::NotFound,
            });
        }
    }
}

fn acquire_leases<T: Clone + Eq + Hash + Send + Sync + 'static>(
    clock: Res<Clock>,
    mut requests: MessageReader<AcquireLeaseRequest<T>>,
    mut leases: Query<(
        Entity,
        &LeaseKey<T>,
        &mut LeaseHolder,
        &mut LeaseExpiry,
        &mut LeaseState,
    )>,
    mut granted: MessageWriter<LeaseGranted<T>>,
    mut denied: MessageWriter<LeaseDenied<T>>,
    mut commands: Commands,
) {
    let now_ms = clock.unix_millis().max(0) as u64;
    let mut spawned_this_frame: HashMap<T, (Entity, String)> = HashMap::new();
    for request in requests.read() {
        if request.ttl_ms == 0 {
            denied.write(LeaseDenied {
                key: request.key.clone(),
                holder: request.holder.clone(),
                reason: LeaseDenialReason::InvalidTtl,
            });
            continue;
        }
        let expires_at_ms = now_ms.saturating_add(request.ttl_ms);
        if let Some((entity, current_holder)) = spawned_this_frame.get(&request.key) {
            if *current_holder == request.holder {
                commands
                    .entity(*entity)
                    .try_insert(LeaseExpiry { expires_at_ms });
                granted.write(LeaseGranted {
                    entity: *entity,
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    expires_at_ms,
                });
            } else {
                denied.write(LeaseDenied {
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    reason: LeaseDenialReason::HeldByOther {
                        current_holder: current_holder.clone(),
                    },
                });
            }
            continue;
        }
        let mut matched = false;
        for (entity, key, mut holder, mut expiry, mut state) in &mut leases {
            if key.0 != request.key {
                continue;
            }
            matched = true;
            if *state == LeaseState::Active && holder.0 != request.holder {
                denied.write(LeaseDenied {
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    reason: LeaseDenialReason::HeldByOther {
                        current_holder: holder.0.clone(),
                    },
                });
            } else {
                holder.0 = request.holder.clone();
                expiry.expires_at_ms = expires_at_ms;
                *state = LeaseState::Active;
                granted.write(LeaseGranted {
                    entity,
                    key: request.key.clone(),
                    holder: request.holder.clone(),
                    expires_at_ms,
                });
            }
            break;
        }
        if !matched {
            let entity = commands
                .spawn((
                    LeaseKey(request.key.clone()),
                    LeaseHolder(request.holder.clone()),
                    LeaseExpiry { expires_at_ms },
                    LeaseState::Active,
                ))
                .id();
            spawned_this_frame.insert(request.key.clone(), (entity, request.holder.clone()));
            granted.write(LeaseGranted {
                entity,
                key: request.key.clone(),
                holder: request.holder.clone(),
                expires_at_ms,
            });
        }
    }
}
