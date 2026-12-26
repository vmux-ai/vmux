use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::template::EntityTemplate;
use vmux_app::ecs::{Order, OrderPlugin, Ready, StatusPlugin};

#[derive(Component, Clone, Debug, PartialEq, Eq, FromTemplate)]
struct PaneSlot {
    workspace: Entity,
    slug: String,
    pinned: bool,
}

#[derive(Component)]
#[relationship(relationship_target = WorkspaceTabs)]
struct TabIn(Entity);

#[derive(Component)]
#[relationship_target(relationship = TabIn)]
struct WorkspaceTabs(Vec<Entity>);

#[test]
fn declarative_workspace_spawning_and_from_template_blueprints_compose_with_vmux_ecs() {
    let mut app = App::new();
    app.add_plugins((OrderPlugin, StatusPlugin));

    let root = app
        .world_mut()
        .spawn((
            Name::new("Workspace"),
            Ready,
            children![
                (Name::new("Alpha"), Order(10)),
                (Name::new("Beta"), Order(20)),
            ],
            related!(WorkspaceTabs[Name::new("Overview"), Name::new("Diff")]),
        ))
        .id();
    app.update();

    let child_names: Vec<&str> = app
        .world()
        .get::<Children>(root)
        .expect("workspace children")
        .iter()
        .filter_map(|child| app.world().get::<Name>(child).map(Name::as_str))
        .collect();
    assert_eq!(child_names, vec!["Alpha", "Beta"]);

    let tab_names: Vec<&str> = app
        .world()
        .get::<WorkspaceTabs>(root)
        .expect("workspace tabs")
        .iter()
        .filter_map(|tab| app.world().get::<Name>(tab).map(Name::as_str))
        .collect();
    assert_eq!(tab_names, vec!["Overview", "Diff"]);

    let base_slot = PaneSlotTemplate {
        workspace: EntityTemplate::from(root),
        slug: "editor".into(),
        pinned: false,
    };
    let mut pinned_slot = base_slot.clone_template();
    pinned_slot.slug = "terminal".into();
    pinned_slot.pinned = true;

    let built_base = app
        .world_mut()
        .spawn_empty()
        .build_template(&base_slot)
        .expect("build base pane slot");
    let built_pinned = app
        .world_mut()
        .spawn_empty()
        .build_template(&pinned_slot)
        .expect("build pinned pane slot");

    assert_eq!(
        built_base,
        PaneSlot {
            workspace: root,
            slug: "editor".into(),
            pinned: false,
        }
    );
    assert_eq!(
        built_pinned,
        PaneSlot {
            workspace: root,
            slug: "terminal".into(),
            pinned: true,
        }
    );
}
