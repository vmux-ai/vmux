use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Active;

pub use model::{
    HotkeyBackend, HotkeyChord, HotkeyChordParseError, HotkeyHandleGuard, HotkeyId, HotkeyKey,
    HotkeyModifiers, HotkeyRegistration, HotkeyRegistrationFailed, HotkeyTriggered,
    InjectHotkeyPress, RegisterHotkeyRequest, UnregisterHotkeyRequest,
};

#[allow(dead_code)]
mod linux_codec;
mod model;
mod platform;
#[allow(dead_code)]
mod win32_codec;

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
                    HotkeySet::Unregister,
                    HotkeySet::Register,
                    HotkeySet::Dispatch,
                )
                    .chain(),
            )
            .add_systems(Update, unregister.in_set(HotkeySet::Unregister))
            .add_systems(Update, register.in_set(HotkeySet::Register))
            .add_systems(Update, dispatch_injected.in_set(HotkeySet::Dispatch));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeySet {
    Unregister,
    Register,
    Dispatch,
}

#[derive(Resource, Default)]
struct HotkeySequence(u32);

fn unregister(
    mut commands: Commands,
    mut requests: MessageReader<UnregisterHotkeyRequest>,
    registrations: Query<(Entity, &HotkeyRegistration)>,
) {
    let ids: HashSet<&HotkeyId> = requests.read().map(|request| &request.id).collect();
    if ids.is_empty() {
        return;
    }
    for (entity, registration) in &registrations {
        if ids.contains(&registration.id) {
            commands.entity(entity).despawn();
        }
    }
}

fn register(
    mut commands: Commands,
    backend: Res<HotkeyBackend>,
    mut sequence: ResMut<HotkeySequence>,
    mut requests: MessageReader<RegisterHotkeyRequest>,
    registrations: Query<&HotkeyRegistration>,
    mut failures: MessageWriter<HotkeyRegistrationFailed>,
) {
    let mut active_ids = HashSet::new();
    let mut active_chords = HashSet::new();
    for registration in &registrations {
        active_ids.insert(registration.id.clone());
        active_chords.insert(registration.chord);
    }

    for request in requests.read() {
        if request.id.0.trim().is_empty() {
            failures.write(HotkeyRegistrationFailed {
                id: request.id.clone(),
                chord: request.chord,
                reason: "hotkey id must not be empty".to_string(),
            });
            continue;
        }
        if active_ids.contains(&request.id) {
            failures.write(HotkeyRegistrationFailed {
                id: request.id.clone(),
                chord: request.chord,
                reason: format!("hotkey id `{}` is already registered", request.id),
            });
            continue;
        }
        if active_chords.contains(&request.chord) {
            failures.write(HotkeyRegistrationFailed {
                id: request.id.clone(),
                chord: request.chord,
                reason: format!("hotkey chord `{}` is already registered", request.chord),
            });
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
                commands.spawn((
                    HotkeyRegistration {
                        id: request.id.clone(),
                        chord: request.chord,
                        active: true,
                    },
                    Active,
                    guard,
                ));
            }
            Err(reason) => {
                failures.write(HotkeyRegistrationFailed {
                    id: request.id.clone(),
                    chord: request.chord,
                    reason,
                });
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
