use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use vmux_ecs::time::TimePlugin;

use bevy_app::App;
use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemState;
use vmux_ecs::IdentityIndex;
use vmux_project::{
    Archived, Hidden, LoadCompleted, LoadRequest, PendingProjectArchive, Project, ProjectId,
    ProjectPlugin, Record, Registered, RegistrationData, RegistrationFilter, Root, Snapshot,
    WriteResult, WriteTaskRequest,
};

struct Harness {
    app: App,
    root: PathBuf,
    owner: Entity,
}

impl Harness {
    fn with_snapshot(snapshot: Snapshot) -> Self {
        let mut app = App::new();
        app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, ProjectPlugin));
        let root = PathBuf::from("/projects");
        let owner = app.world_mut().spawn(Root(root.clone())).id();
        app.update();
        let request = app
            .world_mut()
            .resource_mut::<Messages<LoadRequest>>()
            .drain()
            .next()
            .expect("load request");
        app.world_mut().write_message(LoadCompleted {
            ticket: request.ticket,
            result: Ok(snapshot),
        });
        app.update();
        Self { app, root, owner }
    }

    fn set_archived(&mut self, url: &str, archived: bool) {
        self.app.world_mut().spawn(PendingProjectArchive {
            root: self.root.clone(),
            url: url.into(),
            archived,
        });
        self.app.update();
        let request = self
            .app
            .world_mut()
            .resource_mut::<Messages<WriteTaskRequest>>()
            .drain()
            .next()
            .expect("write task request");
        let hidden = request.snapshot.hidden.clone();
        self.app.world_mut().write_message(WriteResult {
            ticket: request.ticket,
            result: Ok(hidden),
        });
        self.app.update();
    }

    fn active_project_ids(&mut self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .app
            .world_mut()
            .query_filtered::<&ProjectId, With<Project>>()
            .iter(self.app.world())
            .map(|id| id.0.clone())
            .collect();
        ids.sort();
        ids
    }

    fn all_project_ids(&mut self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .app
            .world_mut()
            .query_filtered::<&ProjectId, (With<Project>, Allow<Disabled>)>()
            .iter(self.app.world())
            .map(|id| id.0.clone())
            .collect();
        ids.sort();
        ids
    }

    fn snapshot(&mut self) -> Snapshot {
        let mut state =
            SystemState::<Query<RegistrationData, RegistrationFilter>>::new(self.app.world_mut());
        let registrations = state.get(self.app.world()).expect("registrations");
        Snapshot::from((&registrations, Path::new("/projects")))
    }
}

#[test]
fn archiving_disables_project_entity_for_default_queries_and_unarchiving_restores_it() {
    let mut initial = Snapshot::default();
    initial.projects.insert(
        "vmux://projects/alpha".into(),
        Record {
            name: "Alpha".into(),
            directory: PathBuf::from("/projects/alpha"),
            repository: None,
            revision: 1,
        },
    );
    initial.projects.insert(
        "vmux://projects/beta".into(),
        Record {
            name: "Beta".into(),
            directory: PathBuf::from("/projects/beta"),
            repository: None,
            revision: 1,
        },
    );
    let mut harness = Harness::with_snapshot(initial);
    let alpha = harness
        .app
        .world_mut()
        .query_filtered::<(Entity, &ProjectId), With<Registered>>()
        .iter(harness.app.world())
        .find(|(_, id)| id.0 == "vmux://projects/alpha")
        .expect("alpha entity")
        .0;

    assert_eq!(
        harness.active_project_ids(),
        vec!["vmux://projects/alpha", "vmux://projects/beta"]
    );

    harness.set_archived("vmux://projects/alpha", true);

    assert!(harness.app.world().get::<Archived>(alpha).is_some());
    assert!(harness.app.world().get::<Disabled>(alpha).is_some());
    assert_eq!(harness.active_project_ids(), vec!["vmux://projects/beta"]);
    assert_eq!(
        harness.all_project_ids(),
        vec!["vmux://projects/alpha", "vmux://projects/beta"]
    );
    let archived_snapshot = harness.snapshot();
    assert!(
        archived_snapshot
            .projects
            .contains_key("vmux://projects/alpha")
    );
    assert!(archived_snapshot.archived.contains("vmux://projects/alpha"));

    harness.set_archived("vmux://projects/alpha", false);

    assert!(harness.app.world().get::<Archived>(alpha).is_none());
    assert!(harness.app.world().get::<Disabled>(alpha).is_none());
    assert_eq!(
        harness.active_project_ids(),
        vec!["vmux://projects/alpha", "vmux://projects/beta"]
    );
    let restored_alpha = harness
        .app
        .world_mut()
        .query_filtered::<(Entity, &ProjectId), With<Registered>>()
        .iter(harness.app.world())
        .find(|(_, id)| id.0 == "vmux://projects/alpha")
        .expect("restored alpha entity")
        .0;
    assert_eq!(restored_alpha, alpha);
    assert!(
        !harness
            .snapshot()
            .archived
            .contains("vmux://projects/alpha")
    );
}

