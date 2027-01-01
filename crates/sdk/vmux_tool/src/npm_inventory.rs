use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::OperationState;
use vmux_job::WorkerTaskFailed;

use crate::ToolTaskSet;
use crate::io::{Execute, ExecuteOutcome};
use crate::npm::NpmProvider;
use crate::observation::{
    Accepted, Finished, Observation, ObserveProviderRequest, ObservedPackage, ObservedTool,
};
use crate::state::Status;

pub(crate) struct NpmInventoryPlugin;

impl Plugin for NpmInventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(observe).add_systems(
            Update,
            (list, outdated, publish).chain().in_set(ToolTaskSet::Start),
        );
    }
}

#[derive(Component)]
struct Listing;

#[derive(Component)]
struct Refresh;

#[derive(Component)]
struct Listed(Value);

#[derive(Component)]
struct Outdated;

#[derive(Component)]
struct OutdatedDocument(Value);

#[derive(Component)]
struct Ready;

fn observe(
    trigger: On<ObserveProviderRequest>,
    providers: Query<(), With<NpmProvider>>,
    observations: Query<&OperationState, With<Observation>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !providers.contains(request.entity)
        || observations.get(request.observation).ok() != Some(&OperationState::Running)
    {
        return;
    }
    let mut entity = commands.entity(request.observation);
    entity.insert((
        Accepted,
        Listing,
        Execute {
            program: "npm".into(),
            arguments: vec![
                "list".into(),
                "--global".into(),
                "--depth=0".into(),
                "--json".into(),
            ],
            environment: Vec::new(),
            timeout: Duration::from_secs(60),
        },
    ));
    if request.refresh_catalogs {
        entity.insert(Refresh);
    }
}

fn list(
    requests: Query<
        (
            Entity,
            Option<&ExecuteOutcome>,
            Option<&WorkerTaskFailed<ExecuteOutcome>>,
            &OperationState,
            Has<Refresh>,
        ),
        (
            With<Listing>,
            Or<(With<ExecuteOutcome>, With<WorkerTaskFailed<ExecuteOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, state, refresh) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Listing, ExecuteOutcome, WorkerTaskFailed<ExecuteOutcome>)>();
        let output = match (outcome, failed) {
            (Some(ExecuteOutcome(Ok(output))), _) => output,
            (Some(ExecuteOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Finished {
                    error: Some(error.clone()),
                });
                continue;
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert(Finished {
                    error: Some(failed.error.to_string()),
                });
                continue;
            }
            (None, None) => continue,
        };
        let document = match output {
            Some(output) => {
                if output.0.stdout.is_empty() && !output.0.status.success() {
                    let detail = String::from_utf8_lossy(&output.0.stderr).trim().to_string();
                    let error = if detail.is_empty() {
                        format!("npm exited with {}", output.0.status)
                    } else {
                        detail
                    };
                    commands
                        .entity(entity)
                        .insert(Finished { error: Some(error) });
                    continue;
                }
                match serde_json::from_slice(&output.0.stdout) {
                    Ok(document) => document,
                    Err(error) => {
                        commands.entity(entity).insert(Finished {
                            error: Some(error.to_string()),
                        });
                        continue;
                    }
                }
            }
            None => Value::Null,
        };
        commands.entity(entity).insert(Listed(document));
        if refresh && output.is_some() {
            commands.entity(entity).insert((
                Outdated,
                Execute {
                    program: "npm".into(),
                    arguments: vec!["outdated".into(), "--global".into(), "--json".into()],
                    environment: Vec::new(),
                    timeout: Duration::from_secs(60),
                },
            ));
        } else {
            commands.entity(entity).insert(Ready);
        }
    }
}

