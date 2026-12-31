use std::collections::{BTreeMap, HashMap};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_contract::event::{ProjectRow, ProjectRowKind};
use vmux_manifest::settings::SettingsSaveRequest;

use super::{SpaceConfig, SpaceKey, SpaceProject, SpaceProjectRecord};

pub struct SpaceSettingsPolicyPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PolicyStep {
    Project,
    Known,
    Sync,
}

impl Plugin for SpaceSettingsPolicyPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RememberSpaceProject>()
            .add_message::<ActivateSpaceProject>()
            .add_message::<ForgetSpaceProject>()
            .add_message::<RenameKnownProject>()
            .add_message::<AssociateKnownProject>()
            .configure_sets(
                Update,
                (PolicyStep::Project, PolicyStep::Known, PolicyStep::Sync)
                    .chain()
                    .in_set(SpaceSettingsPolicySet),
            )
            .add_systems(
                Update,
                (
                    (remember_project, activate_project, forget_project)
                        .chain()
                        .in_set(PolicyStep::Project),
                    (apply_rename_known_project, apply_associate_known_project)
                        .chain()
                        .in_set(PolicyStep::Known),
                    sync_entities.in_set(PolicyStep::Sync),
                ),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpaceSettingsPolicySet;

#[derive(Component)]
pub struct SpaceSetting;

#[derive(Component)]
#[vmux_api::string_id]
pub struct SpaceSettingKey(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SpaceStartupUrl(pub Option<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SpaceActiveProject(pub Option<String>);

#[derive(Component)]
pub struct KnownProject;

#[derive(Component)]
#[vmux_api::string_id]
pub struct KnownProjectId(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct KnownProjectPath(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct KnownProjectCheckout(pub Option<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct KnownProjectLabel(pub Option<String>);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownProjectOrder(pub usize);

#[derive(Component)]
pub struct SpaceProjectBinding;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceBindingTarget(pub Entity);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceBindingProject(pub Entity);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SpaceBindingCheckout(pub Option<String>);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceBindingOrder(pub usize);

#[derive(Message, Clone, Debug)]
pub struct RememberSpaceProject {
    pub space_id: String,
    pub project: SpaceProject,
}

#[derive(Message, Clone, Debug)]
pub struct ActivateSpaceProject {
    pub space_id: String,
    pub path: String,
}

#[derive(Message, Clone, Debug)]
pub struct ForgetSpaceProject {
    pub space_id: String,
    pub path: String,
}

#[derive(Message, Clone, Debug)]
pub struct RenameKnownProject {
    pub id: String,
    pub name: String,
}

#[derive(Message, Clone, Debug)]
pub struct AssociateKnownProject {
    pub path: String,
    pub id: String,
}

fn remember_project(
    mut requests: PopulatedMessageReader<RememberSpaceProject>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let Some(mut config) = config.iter_mut().next() else {
        requests.clear();
        return;
    };
    let mut changed = false;
    for request in requests.read() {
        let record = SpaceProjectRecord {
            space_id: request.space_id.clone(),
            project: request.project.clone(),
        };
        if Box::<dyn FnOnce(&mut SpaceConfig) -> bool>::from(record)(
            config.bypass_change_detection(),
        ) {
            changed = true;
        }
    }
    if changed {
        config.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

fn activate_project(
    mut requests: PopulatedMessageReader<ActivateSpaceProject>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let Some(mut config) = config.iter_mut().next() else {
        requests.clear();
        return;
    };
    let mut changed = false;
    let inner = config.bypass_change_detection();
    for request in requests.read() {
        let Ok(key) = SpaceKey::try_from((&SpaceKey(request.space_id.clone()), &inner.spaces))
        else {
            continue;
        };
        let Some(overrides) = inner.spaces.get_mut(&key.0) else {
            continue;
        };
        let Some(in_use) = overrides
            .projects
            .iter()
            .find(|p| p.as_ref() == request.path || p.path == request.path)
            .map(|p| p.as_ref().to_string())
        else {
            continue;
        };
        if overrides.active_project.as_deref() != Some(in_use.as_str()) {
            overrides.active_project = Some(in_use);
            changed = true;
        }
    }
    if changed {
        config.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

fn forget_project(
    mut requests: PopulatedMessageReader<ForgetSpaceProject>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let Some(mut config) = config.iter_mut().next() else {
        requests.clear();
        return;
    };
    let mut changed = false;
    let inner = config.bypass_change_detection();
    for request in requests.read() {
        let forgot = SpaceKey::try_from((&SpaceKey(request.space_id.clone()), &inner.spaces))
            .ok()
            .and_then(|key| inner.spaces.get_mut(&key.0))
            .is_some_and(|overrides| {
                let Some(at) = overrides
                    .projects
                    .iter()
                    .position(|p| p.as_ref() == request.path || p.path == request.path)
                else {
                    return false;
                };
                let removed = overrides.projects.remove(at);
                if overrides
                    .active_project
                    .as_deref()
                    .is_some_and(|a| a == removed.as_ref() || a == removed.path)
                {
                    overrides.active_project =
                        overrides.projects.first().map(|p| p.as_ref().to_string());
                }
                true
            });
        if forgot {
            changed = true;
        }
    }
    if changed {
        config.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

fn apply_rename_known_project(
    mut requests: PopulatedMessageReader<RenameKnownProject>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let Some(mut config) = config.iter_mut().next() else {
        requests.clear();
        return;
    };
    let mut changed = false;
    let inner = config.bypass_change_detection();
    for request in requests.read() {
        let name = request.name.trim();
        if name.is_empty() {
            continue;
        }
        for project in inner
            .projects
            .iter_mut()
            .chain(inner.spaces.values_mut().flat_map(|s| &mut s.projects))
        {
            if project.id == request.id && project.label.as_deref() != Some(name) {
                project.label = Some(name.to_string());
                changed = true;
            }
        }
    }
    if changed {
        config.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

fn apply_associate_known_project(
    mut requests: PopulatedMessageReader<AssociateKnownProject>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let Some(mut config) = config.iter_mut().next() else {
        requests.clear();
        return;
    };
    let mut changed = false;
    let inner = config.bypass_change_detection();
    for request in requests.read() {
        for project in inner
            .projects
            .iter_mut()
            .chain(inner.spaces.values_mut().flat_map(|s| &mut s.projects))
        {
            if project.path == request.path && project.id != request.id {
                project.id = request.id.clone();
                changed = true;
            }
        }
    }
    if changed {
        config.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

fn sync_entities(
    config: Query<Ref<SpaceConfig>>,
    existing_spaces: Query<Entity, With<SpaceSetting>>,
    existing_projects: Query<Entity, With<KnownProject>>,
    existing_bindings: Query<Entity, With<SpaceProjectBinding>>,
    mut commands: Commands,
) {
    let Some(config) = config.iter().next() else {
        return;
    };
    if !config.is_added()
        && !config.is_changed()
        && (!existing_spaces.is_empty() || config.spaces.is_empty())
        && (!existing_projects.is_empty() || config.projects.is_empty())
    {
        return;
    }
    for entity in &existing_bindings {
        commands.entity(entity).despawn();
    }
    for entity in &existing_spaces {
        commands.entity(entity).despawn();
    }
    for entity in &existing_projects {
        commands.entity(entity).despawn();
    }

    let mut projects_by_path: HashMap<String, Entity> = HashMap::new();
    let mut next_order = 0usize;
    for project in &config.projects {
        let entity = commands
            .spawn((
                KnownProject,
                KnownProjectId(project.id.clone()),
                KnownProjectPath(project.path.clone()),
                KnownProjectCheckout(project.checkout.clone()),
                KnownProjectLabel(project.label.clone()),
                KnownProjectOrder(next_order),
            ))
            .id();
        projects_by_path.insert(project.path.clone(), entity);
        next_order += 1;
    }

    let sorted_spaces: BTreeMap<_, _> = config.spaces.iter().collect();
    for (key, overrides) in sorted_spaces {
        let space_entity = commands
            .spawn((
                SpaceSetting,
                SpaceSettingKey(key.clone()),
                SpaceStartupUrl(overrides.startup_url.clone()),
                SpaceActiveProject(overrides.active_project.clone()),
            ))
            .id();
        for (index, project) in overrides.projects.iter().enumerate() {
            let project_entity = match projects_by_path.get(&project.path) {
                Some(entity) => *entity,
                None => {
                    let entity = commands
                        .spawn((
                            KnownProject,
                            KnownProjectId(project.id.clone()),
                            KnownProjectPath(project.path.clone()),
                            KnownProjectCheckout(project.checkout.clone()),
                            KnownProjectLabel(project.label.clone()),
                            KnownProjectOrder(next_order),
                        ))
                        .id();
                    projects_by_path.insert(project.path.clone(), entity);
                    next_order += 1;
                    entity
                }
            };
            commands.spawn((
                SpaceProjectBinding,
                SpaceBindingTarget(space_entity),
                SpaceBindingProject(project_entity),
                SpaceBindingCheckout(project.checkout.clone()),
                SpaceBindingOrder(index),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use bevy_ecs::message::Messages;

    struct PolicyFixture {
        app: App,
    }

    impl PolicyFixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins(SpaceSettingsPolicyPlugin)
                .add_message::<SettingsSaveRequest>();
            app.world_mut().spawn(SpaceConfig::default());
            Self { app }
        }

        fn save_count(&mut self) -> usize {
            self.app
                .world_mut()
                .resource_mut::<Messages<SettingsSaveRequest>>()
                .drain()
                .count()
        }

        fn space_entity(&mut self, space_id: &str) -> Option<Entity> {
            let target = String::from(&SpaceKey(space_id.to_string()));
            let world = self.app.world_mut();
            world
                .query_filtered::<(Entity, &SpaceSettingKey), With<SpaceSetting>>()
                .iter(world)
                .find(|(_, key)| {
                    key.0 == space_id || String::from(&SpaceKey(key.0.clone())) == target
                })
                .map(|(entity, _)| entity)
        }

        fn bound_projects(
            &mut self,
            space: Entity,
        ) -> Vec<(usize, String, SpaceProject, Option<String>)> {
            let world = self.app.world_mut();
            let bindings: Vec<(Entity, Option<String>, usize)> = world
                .query_filtered::<(
                    &SpaceBindingTarget,
                    &SpaceBindingProject,
                    &SpaceBindingCheckout,
                    &SpaceBindingOrder,
                ), With<SpaceProjectBinding>>()
                .iter(world)
                .filter(|(target, _, _, _)| target.0 == space)
                .map(|(_, project_ref, checkout, order)| {
                    (project_ref.0, checkout.0.clone(), order.0)
                })
                .collect();
            let mut items = Vec::new();
            for (project_entity, checkout, order) in bindings {
                let Some(id) = world.get::<KnownProjectId>(project_entity) else {
                    continue;
                };
                let Some(path) = world.get::<KnownProjectPath>(project_entity) else {
                    continue;
                };
                let Some(label) = world.get::<KnownProjectLabel>(project_entity) else {
                    continue;
                };
                let project = SpaceProject {
                    id: id.0.clone(),
                    path: path.0.clone(),
                    checkout: checkout.clone(),
                    parent: None,
                    label: label.0.clone(),
                };
                let in_use = project.as_ref().to_string();
                items.push((order, in_use, project, checkout));
            }
            items.sort_by_key(|(order, _, _, _)| *order);
            items
        }

        fn rows(&mut self, space_id: &str) -> Vec<ProjectRow> {
            let mut rows = Vec::new();
            if let Some(space) = self.space_entity(space_id) {
                let active = self.active_dir(space_id);
                for (_, in_use, project, checkout) in self.bound_projects(space) {
                    if rows.iter().any(|row: &ProjectRow| row.path == in_use) {
                        continue;
                    }
                    rows.push(ProjectRow {
                        is_active: active.as_deref() == Some(in_use.as_str()),
                        is_worktree: checkout.is_some(),
                        missing: !Path::new(&in_use).is_dir(),
                        path: in_use,
                        identity: if project.id.is_empty() {
                            project.path.clone()
                        } else {
                            project.id.clone()
                        },
                        label: <&str>::from(&project).to_string(),
                        display_path: project.path,
                        depth: 0,
                        branch: String::new(),
                        kind: ProjectRowKind::Project,
                        expanded: false,
                    });
                }
            }
            let world = self.app.world_mut();
            let mut known: Vec<(usize, SpaceProject)> = world
                .query_filtered::<(
                    &KnownProjectId,
                    &KnownProjectPath,
                    &KnownProjectCheckout,
                    &KnownProjectLabel,
                    &KnownProjectOrder,
                ), With<KnownProject>>()
                .iter(world)
                .map(|(id, path, checkout, label, order)| {
                    (
                        order.0,
                        SpaceProject {
                            id: id.0.clone(),
                            path: path.0.clone(),
                            checkout: checkout.0.clone(),
                            parent: None,
                            label: label.0.clone(),
                        },
                    )
                })
                .collect();
            known.sort_by_key(|(order, _)| *order);
            for (_, project) in known {
                let in_use = project.as_ref().to_string();
                if rows.iter().any(|row| row.path == in_use) {
                    continue;
                }
                rows.push(ProjectRow {
                    is_active: false,
                    is_worktree: project.checkout.is_some(),
                    missing: !Path::new(&in_use).is_dir(),
                    path: in_use,
                    identity: if project.id.is_empty() {
                        project.path.clone()
                    } else {
                        project.id.clone()
                    },
                    label: <&str>::from(&project).to_string(),
                    display_path: project.path,
                    depth: 0,
                    branch: String::new(),
                    kind: ProjectRowKind::Project,
                    expanded: false,
                });
            }
            rows
        }

        fn active_dir(&mut self, space_id: &str) -> Option<String> {
            let space = self.space_entity(space_id)?;
            let active = self.app.world().get::<SpaceActiveProject>(space)?.0.clone();
            let rows = self.bound_projects(space);
            active
                .as_deref()
                .filter(|a| rows.iter().any(|(_, in_use, _, _)| in_use == a))
                .map(str::to_string)
                .or_else(|| rows.first().map(|(_, in_use, _, _)| in_use.clone()))
        }
    }

    #[test]
    fn typed_space_project_messages_update_canonical_entities_and_request_save() {
        let mut fixture = PolicyFixture::new();
        fixture.app.world_mut().write_message(RememberSpaceProject {
            space_id: "Work/Main".to_string(),
            project: SpaceProject::from(("/repo/app", "/worktrees/a")),
        });
        fixture.app.update();

        assert_eq!(fixture.save_count(), 1);
        assert_eq!(
            fixture.active_dir("work-main").as_deref(),
            Some("/worktrees/a")
        );
        let rows = fixture.rows("work-main");
        assert_eq!(rows.len(), 1);
        assert!(rows[0].is_active);
        assert!(rows[0].is_worktree);
        let id = rows[0].identity.clone();
        assert!(!id.is_empty());

        fixture.app.world_mut().write_message(RenameKnownProject {
            id: id.clone(),
            name: "Primary App".to_string(),
        });
        fixture.app.update();

        assert_eq!(fixture.save_count(), 1);
        assert_eq!(fixture.rows("work-main")[0].label, "Primary App");

        fixture.app.world_mut().write_message(ForgetSpaceProject {
            space_id: "work-main".to_string(),
            path: "/repo/app".to_string(),
        });
        fixture.app.update();

        assert_eq!(fixture.save_count(), 1);
        assert_eq!(fixture.active_dir("work-main"), None);
    }

    #[test]
    fn associate_and_activate_messages_sync_canonical_space_bindings() {
        let mut fixture = PolicyFixture::new();
        fixture.app.world_mut().write_message(RememberSpaceProject {
            space_id: "dev".to_string(),
            project: SpaceProject::from("/repo/alpha"),
        });
        fixture.app.world_mut().write_message(RememberSpaceProject {
            space_id: "dev".to_string(),
            project: SpaceProject::from("/repo/beta"),
        });
        fixture.app.update();
        let _ = fixture.save_count();

        fixture
            .app
            .world_mut()
            .write_message(AssociateKnownProject {
                path: "/repo/alpha".to_string(),
                id: "canonical-alpha-id".to_string(),
            });
        fixture.app.world_mut().write_message(ActivateSpaceProject {
            space_id: "dev".to_string(),
            path: "/repo/alpha".to_string(),
        });
        fixture.app.update();

        assert_eq!(fixture.save_count(), 2);
        assert_eq!(fixture.active_dir("dev").as_deref(), Some("/repo/alpha"));
        let rows = fixture.rows("dev");
        let alpha = rows.iter().find(|row| row.path == "/repo/alpha").unwrap();
        assert_eq!(alpha.identity, "canonical-alpha-id");
        assert!(alpha.is_active);
    }
}
