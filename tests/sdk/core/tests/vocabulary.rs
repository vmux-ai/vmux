use std::path::Path;

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_app::contract::ProfileId;
use vmux_app::ecs::time::TimePlugin;
use vmux_app::ecs::{
    Busy, Collapsed, ContentDigest, Description, Disabled, Failure, FilePath, Icon, Loading,
    Operation, OperationBundle, OperationPlugin, OperationState, OperationTarget, Order,
    OrderPlugin, OrderPosition, Pin, PrimitivesPlugin, Progress, Ready, RenamePlugin,
    RenameRequest, Renamed, ReorderRequest, Reordered, Retired, StatusPlugin, Toggle,
    TogglePlugin, Toggled, TogglesPlugin,
};

#[derive(Component, Default)]
struct Archived;

#[derive(Resource, Default)]
struct ObservedEvents {
    renamed: Vec<(Entity, Option<String>, String)>,
    reordered: Vec<(Entity, u32)>,
    toggled_disabled: Vec<(Entity, bool)>,
    toggled_archived: Vec<(Entity, bool)>,
}

fn on_renamed(trigger: On<Renamed>, mut observed: ResMut<ObservedEvents>) {
    let event = trigger.event();
    observed
        .renamed
        .push((event.entity, event.previous.clone(), event.name.clone()));
}

fn on_reordered(trigger: On<Reordered>, mut observed: ResMut<ObservedEvents>) {
    let event = trigger.event();
    observed.reordered.push((event.entity, event.order));
}

fn on_disabled(trigger: On<Toggled<Disabled>>, mut observed: ResMut<ObservedEvents>) {
    let event = trigger.event();
    observed
        .toggled_disabled
        .push((event.entity, event.enabled));
}

fn on_archived(trigger: On<Toggled<Archived>>, mut observed: ResMut<ObservedEvents>) {
    let event = trigger.event();
    observed
        .toggled_archived
        .push((event.entity, event.enabled));
}

#[test]
fn vocabulary_plugins_compose_headlessly_through_vmux_app_ecs() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        PrimitivesPlugin,
        OperationPlugin,
        RenamePlugin,
        OrderPlugin,
        TogglesPlugin,
        TogglePlugin::<Archived>::default(),
        StatusPlugin,
    ))
    .init_resource::<ObservedEvents>()
    .add_observer(on_renamed)
    .add_observer(on_reordered)
    .add_observer(on_disabled)
    .add_observer(on_archived);

    let root = app
        .world_mut()
        .spawn((
            Name::new("Workspace"),
            Description("Headless consumer workspace".into()),
            Icon::from("folder"),
            ProfileId("default".into()),
        ))
        .id();

    app.world_mut().trigger(RenameRequest {
        entity: root,
        name: "   ".into(),
    });
    app.world_mut().trigger(RenameRequest {
        entity: root,
        name: "  Notes Workspace  ".into(),
    });
    app.world_mut().flush();

    assert_eq!(
        app.world().get::<Name>(root).map(Name::as_str),
        Some("Notes Workspace")
    );
    assert_eq!(
        app.world().get::<Icon>(root).map(AsRef::as_ref),
        Some("folder")
    );
    assert_eq!(
        app.world().get::<ProfileId>(root).map(|id| id.0.as_str()),
        Some("default")
    );

    let first = app
        .world_mut()
        .spawn((Name::new("First"), Order(10), ChildOf(root)))
        .id();
    let second = app
        .world_mut()
        .spawn((Name::new("Second"), Order(2), ChildOf(root)))
        .id();
    let third = app
        .world_mut()
        .spawn((Name::new("Third"), Order::END, ChildOf(root)))
        .id();
    app.update();

    assert_eq!(app.world().get::<Order>(second), Some(&Order(0)));
    assert_eq!(app.world().get::<Order>(first), Some(&Order(1)));
    assert_eq!(app.world().get::<Order>(third), Some(&Order(2)));

    app.world_mut().trigger(ReorderRequest {
        entity: third,
        position: OrderPosition::Before(second),
    });
    app.world_mut().flush();
    assert_eq!(app.world().get::<Order>(third), Some(&Order(0)));
    assert_eq!(app.world().get::<Order>(second), Some(&Order(1)));
    assert_eq!(app.world().get::<Order>(first), Some(&Order(2)));

    app.world_mut().despawn(second);
    app.update();
    assert_eq!(app.world().get::<Order>(third), Some(&Order(0)));
    assert_eq!(app.world().get::<Order>(first), Some(&Order(1)));

    app.world_mut().trigger(Toggle::<Pin>::from(first));
    app.world_mut().trigger(Toggle::<Collapsed>::from(first));
    app.world_mut().trigger(Toggle::<Disabled>::from(first));
    app.world_mut().trigger(Toggle::<Archived>::from(first));
    app.world_mut().flush();
    assert!(app.world().get::<Pin>(first).is_some());
    assert!(app.world().get::<Collapsed>(first).is_some());
    assert!(app.world().get::<Disabled>(first).is_some());
    assert!(app.world().get::<Archived>(first).is_some());

    app.world_mut().trigger(Toggle::<Disabled>::from(first));
    app.world_mut().flush();
    assert!(app.world().get::<Disabled>(first).is_none());

    let observed = app.world().resource::<ObservedEvents>();
    assert_eq!(
        observed.renamed,
        vec![(root, Some("Workspace".into()), "Notes Workspace".into())]
    );
    assert_eq!(observed.reordered, vec![(third, 0)]);
    assert_eq!(
        observed.toggled_disabled,
        vec![(first, true), (first, false)]
    );
    assert_eq!(observed.toggled_archived, vec![(first, true)]);
}