fn outdated(
    requests: Query<
        (
            Entity,
            Option<&ExecuteOutcome>,
            Option<&WorkerTaskFailed<ExecuteOutcome>>,
            &OperationState,
        ),
        (
            With<Outdated>,
            Or<(With<ExecuteOutcome>, With<WorkerTaskFailed<ExecuteOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, _failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let document = match outcome {
            Some(ExecuteOutcome(Ok(Some(output)))) => {
                serde_json::from_slice(&output.0.stdout).unwrap_or(Value::Null)
            }
            _ => Value::Null,
        };
        commands
            .entity(entity)
            .remove::<(Outdated, ExecuteOutcome, WorkerTaskFailed<ExecuteOutcome>)>()
            .insert((OutdatedDocument(document), Ready));
    }
}

fn publish(
    requests: Query<
        (Entity, &Listed, Option<&OutdatedDocument>, &OperationState),
        (With<Ready>, Without<Finished>),
    >,
    mut commands: Commands,
) {
    for (entity, listed, outdated, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(packages) = listed.0.get("dependencies").and_then(Value::as_object) {
            for (id, metadata) in packages {
                let status = if outdated.is_some_and(|outdated| outdated.0.get(id).is_some()) {
                    Status::Outdated
                } else {
                    Status::Installed
                };
                let version = metadata
                    .get("version")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                commands.spawn((
                    ObservedPackage {
                        tool: ObservedTool {
                            id: crate::observation::Id(id.clone()),
                            name: Name::new(id.clone()),
                            version: crate::observation::Version(version),
                            icon: crate::observation::Icon(None),
                            detail: crate::observation::Detail("Global NPM package".into()),
                            status: crate::observation::Status(status),
                            operations: crate::observation::Operations(Vec::new()),
                            item: crate::observation::Item,
                        },
                        removable: crate::observation::Removable(true),
                        package: crate::observation::Package,
                    },
                    ChildOf(entity),
                ));
            }
        }
        commands
            .entity(entity)
            .remove::<(Listed, OutdatedDocument, Ready, Refresh)>()
            .insert(Finished { error: None });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::mem;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};
    use std::thread;
    use std::time::Instant;

    use bevy_app::prelude::{App, Plugin, Update};
    use bevy_ecs::prelude::{Commands, Entity, Query};

    use super::*;

    struct ProcessFixturePlugin;

    impl Plugin for ProcessFixturePlugin {
        fn build(&self, app: &mut App) {
            app.add_plugins(crate::io::ProcessIoPlugin).add_systems(
                Update,
                output
                    .after(ToolTaskSet::Start)
                    .before(vmux_job::JobSet::Submit),
            );
        }
    }

    fn output(requests: Query<(Entity, &Execute)>, mut commands: Commands) {
        for (entity, request) in &requests {
            if request.program != "npm" {
                continue;
            }
            let outdated = request
                .arguments
                .first()
                .is_some_and(|argument| argument == "outdated");
            let stdout = if outdated {
                br#"{"@scope/tool":{"current":"2.0.0","latest":"3.0.0"},"beta":{"current":"1","latest":"2"}}"#.to_vec()
            } else {
                br#"{"dependencies":{"@scope/tool":{"version":"2.0.0"},"alpha":{"version":"1"},"beta":{"version":"1"}}}"#.to_vec()
            };
            let status = ExitStatus::from_raw(if outdated { 256 } else { 0 });
            commands
                .entity(entity)
                .remove::<Execute>()
                .insert(ExecuteOutcome(Ok(Some(crate::process::ProcessOutput(
                    Output {
                        status,
                        stdout,
                        stderr: Vec::new(),
                    },
                )))));
        }
    }

    #[test]
    fn native_npm_observations_reconcile_updates_and_preserve_unobserved_declarations() {
        let directory = tempfile::tempdir().unwrap();
        let store = crate::Store::from((directory.path(), directory.path()));
        let mut manifest = crate::ToolsManifest::default();
        manifest = crate::ToolsManifest::from((mem::take(&mut manifest), "npm", "declared", true));
        <()>::try_from(crate::ManifestWrite(&store.paths, &manifest)).unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            crate::ToolRuntimePlugin,
            crate::npm::NpmToolPlugin,
            ProcessFixturePlugin,
        ));
        let registry = app
            .world_mut()
            .spawn((
                crate::tool_inventory::Registry::default(),
                crate::catalog::Catalog::default(),
                store.clone(),
                crate::ToolsManifest::default(),
                crate::tool_inventory::Sequence::default(),
            ))
            .id();
        app.world_mut().spawn((
            NpmProvider,
            crate::ProviderId(crate::state::Provider::new("npm")),
            crate::observation::Handler,
            crate::observation::PackageProvider,
        ));
        app.world_mut()
            .trigger(crate::tool_inventory::RefreshRequest {
                entity: registry,
                refresh_catalogs: true,
            });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app
            .world()
            .get::<crate::catalog::Catalog>(registry)
            .unwrap()
            .loaded
        {
            app.update();
            assert!(Instant::now() < deadline, "NPM observation did not drain");
            thread::sleep(Duration::from_millis(2));
        }
        let mut query = app
            .world_mut()
            .query_filtered::<crate::catalog::ItemData, With<crate::catalog::Item>>();
        let collected: Vec<(u32, crate::state::Item)> = query
            .iter(app.world())
            .filter(|row| row.parent.parent() == registry)
            .map(|row| {
                (
                    row.order.0,
                    crate::state::Item::from((
                        row.provider,
                        row.id,
                        row.name,
                        row.version,
                        row.icon,
                        row.detail,
                        row.status,
                        row.operations,
                        row.managed,
                    )),
                )
            })
            .collect();
        let catalog = app
            .world()
            .get::<crate::catalog::Catalog>(registry)
            .unwrap();
        let snapshot = crate::state::ToolsSnapshot::from((catalog, collected.as_slice()));
        let items = &snapshot.categories[0].items;
        assert_eq!(
            items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["@scope/tool", "alpha", "beta", "declared"]
        );
        assert_eq!(items[0].status, Status::Outdated);
        assert_eq!(items[0].version.as_deref(), Some("2.0.0"));
        assert_eq!(items[1].status, Status::Installed);
        assert_eq!(items[2].status, Status::Outdated);
        assert_eq!(items[3].status, Status::Missing);
        assert!(items.iter().all(|item| item.managed));
        assert_eq!(snapshot.updates, 2);
        let saved =
            crate::ToolsManifest::try_from(store.paths.config_dir.join("tools.ron").as_path())
                .unwrap();
        assert_eq!(
            saved.packages["npm"],
            ["@scope/tool", "alpha", "beta", "declared"]
        );
        assert!(crate::Lease::try_from(&store.execution).is_ok());
    }
}