#[test]
fn restored_archived_and_hidden_projects_are_disabled_while_active_projects_remain_queryable() {
    let mut initial = Snapshot::default();
    initial.projects.insert(
        "vmux://projects/active".into(),
        Record {
            name: "Active".into(),
            directory: PathBuf::from("/projects/active"),
            repository: None,
            revision: 1,
        },
    );
    initial.projects.insert(
        "vmux://projects/archived".into(),
        Record {
            name: "Archived".into(),
            directory: PathBuf::from("/projects/archived"),
            repository: None,
            revision: 1,
        },
    );
    initial.archived.insert("vmux://projects/archived".into());
    initial.hidden.insert("vmux://projects/hidden".into());
    let mut harness = Harness::with_snapshot(initial);

    assert_eq!(harness.active_project_ids(), vec!["vmux://projects/active"]);
    assert_eq!(
        harness.all_project_ids(),
        vec![
            "vmux://projects/active",
            "vmux://projects/archived",
            "vmux://projects/hidden",
        ]
    );
    let snapshot = harness.snapshot();
    assert_eq!(snapshot.projects.len(), 2);
    assert_eq!(
        snapshot.archived,
        BTreeSet::from(["vmux://projects/archived".into()])
    );
    assert_eq!(
        snapshot.hidden,
        BTreeSet::from(["vmux://projects/hidden".into()])
    );
}

#[test]
fn archived_and_hidden_compose_disabled_without_re_enabling_prematurely() {
    let mut harness = Harness::with_snapshot(Snapshot::default());
    let entity = harness
        .app
        .world_mut()
        .spawn((
            Project,
            ProjectId("vmux://projects/composed".into()),
            ChildOf(harness.owner),
            Archived,
            Hidden,
        ))
        .id();

    assert!(harness.app.world().get::<Disabled>(entity).is_some());
    assert!(harness.active_project_ids().is_empty());

    harness
        .app
        .world_mut()
        .entity_mut(entity)
        .remove::<Archived>();
    assert!(harness.app.world().get::<Disabled>(entity).is_some());
    assert!(harness.active_project_ids().is_empty());

    harness
        .app
        .world_mut()
        .entity_mut(entity)
        .remove::<Hidden>();
    assert!(harness.app.world().get::<Disabled>(entity).is_none());
    assert_eq!(
        harness.active_project_ids(),
        vec!["vmux://projects/composed"]
    );

    harness
        .app
        .world_mut()
        .entity_mut(entity)
        .insert((Archived, Hidden));
    assert!(harness.app.world().get::<Disabled>(entity).is_some());

    harness
        .app
        .world_mut()
        .entity_mut(entity)
        .remove::<(Archived, Hidden)>();
    assert!(harness.app.world().get::<Disabled>(entity).is_none());
    assert_eq!(
        harness.active_project_ids(),
        vec!["vmux://projects/composed"]
    );
}

#[test]
fn unarchiving_an_unregistered_project_enables_pruning_and_root_reset_cleans_disabled_children() {
    let mut initial = Snapshot::default();
    initial.projects.insert(
        "vmux://projects/registered".into(),
        Record {
            name: "Registered".into(),
            directory: PathBuf::from("/projects/registered"),
            repository: None,
            revision: 1,
        },
    );
    initial.archived.insert("vmux://projects/registered".into());
    initial
        .archived
        .insert("vmux://projects/unregistered".into());
    initial.hidden.insert("vmux://projects/hidden".into());
    let mut harness = Harness::with_snapshot(initial);

    harness.set_archived("vmux://projects/unregistered", false);
    assert_eq!(
        harness.all_project_ids(),
        vec!["vmux://projects/hidden", "vmux://projects/registered"]
    );

    harness
        .app
        .world_mut()
        .entity_mut(harness.owner)
        .insert(Root(PathBuf::from("/replacement")));
    harness.app.update();

    assert!(harness.all_project_ids().is_empty());
    let index = harness.app.world().resource::<IdentityIndex<ProjectId>>();
    assert_eq!(
        index
            .identities
            .entity(&ProjectId("vmux://projects/registered".into())),
        Ok(None)
    );
    assert_eq!(
        index
            .identities
            .entity(&ProjectId("vmux://projects/hidden".into())),
        Ok(None)
    );
}
