use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_api::extension::ExtToggleRequest;
use vmux_app::VmuxEcsPlugin;
use vmux_app::extension::ExtensionPlugin;
use vmux_app::extension::snapshot::{ExtEntry, Index};
use vmux_app::extension::{
    CatalogSnapshot, Root, Scope, Seed, ToggleBundle, WriteCompleted, WriteTaskRequest,
};
use vmux_app::job::JobsPlugin;

#[test]
fn an_independent_extension_core_keeps_profile_grants_separate_and_commits_after_io() {
    let mut app = App::new();
    app.add_plugins((VmuxEcsPlugin, JobsPlugin, ExtensionPlugin::default()));
    let mut snapshot = Index::default();
    let mut package = ExtEntry {
        id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
        name: "Shared package".into(),
        version: "1".into(),
        permissions: vec!["tabs".into()],
        ..Default::default()
    };
    package.profile_enabled.insert("personal".into(), false);
    package.profile_enabled.insert("work".into(), false);
    snapshot.entries.push(package);
    let root = app
        .world_mut()
        .spawn((Root("/consumer/extensions".into()), Seed(Ok(snapshot))))
        .id();
    app.update();
    let ticket = app.world().get::<Scope>(root).unwrap().0.clone();
    app.world_mut().spawn(ToggleBundle::from((
        ticket,
        "work".into(),
        ExtToggleRequest {
            id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            enabled: true,
            approve_permissions: true,
        },
    )));
    app.update();
    let write = app
        .world_mut()
        .resource_mut::<Messages<WriteTaskRequest>>()
        .drain()
        .next()
        .unwrap();
    assert!(
        !app.world()
            .get::<CatalogSnapshot>(root)
            .unwrap()
            .index
            .as_ref()
            .unwrap()
            .entries[0]
            .profile_enabled
            .get("work")
            .copied()
            .unwrap_or(false)
    );
    app.world_mut().write_message(WriteCompleted {
        ticket: write.ticket,
        operation: write.operation,
        revision: write.revision,
        result: Ok(()),
    });
    app.update();
    let snapshot = app
        .world()
        .get::<CatalogSnapshot>(root)
        .unwrap()
        .index
        .as_ref()
        .unwrap();
    assert!(
        snapshot.entries[0]
            .profile_enabled
            .get("work")
            .copied()
            .unwrap_or(false)
    );
    assert!(
        !snapshot.entries[0]
            .profile_enabled
            .get("personal")
            .copied()
            .unwrap_or(false)
    );
    assert_eq!(
        snapshot.entries[0]
            .approved_grants
            .get("work")
            .cloned()
            .unwrap_or_default()
            .permissions,
        ["tabs"]
    );
    assert!(
        snapshot.entries[0]
            .approved_grants
            .get("personal")
            .cloned()
            .unwrap_or_default()
            .permissions
            .is_empty()
    );
}
