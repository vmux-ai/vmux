use super::Complete;
use super::DecideStep;
use super::Failed;
use super::IoWriter;
use super::Owner;
use super::Root;
use super::Sequence;
use super::queries::CapacityRequests;
use super::queries::ClearRequests;
use super::queries::Facts;
use super::queries::SignRequests;
use super::queries::Signatures;
use super::requests::Capacity;
use super::requests::CapacityPhase;
use super::requests::ClearPhase;
use super::requests::SignPhase;
use super::requests::Signature;
use super::requests::SignaturePhase;
use super::state::CapacitySlot;
use super::state::Input;
use super::state::PathSlot;
use super::state::Sources;
use super::state::StampSlot;
use super::state::Target;
use crate::driver::debug::CaptureOutput;
use crate::driver::debug::CreateDirectory;
use crate::driver::debug::InspectPath;
use crate::driver::debug::PathMetadata;
use crate::driver::debug::RemoveFile;
use crate::execution::Failure;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::path::PathBuf;
use vmux_ecs::Order;

pub(super) struct MaintenancePlugin;

impl bevy_app::Plugin for MaintenancePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (capacity, clear, sign)
                .chain()
                .in_set(DecideStep::Maintenance),
        );
    }
}

fn capacity(
    mut requests: CapacityRequests,
    facts: Facts,
    targets: Query<&Target>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Capacity { minimum } = request;
        if facts.pending(entity) {
            continue;
        }
        let mut previous = None;
        match *phase {
            CapacityPhase::Start => {
                io.commands
                    .entity(entity)
                    .insert(Target(checkout.target.clone()));
                *phase = CapacityPhase::Inspect;
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(checkout.target.clone()),
                    PathSlot,
                    false,
                );
            }
            CapacityPhase::Inspect => {
                let Some(PathMetadata(metadata)) = facts.get::<_, PathSlot>(entity) else {
                    continue;
                };
                let Ok(target) = targets.get(entity) else {
                    continue;
                };
                if metadata.is_some() {
                    *phase = CapacityPhase::Read;
                    io.request(
                        &mut sequence,
                        entity,
                        &mut previous,
                        CaptureOutput::new(
                            &settings.0,
                            &checkout.root,
                            "df".into(),
                            vec!["-Pk".into(), target.0.clone().into_os_string()],
                        ),
                        CapacitySlot,
                        false,
                    );
                } else if let Some(parent) = target.0.parent() {
                    let parent = parent.to_owned();
                    io.commands.entity(entity).insert(Target(parent.clone()));
                    io.request(
                        &mut sequence,
                        entity,
                        &mut previous,
                        InspectPath(parent),
                        PathSlot,
                        false,
                    );
                } else {
                    io.commands
                        .entity(entity)
                        .insert(Failed(Failure::message("Cannot find target filesystem")));
                }
            }
            CapacityPhase::Read => {
                let Some(text) = facts.text::<CapacitySlot>(entity) else {
                    continue;
                };
                let free = match text.lines().nth(1) {
                    Some(line) => match line.split_whitespace().nth(3) {
                        Some(value) => match value.parse::<u64>() {
                            Ok(value) => value.checked_mul(1024),
                            Err(_) => None,
                        },
                        None => None,
                    },
                    None => None,
                };
                match free {
                    Some(free) if free >= *minimum => {
                        io.commands.entity(entity).insert(Complete);
                    }
                    Some(_) => {
                        io.commands.entity(entity).insert(Failed(Failure::message(format!(
                            "Insufficient build space: need {} GiB free; stop unused apps/builds and run vmux cache clean --apply",
                            *minimum as f64 / crate::policy::GIB as f64,
                        ))));
                    }
                    None => {
                        io.commands
                            .entity(entity)
                            .insert(Failed(Failure::message("Invalid filesystem capacity")));
                    }
                }
            }
        }
    }
}