#[test]
fn status_hooks_and_resource_addressing_compose_without_host_features() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, PrimitivesPlugin, OperationPlugin, StatusPlugin));

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sub/../doc.txt");
    std::fs::write(dir.path().join("doc.txt"), b"vmux").unwrap();
    let path = FilePath::from(file.as_path());
    let digest = ContentDigest::try_from(path.as_ref()).unwrap();
    assert_eq!(
        path.as_ref(),
        dir.path().canonicalize().unwrap().join("doc.txt")
    );
    assert_eq!(FilePath::from("a/./b/../c").as_ref(), Path::new("a/c"));
    assert_eq!(digest, ContentDigest::from(b"vmux".as_slice()));
    assert_eq!(
        digest.as_ref().parse::<ContentDigest>().unwrap(),
        digest
    );

    let document = app
        .world_mut()
        .spawn((
            path,
            digest,
            Loading,
            Busy,
            Progress {
                completed: 1,
                total: Some(2),
                label: Some("Syncing".into()),
            },
        ))
        .id();
    app.world_mut().flush();
    assert!(app.world().get::<Loading>(document).is_some());

    app.world_mut()
        .entity_mut(document)
        .insert(Failure::new("io error"));
    app.world_mut().flush();
    assert!(app.world().get::<Loading>(document).is_none());
    assert_eq!(
        app.world().get::<Failure>(document).map(AsRef::as_ref),
        Some("io error")
    );

    app.world_mut().entity_mut(document).insert(Ready);
    app.world_mut().flush();
    assert!(app.world().get::<Ready>(document).is_some());
    assert!(app.world().get::<Failure>(document).is_none());

    let child_op = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("doc.sync").unwrap().running(),
            ChildOf(document),
        ))
        .id();
    let targeted_op = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("doc.index").unwrap(),
            OperationTarget::new(document),
        ))
        .id();
    let finished_op = app
        .world_mut()
        .spawn((Operation, OperationState::Succeeded, ChildOf(document)))
        .id();

    app.world_mut().entity_mut(document).insert(Retired);
    app.world_mut().flush();

    assert!(app.world().get::<Retired>(document).is_some());
    assert!(app.world().get::<Busy>(document).is_none());
    assert_eq!(
        app.world().get::<OperationState>(child_op),
        Some(&OperationState::Canceled)
    );
    assert_eq!(
        app.world().get::<OperationState>(targeted_op),
        Some(&OperationState::Canceled)
    );
    assert_eq!(
        app.world().get::<OperationState>(finished_op),
        Some(&OperationState::Succeeded)
    );
}
