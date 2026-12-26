use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;

pub use model::{
    HotkeyBackend, HotkeyChord, HotkeyChordParseError, HotkeyHandleGuard, HotkeyId, HotkeyKey,
    HotkeyModifiers, HotkeyRegistration, HotkeyRegistrationFailed, HotkeyTriggered,
    InjectHotkeyPress, RegisterHotkeyRequest, UnregisterHotkeyRequest,
};
pub use sync::{HotkeyBindingSpec, RebindHotkeyRequest, SyncHotkeysRequest};

mod model;
mod platform;
mod sync;

pub struct HotkeyPlugin;

impl Plugin for HotkeyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HotkeyBackend>()
            .init_resource::<HotkeySequence>()
            .add_message::<RegisterHotkeyRequest>()
            .add_message::<UnregisterHotkeyRequest>()
            .add_message::<HotkeyTriggered>()
            .add_message::<HotkeyRegistrationFailed>()
            .add_message::<InjectHotkeyPress>()
            .configure_sets(
                Update,
                (
                    HotkeySet::Reconcile,
                    HotkeySet::Unregister,
                    HotkeySet::Register,
                    HotkeySet::Rebind,
                    HotkeySet::Dispatch,
                )
                    .chain(),
            )
            .add_plugins(sync::HotkeySyncPlugin)
            .add_systems(
                Update,
                unregister
                    .in_set(HotkeySet::Unregister)
                    .run_if(on_message::<UnregisterHotkeyRequest>),
            )
            .add_systems(
                Update,
                register
                    .pipe(apply_registrations)
                    .in_set(HotkeySet::Register)
                    .run_if(on_message::<RegisterHotkeyRequest>),
            )
            .add_systems(
                Update,
                dispatch_injected
                    .in_set(HotkeySet::Dispatch)
                    .run_if(on_message::<InjectHotkeyPress>),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeySet {
    Reconcile,
    Unregister,
    Register,
    Rebind,
    Dispatch,
}

#[derive(Resource, Default)]
pub(crate) struct HotkeySequence(pub(crate) u32);

fn unregister(
    mut commands: Commands,
    mut requests: MessageReader<UnregisterHotkeyRequest>,
    registrations: Query<(Entity, &HotkeyRegistration)>,
) {
    let ids: HashSet<&HotkeyId> = requests.read().map(|request| &request.id).collect();
    for (entity, registration) in &registrations {
        if ids.contains(&registration.id) {
            commands.entity(entity).despawn();
        }
    }
}

fn register(
    backend: Res<HotkeyBackend>,
    mut sequence: ResMut<HotkeySequence>,
    mut requests: MessageReader<RegisterHotkeyRequest>,
    registrations: Query<&HotkeyRegistration>,
) -> Vec<Result<(HotkeyRegistration, HotkeyHandleGuard), HotkeyRegistrationFailed>> {
    let mut active_ids = HashSet::new();
    let mut active_chords = HashSet::new();
    for registration in &registrations {
        active_ids.insert(registration.id.clone());
        active_chords.insert(registration.chord);
    }

    let mut outcomes = Vec::new();
    for request in requests.read() {
        if request.id.0.trim().is_empty() {
            outcomes.push(Err(HotkeyRegistrationFailed {
                id: request.id.clone(),
                chord: request.chord,
                reason: "hotkey id must not be empty".to_string(),
            }));
            continue;
        }
        if active_ids.contains(&request.id) {
            outcomes.push(Err(HotkeyRegistrationFailed {
                id: request.id.clone(),
                chord: request.chord,
                reason: format!("hotkey id `{}` is already registered", request.id),
            }));
            continue;
        }
        if active_chords.contains(&request.chord) {
            outcomes.push(Err(HotkeyRegistrationFailed {
                id: request.id.clone(),
                chord: request.chord,
                reason: format!("hotkey chord `{}` is already registered", request.chord),
            }));
            continue;
        }

        let guard = match *backend {
            HotkeyBackend::Headless => Ok(HotkeyHandleGuard::from(None)),
            HotkeyBackend::Native => {
                sequence.0 = sequence.0.wrapping_add(1).max(1);
                HotkeyHandleGuard::try_from((request.chord, sequence.0))
            }
        };

        match guard {
            Ok(guard) => {
                active_ids.insert(request.id.clone());
                active_chords.insert(request.chord);
                outcomes.push(Ok((
                    HotkeyRegistration {
                        id: request.id.clone(),
                        chord: request.chord,
                        active: true,
                    },
                    guard,
                )));
            }
            Err(reason) => {
                outcomes.push(Err(HotkeyRegistrationFailed {
                    id: request.id.clone(),
                    chord: request.chord,
                    reason,
                }));
            }
        }
    }
    outcomes
}

fn apply_registrations(
    In(outcomes): In<
        Vec<Result<(HotkeyRegistration, HotkeyHandleGuard), HotkeyRegistrationFailed>>,
    >,
    mut commands: Commands,
    mut failures: MessageWriter<HotkeyRegistrationFailed>,
) {
    for outcome in outcomes {
        match outcome {
            Ok((registration, guard)) => {
                commands.spawn((registration, Active, guard));
            }
            Err(failure) => {
                failures.write(failure);
            }
        }
    }
}

fn dispatch_injected(
    mut commands: Commands,
    mut presses: MessageReader<InjectHotkeyPress>,
    registrations: Query<&HotkeyRegistration>,
    mut triggered: MessageWriter<HotkeyTriggered>,
) {
    for press in presses.read() {
        for registration in &registrations {
            if registration.active && registration.chord == press.chord {
                let event = HotkeyTriggered {
                    id: registration.id.clone(),
                    chord: registration.chord,
                };
                triggered.write(event.clone());
                commands.trigger(event);
            }
        }
    }
}