fn clear(mut requests: ClearRequests, facts: Facts, mut io: IoWriter) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if facts.pending(entity) {
            continue;
        }
        let mut previous = None;
        match *phase {
            ClearPhase::Start => {
                let product = match settings.0.product(&checkout.root) {
                    Ok(product) => product,
                    Err(error) => {
                        io.commands
                            .entity(entity)
                            .insert(Failed(Failure::message(error.to_string())));
                        continue;
                    }
                };
                let debug = checkout.directory("debug");
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    CreateDirectory(debug.clone()),
                    (),
                    false,
                );
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(debug.join(".vmux-dev-ready")),
                    StampSlot,
                    false,
                );
                let alias = checkout
                    .directory("release")
                    .join(format!("{} Dev.app", product.value("VMUX_HOST_NAME")));
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    InspectPath(alias),
                    PathSlot,
                    false,
                );
                *phase = ClearPhase::Inspect;
            }
            ClearPhase::Inspect => {
                let product = match settings.0.product(&checkout.root) {
                    Ok(product) => product,
                    Err(error) => {
                        io.commands
                            .entity(entity)
                            .insert(Failed(Failure::message(error.to_string())));
                        continue;
                    }
                };
                if let Some(PathMetadata(Some(_))) = facts.get::<_, StampSlot>(entity) {
                    io.request(
                        &mut sequence,
                        entity,
                        &mut previous,
                        RemoveFile(checkout.directory("debug").join(".vmux-dev-ready")),
                        (),
                        false,
                    );
                }
                if let Some(PathMetadata(Some(metadata))) = facts.get::<_, PathSlot>(entity)
                    && metadata.file_type().is_symlink()
                {
                    io.request(
                        &mut sequence,
                        entity,
                        &mut previous,
                        RemoveFile(
                            checkout
                                .directory("release")
                                .join(format!("{} Dev.app", product.value("VMUX_HOST_NAME"))),
                        ),
                        (),
                        false,
                    );
                }
                *phase = ClearPhase::Finish;
            }
            ClearPhase::Finish => {
                io.commands.entity(entity).insert(Complete);
            }
        }
    }
}

fn sign(
    mut requests: SignRequests,
    roots: Query<&Root>,
    children: Signatures,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, _) in &mut requests {
        if *phase == SignPhase::Start {
            let product = match settings.0.product(&checkout.root) {
                Ok(product) => product,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    continue;
                }
            };
            let framework = match settings.0.get("CEF_FRAMEWORK_DIR") {
                Some(path) => PathBuf::from(path),
                None => match settings.0.get("HOME") {
                    Some(path) => PathBuf::from(path)
                        .join(".local/share/Chromium Embedded Framework.framework"),
                    None => {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::message("Missing HOME")));
                        continue;
                    }
                },
            };
            for (path, identifier) in [
                (
                    framework.join("Libraries/bevy_cef_debug_render_process"),
                    format!(
                        "{}.dev.helper.bevy-cef-debug-render-process",
                        product.value("VMUX_HOST_BUNDLE_ID")
                    ),
                ),
                (
                    checkout.directory("debug").join("vmux_desktop"),
                    format!("{}.dev", product.value("VMUX_HOST_BUNDLE_ID")),
                ),
                (
                    checkout.directory("debug").join("vmux_vm"),
                    format!("{}.dev.vm", product.value("VMUX_HOST_NAMESPACE")),
                ),
            ] {
                let signature = commands
                    .spawn((
                        Signature {
                            path: path.clone(),
                            binary: path.clone(),
                            stamp: path.with_extension("dev-signed"),
                            identifier: Some(identifier.clone()),
                            suffix: format!("\n{identifier}"),
                        },
                        checkout.clone(),
                        settings.clone(),
                        Root(roots.get(entity).unwrap().0),
                        SignaturePhase::Start,
                        Sequence(0),
                        Sources,
                        Owner(entity),
                        ChildOf(entity),
                    ))
                    .id();
                if path.file_name() == Some(OsStr::new("vmux_vm")) {
                    commands.spawn((
                        Input(
                            checkout
                                .root
                                .join("crates/product/vmux_vm/hypervisor.entitlements"),
                        ),
                        Order(1),
                        ChildOf(signature),
                    ));
                }
                commands.spawn((Input(path), Order(0), ChildOf(signature)));
            }
            *phase = SignPhase::Waiting;
        } else {
            let mut pending = false;
            for (parent, complete, failed) in &children {
                if parent.parent() != entity {
                    continue;
                }
                if let Some(failed) = failed {
                    commands.entity(entity).insert(failed.clone());
                    pending = true;
                    break;
                }
                pending |= complete.is_none();
            }
            if !pending {
                commands.entity(entity).insert(Complete);
            }
        }
    }
}
