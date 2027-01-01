use super::Complete;
use super::DecideStep;
use super::Failed;
use super::IoRequest;
use super::queries::Facts;
use super::requests::Signature;
use super::requests::SignaturePhase;
use super::state::Binding;
use super::state::ForLibrary;
use super::state::LibrariesSlot;
use super::state::Linking;
use super::state::Rpath;
use super::state::RpathsSlot;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::InspectPath;
use crate::debug::jobs::PathMetadata;
use crate::execution::Failure;
use crate::product::ProductMetadata;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::path::Path;
use vmux_ecs::JobWake;
use vmux_ecs::Order;

pub(super) struct LinkingPlugin;

impl bevy_app::Plugin for LinkingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                signature_done,
                signature_rpaths,
                signature_libraries,
                signature_bindings,
            )
                .chain()
                .in_set(DecideStep::Linking),
        );
    }
}

fn signature_done(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, checkout, settings, phase) =
            (row.entity, row.checkout, row.settings, row.phase);
        if !matches!(*phase, SignaturePhase::Done) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };

        commands.entity(entity).insert(Complete);

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_rpaths(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    rpaths_query: Query<(&Rpath, &ChildOf)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::Rpaths) {
            continue;
        }

        let Signature { binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let Some(rpaths) = facts.text::<RpathsSlot>(entity) else {
            continue;
        };
        for (rpath, parent) in &rpaths_query {
            if parent.parent() != entity
                || rpaths.contains(&format!("path {} (", rpath.0.display()))
            {
                continue;
            }
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        CaptureOutput::from((
                            &settings.0,
                            &checkout.root,
                            "install_name_tool".into(),
                            vec![
                                "-add_rpath".into(),
                                rpath.0.as_os_str().into(),
                                binary.as_os_str().into(),
                            ],
                        )),
                        (),
                    )))
                    .id(),
            );
        }
        *phase = SignaturePhase::Libraries;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_libraries(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    linking_query: Query<&Linking>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::Libraries) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        let Some(libraries) = facts.text::<LibrariesSlot>(entity) else {
            continue;
        };
        let Ok(linking) = linking_query.get(entity) else {
            continue;
        };
        let directory = &linking.0;
        let mut order = 0;
        for line in libraries.lines() {
            if !line.contains("libbevy_dylib") {
                continue;
            }
            let Some(original) = line.trim().split(" (compatibility").next() else {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from("Malformed library path")));
                break;
            };
            let Some(name) = Path::new(original).file_name() else {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from("Missing library name")));
                break;
            };
            let replacement = format!("@rpath/{}", name.to_string_lossy());
            let path = directory.join(name);
            let source = commands
                .spawn((
                    Binding {
                        original: original.into(),
                        replacement,
                    },
                    Order(order),
                    ChildOf(entity),
                ))
                .id();
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        InspectPath(path),
                        ForLibrary(source),
                    )))
                    .id(),
            );
            order += 1;
        }
        *phase = SignaturePhase::Bindings;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn signature_bindings(
    mut requests: Query<
        super::queries::RequestRow<Signature, SignaturePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    bindings: Query<(Entity, &Binding, &ChildOf)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, SignaturePhase::Bindings) {
            continue;
        }

        let Signature { binary, .. } = request;
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let mut previous = None;

        for (source, binding, parent) in &bindings {
            if parent.parent() != entity {
                continue;
            }
            if !matches!(facts.related::<PathMetadata, ForLibrary>(entity, source), Some(PathMetadata(Some(metadata))) if metadata.is_file())
            {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from("Missing shared Bevy library")));
                break;
            }
            if binding.original != binding.replacement {
                previous = Some(
                    commands
                        .spawn(IoRequest::from((
                            &mut *sequence,
                            entity,
                            previous,
                            CaptureOutput::from((
                                &settings.0,
                                &checkout.root,
                                "install_name_tool".into(),
                                vec![
                                    "-change".into(),
                                    binding.original.as_str().into(),
                                    binding.replacement.as_str().into(),
                                    binary.as_os_str().into(),
                                ],
                            )),
                            (),
                        )))
                        .id(),
                );
            }
        }
        *phase = SignaturePhase::Prepare;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}
