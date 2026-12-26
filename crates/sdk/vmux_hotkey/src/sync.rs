use std::collections::{BTreeMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::Active;

use crate::model::{
    HotkeyBackend, HotkeyChord, HotkeyHandleGuard, HotkeyId, HotkeyRegistration,
    HotkeyRegistrationFailed, RegisterHotkeyRequest, UnregisterHotkeyRequest,
};
use crate::{HotkeySequence, HotkeySet};

pub(crate) struct HotkeySyncPlugin;

impl Plugin for HotkeySyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RebindHotkeyRequest>()
            .add_message::<SyncHotkeysRequest>()
            .add_systems(
                Update,
                reconcile
                    .in_set(HotkeySet::Reconcile)
                    .run_if(on_message::<SyncHotkeysRequest>),
            )
            .add_systems(
                Update,
                rebind
                    .pipe(apply_rebinds)
                    .in_set(HotkeySet::Rebind)
                    .run_if(on_message::<RebindHotkeyRequest>),
            );
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyBindingSpec {
    pub id: HotkeyId,
    pub chord: HotkeyChord,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebindHotkeyRequest {
    pub id: HotkeyId,
    pub chord: HotkeyChord,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHotkeysRequest {
    pub bindings: Vec<HotkeyBindingSpec>,
}

fn reconcile(
    mut requests: MessageReader<SyncHotkeysRequest>,
    registrations: Query<&HotkeyRegistration>,
    mut unregister: MessageWriter<UnregisterHotkeyRequest>,
    mut register: MessageWriter<RegisterHotkeyRequest>,
) {
    let Some(latest) = requests.read().last() else {
        return;
    };

    let mut desired = BTreeMap::new();
    for spec in &latest.bindings {
        desired.insert(spec.id.clone(), spec.chord);
    }

    let mut unchanged = HashSet::new();
    for registration in &registrations {
        match desired.get(&registration.id) {
            Some(chord) if *chord == registration.chord => {
                unchanged.insert(registration.id.clone());
            }
            _ => {
                unregister.write(UnregisterHotkeyRequest {
                    id: registration.id.clone(),
                });
            }
        }
    }

    for (id, chord) in desired {
        if !unchanged.contains(&id) {
            register.write(RegisterHotkeyRequest { id, chord });
        }
    }
}

fn rebind(
    backend: Res<HotkeyBackend>,
    mut sequence: ResMut<HotkeySequence>,
    mut requests: MessageReader<RebindHotkeyRequest>,
    registrations: Query<(Entity, &HotkeyRegistration)>,
) -> Vec<Result<(Option<Entity>, HotkeyRegistration, HotkeyHandleGuard), HotkeyRegistrationFailed>>
{
    let mut active_by_id: BTreeMap<HotkeyId, (Option<Entity>, HotkeyChord)> = BTreeMap::new();
    for (entity, registration) in &registrations {
        active_by_id.insert(registration.id.clone(), (Some(entity), registration.chord));
    }

    let mut outcomes: Vec<
        Result<(Option<Entity>, HotkeyRegistration, HotkeyHandleGuard), HotkeyRegistrationFailed>,
    > = Vec::new();
    for request in requests.read() {
        if request.id.0.trim().is_empty() {
            outcomes.push(Err(HotkeyRegistrationFailed {
                id: request.id.clone(),
                chord: request.chord,
                reason: "hotkey id must not be empty".to_string(),
            }));
            continue;
        }
        if let Some((_, current_chord)) = active_by_id.get(&request.id)
            && *current_chord == request.chord
        {
            continue;
        }
        let conflicting = active_by_id
            .iter()
            .any(|(id, (_, chord))| *id != request.id && *chord == request.chord);
        if conflicting {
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
                let previous = active_by_id
                    .insert(request.id.clone(), (None, request.chord))
                    .and_then(|(entity, _)| entity);
                if let Some(Ok((_, existing_reg, existing_guard))) = outcomes
                    .iter_mut()
                    .find(|outcome| matches!(outcome, Ok((_, reg, _)) if reg.id == request.id))
                {
                    *existing_reg = HotkeyRegistration {
                        id: request.id.clone(),
                        chord: request.chord,
                        active: true,
                    };
                    *existing_guard = guard;
                } else {
                    outcomes.push(Ok((
                        previous,
                        HotkeyRegistration {
                            id: request.id.clone(),
                            chord: request.chord,
                            active: true,
                        },
                        guard,
                    )));
                }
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

fn apply_rebinds(
    In(outcomes): In<
        Vec<
            Result<
                (Option<Entity>, HotkeyRegistration, HotkeyHandleGuard),
                HotkeyRegistrationFailed,
            >,
        >,
    >,
    mut commands: Commands,
    mut failures: MessageWriter<HotkeyRegistrationFailed>,
) {
    for outcome in outcomes {
        match outcome {
            Ok((previous, registration, guard)) => {
                if let Some(entity) = previous {
                    commands.entity(entity).despawn();
                }
                commands.spawn((registration, Active, guard));
            }
            Err(failure) => {
                failures.write(failure);
            }
        }
    }
}
