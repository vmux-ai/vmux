use super::DecideStep;
use super::Failed;
use super::IoRequest;
use super::queries::Facts;
use super::queries::Layout;
use super::requests::BundlePhase;
use super::state::BranchSlot;
use super::state::CommitSlot;
use super::state::Destination;
use super::state::Draft;
use super::state::ManifestSlot;
use super::state::Version;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::CopyFile;
use crate::debug::jobs::CreateDirectory;
use crate::debug::jobs::ReadFile;
use crate::debug::jobs::ToolOutput;
use crate::environment::EnvVar;
use crate::execution::Failure;
use crate::product::ProductMetadata;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;
use vmux_ecs::JobWake;

pub(super) struct LayoutPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LayoutPhase {
    Plan,
    Prepare,
}

impl bevy_app::Plugin for LayoutPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (LayoutPhase::Plan, LayoutPhase::Prepare)
                .chain()
                .in_set(DecideStep::Layout),
        )
        .add_systems(
            Update,
            (bundle_start, bundle_branch, bundle_plan)
                .chain()
                .in_set(LayoutPhase::Plan),
        )
        .add_systems(
            Update,
            (bundle_directories, configure_app)
                .chain()
                .in_set(LayoutPhase::Prepare),
        );
    }
}

fn bundle_start(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Bundle, BundlePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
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
        if !matches!(*phase, BundlePhase::Start) {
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
        let _debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;

        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    ReadFile(checkout.root.join("Cargo.toml")),
                    ManifestSlot,
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
            CaptureOutput::from((
                &settings.0,
                &checkout.root,
                "git".into(),
                ["symbolic-ref", "--quiet", "--short", "HEAD"]
                    .map(OsString::from)
                    .into(),
            )),
            BranchSlot,
            true,
        )));
        *phase = BundlePhase::Branch;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_branch(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Bundle, BundlePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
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
        if !matches!(*phase, BundlePhase::Branch) {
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
        let _debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;

        let Some(ToolOutput(output)) = facts.get::<_, BranchSlot>(entity) else {
            continue;
        };
        let branch = facts.text::<BranchSlot>(entity).unwrap_or_default();
        if !output.status.success() || branch.trim().is_empty() {
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                CaptureOutput::from((
                    &settings.0,
                    &checkout.root,
                    "git".into(),
                    ["rev-parse", "--short=7", "HEAD"]
                        .map(OsString::from)
                        .into(),
                )),
                CommitSlot,
                true,
            )));
        }
        *phase = BundlePhase::Plan;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_plan(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Bundle, BundlePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, checkout, settings, mut phase) =
            (row.entity, row.checkout, row.settings, row.phase);
        if !matches!(*phase, BundlePhase::Plan) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;

        let Some(manifest) = facts.text::<ManifestSlot>(entity) else {
            continue;
        };
        let manifest: toml::Table = match manifest.parse() {
            Ok(manifest) => manifest,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let Some(version) = manifest
            .get("workspace")
            .and_then(|value| value.get("package"))
            .and_then(|value| value.get("version"))
            .and_then(toml::Value::as_str)
        else {
            commands
                .entity(entity)
                .insert(Failed(Failure::from("Missing workspace version")));
            continue;
        };
        let branch = facts.text::<BranchSlot>(entity).unwrap_or_default();
        let commit = facts.text::<CommitSlot>(entity).unwrap_or_default();
        let source = if !branch.trim().is_empty() {
            branch.trim()
        } else if !commit.trim().is_empty() {
            commit.trim()
        } else {
            "unknown"
        };
        let title = format!("{} Dev ({source})", &product["VMUX_HOST_NAME"]);
        let app = debug.join(format!("{} Dev.app", &product["VMUX_HOST_NAME"]));
        let contents = app.join("Contents");
        let plist = contents.join("Info.plist");
        let service = contents
            .join("Library/LoginItems")
            .join(&product["VMUX_HOST_SERVICE_BUNDLE"]);
        let service_contents = service.join("Contents");

        let binary = service_contents
            .join("MacOS")
            .join(&product["VMUX_HOST_SERVICE_NAME"]);
        let draft = commands
            .spawn((
                Draft,
                Name::new(title),
                Version(version.to_owned()),
                Layout {
                    app,
                    service,
                    binary,
                    plist,
                },
                ChildOf(entity),
            ))
            .id();
        commands.entity(entity).insert(Destination(draft));
        *phase = BundlePhase::Directories;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn bundle_directories(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Bundle, BundlePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    destinations: Query<&Destination>,
    drafts: Query<&Layout, With<Draft>>,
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
        if !matches!(*phase, BundlePhase::Directories) {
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
        let _debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
        let mut previous = None;

        let Ok(destination) = destinations.get(entity) else {
            continue;
        };
        let Ok(layout) = drafts.get(destination.0) else {
            continue;
        };
        let contents = layout.app.join("Contents");
        let service_contents = layout.service.join("Contents");
        let plist = &layout.plist;
        for directory in [
            contents.join("MacOS"),
            contents.join("Resources"),
            contents.join("Frameworks"),
            service_contents.join("MacOS"),
        ] {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        CreateDirectory(directory),
                        (),
                    )))
                    .id(),
            );
        }
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            previous,
            CopyFile(
                checkout.root.join("packaging/macos/Info.plist"),
                plist.clone(),
            ),
            (),
        )));
        *phase = BundlePhase::AppPlist;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn configure_app(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Bundle, BundlePhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    destinations: Query<&Destination>,
    drafts: Query<(&Layout, &Name, &Version), With<Draft>>,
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
        if !matches!(*phase, BundlePhase::AppPlist) {
            continue;
        }

        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let product = match ProductMetadata::try_from((&settings.0, &checkout.root)) {
            Ok(product) => product,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let _debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
        let mut previous = None;

        let Ok(destination) = destinations.get(entity) else {
            continue;
        };
        let Ok((layout, name, version)) = drafts.get(destination.0) else {
            continue;
        };
        let plist = &layout.plist;
        let title = match serde_json::to_string(name.as_str()) {
            Ok(title) => title,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let usage = match serde_json::to_string(&product["VMUX_HOST_USAGE_DESCRIPTIONS"]) {
            Ok(usage) => usage,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        let version = &version.0;
        let mut updates = vec![
            format!(
                "Set :CFBundleIdentifier {}.dev",
                &product["VMUX_HOST_BUNDLE_ID"]
            ),
            format!("Set :CFBundleDisplayName {title}"),
            format!("Set :CFBundleName {title}"),
            format!("Merge {usage}"),
            format!("Set :CFBundleShortVersionString {version}"),
            format!("Set :CFBundleVersion {version}"),
        ];
        for update in updates.drain(..) {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        CaptureOutput::from((
                            &settings.0,
                            &checkout.root,
                            EnvVar::from((&settings.0, "PLIST_BUDDY"))
                                .0
                                .unwrap_or(OsStr::new("/usr/libexec/PlistBuddy"))
                                .to_owned(),
                            vec!["-c".into(), update.into(), plist.as_os_str().into()],
                        )),
                        (),
                    )))
                    .id(),
            );
        }
        *phase = BundlePhase::Resources;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}
