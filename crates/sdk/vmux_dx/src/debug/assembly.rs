use super::Complete;
use super::DecideStep;
use super::Failed;
use super::IoRequest;
use super::Owner;
use super::Root;
use super::Sequence;
use super::queries::ActiveRequest;
use super::queries::Facts;
use super::queries::Layout;
use super::queries::RequestRow;
use super::requests::Bundle;
use super::requests::BundlePhase;
use super::requests::Signature;
use super::requests::SignaturePhase;
use super::state::CopyFrom;
use super::state::Destination;
use super::state::Draft;
use super::state::Input;
use super::state::Linking;
use super::state::Rpath;
use super::state::Sources;
use super::state::StdlibSlot;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::CopyFile;
use crate::execution::Failure;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;
use vmux_ecs::JobWake;
use vmux_ecs::Order;

pub(super) struct AssemblyPlugin;

impl bevy_app::Plugin for AssemblyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                copy_resources,
                configure_service,
                bundle_service,
                bundle_wait,
                bundle_desktop,
            )
                .chain()
                .in_set(DecideStep::Assembly),
        );
    }
}

fn copy_resources(
    mut requests: Query<RequestRow<Bundle, BundlePhase>, ActiveRequest>,
    facts: Facts,
    destinations: Query<&Destination>,
    drafts: Query<&Layout, With<Draft>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Resources) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let config = match crate::project_config::DxProjectConfig::load(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
        let app_icon = config
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.app_icon_name.as_deref())
            .unwrap_or("App.icns");
        let tray_icon = config
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.tray_icon_name.as_deref())
            .unwrap_or("tray.png");

        let Ok(layout) = destinations.get(entity).and_then(|d| drafts.get(d.0)) else {
            continue;
        };
        let contents = layout.app.join("Contents");
        let mut previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CopyFile(
                        product.value("VMUX_HOST_ICON").into(),
                        contents.join("Resources").join(app_icon),
                    ),
                    (),
                )))
                .id(),
        );
        previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    previous,
                    CopyFile(
                        product.value("VMUX_HOST_TRAY_ICON").into(),
                        contents.join("Resources").join(tray_icon),
                    ),
                    (),
                )))
                .id(),
        );
        if let Some(desktop) = config.targets.desktop.as_ref() {
            for helper in &desktop.helpers {
                previous = Some(
                    commands
                        .spawn(IoRequest::from((
                            &mut *sequence,
                            entity,
                            previous,
                            CopyFile(
                                debug.join(&helper.bin),
                                contents.join("MacOS").join(&helper.bin),
                            ),
                            (),
                        )))
                        .id(),
                );
            }
        }
        *phase = BundlePhase::ServicePlist;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn configure_service(
    mut requests: Query<RequestRow<Bundle, BundlePhase>, ActiveRequest>,
    facts: Facts,
    destinations: Query<&Destination>,
    drafts: Query<&Layout, With<Draft>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::ServicePlist) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let _debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;

        let Ok(layout) = destinations.get(entity).and_then(|d| drafts.get(d.0)) else {
            continue;
        };
        let (plist, service_plist) = (&layout.plist, layout.service.join("Contents/Info.plist"));
        let service_name = match serde_json::to_string(product.value("VMUX_HOST_SERVICE_NAME")) {
            Ok(name) => name,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let mut previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CopyFile(plist.clone(), service_plist.clone()),
                    (),
                )))
                .id(),
        );
        for key in ["CFBundleExecutable", "CFBundleName", "CFBundleDisplayName"] {
            let update = format!("Set :{key} {service_name}");
            let program = settings
                .0
                .get("PLIST_BUDDY")
                .unwrap_or(OsStr::new("/usr/libexec/PlistBuddy"))
                .to_owned();
            let args = vec!["-c".into(), update.into(), service_plist.as_os_str().into()];
            let job = CaptureOutput::new(&settings.0, &checkout.root, program, args);
            previous = Some(
                commands
                    .spawn(IoRequest::from((&mut *sequence, entity, previous, job, ())))
                    .id(),
            );
        }
        for update in [
            format!(
                "Set :CFBundleIdentifier {}.dev",
                product.value("VMUX_HOST_SERVICE_ID")
            ),
            "Set :LSUIElement true".into(),
        ] {
            let program = settings
                .0
                .get("PLIST_BUDDY")
                .unwrap_or(OsStr::new("/usr/libexec/PlistBuddy"))
                .to_owned();
            let args = vec!["-c".into(), update.into(), service_plist.as_os_str().into()];
            let job = CaptureOutput::new(&settings.0, &checkout.root, program, args);
            previous = Some(
                commands
                    .spawn(IoRequest::from((&mut *sequence, entity, previous, job, ())))
                    .id(),
            );
        }
        *phase = BundlePhase::Service;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_service(
    mut requests: Query<RequestRow<Bundle, BundlePhase>, ActiveRequest>,
    facts: Facts,
    roots: Query<&Root>,
    destinations: Query<&Destination>,
    drafts: Query<&Layout, With<Draft>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Service) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let config = match crate::project_config::DxProjectConfig::load(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let service_bin = config
            .targets
            .desktop
            .as_ref()
            .and_then(|desktop| desktop.service_daemon.as_ref())
            .map(|service| service.bin.as_str())
            .unwrap_or("service");
        let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;

        let Ok(layout) = destinations.get(entity).and_then(|d| drafts.get(d.0)) else {
            continue;
        };
        let Ok(root) = roots.get(entity) else {
            continue;
        };
        let signature = commands
            .spawn((
                Signature {
                    path: layout.service.clone(),
                    binary: layout.binary.clone(),
                    stamp: debug.join(".vmux-dev-service-signed"),
                    identifier: None,
                    suffix: String::new(),
                },
                CopyFrom(debug.join(service_bin)),
                checkout.clone(),
                settings.clone(),
                Root(root.0),
                SignaturePhase::Start,
                Sequence(0),
                Sources,
                Owner(entity),
                ChildOf(entity),
            ))
            .id();
        for (order, path) in [
            debug.join(service_bin),
            layout.service.join("Contents/Info.plist"),
        ]
        .into_iter()
        .enumerate()
        {
            commands.spawn((Input(path), Order(order as u32), ChildOf(signature)));
        }
        *phase = BundlePhase::ServiceWait;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_wait(
    mut requests: Query<RequestRow<Bundle, BundlePhase>, ActiveRequest>,
    facts: Facts,
    signatures: Query<(&ChildOf, Option<&Complete>, Option<&Failed>), With<Sources>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::ServiceWait | BundlePhase::Wait) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        if let Err(error) = settings.0.product(&checkout.root) {
            commands
                .entity(entity)
                .insert(Failed(Failure::message(error.to_string())));
            continue;
        }

        let mut pending = false;
        for (parent, complete, failed) in &signatures {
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
        if pending {
            continue;
        }
        if *phase == BundlePhase::Wait {
            commands.entity(entity).insert(Complete);
            continue;
        }
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                settings
                    .0
                    .get("RUSTC")
                    .unwrap_or(OsStr::new("rustc"))
                    .to_owned(),
                ["--print", "target-libdir"].map(OsString::from).into(),
            ),
            StdlibSlot,
        )));
        *phase = BundlePhase::Desktop;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_desktop(
    mut requests: Query<RequestRow<Bundle, BundlePhase>, ActiveRequest>,
    facts: Facts,
    roots: Query<&Root>,
    destinations: Query<&Destination>,
    drafts: Query<&Layout, With<Draft>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, BundlePhase::Desktop) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let _product = match settings.0.product(&checkout.root) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let config = match crate::project_config::DxProjectConfig::load(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        let desktop_bin = config.targets.desktop_bin(&config.project.name).to_owned();
        let app_icon = config
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.app_icon_name.as_deref())
            .unwrap_or("App.icns")
            .to_owned();
        let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;

        let Some(stdlib) = facts.text::<StdlibSlot>(entity) else {
            continue;
        };
        let Ok(layout) = destinations.get(entity).and_then(|d| drafts.get(d.0)) else {
            continue;
        };
        let Ok(root) = roots.get(entity) else {
            continue;
        };
        let binary = layout.app.join("Contents/MacOS").join(&desktop_bin);
        let signature = commands
            .spawn((
                Signature {
                    path: layout.app.clone(),
                    binary,
                    stamp: debug.join(".vmux-dev-desktop-signed"),
                    identifier: None,
                    suffix: format!("\n{}\n{}", debug.join("deps").display(), stdlib.trim()),
                },
                CopyFrom(debug.join(&desktop_bin)),
                Linking(debug.join("deps")),
                checkout.clone(),
                settings.clone(),
                Root(root.0),
                SignaturePhase::Start,
                Sequence(0),
                Sources,
                Owner(entity),
                ChildOf(entity),
            ))
            .id();
        for path in [debug.join("deps"), stdlib.trim().into()] {
            commands.spawn((Rpath(path), Order(0), ChildOf(signature)));
        }
        let mut inputs = vec![debug.join(&desktop_bin)];
        if let Some(desktop) = config.targets.desktop.as_ref() {
            for helper in &desktop.helpers {
                inputs.push(layout.app.join("Contents/MacOS").join(&helper.bin));
            }
        }
        inputs.extend([
            layout.plist.clone(),
            layout.app.join("Contents/Resources").join(app_icon),
            debug.join(".vmux-dev-service-signed"),
        ]);
        for (order, path) in inputs.into_iter().enumerate() {
            commands.spawn((Input(path), Order(order as u32), ChildOf(signature)));
        }
        *phase = BundlePhase::Wait;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}
