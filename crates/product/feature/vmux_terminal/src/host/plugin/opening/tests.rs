use bevy::ecs::message::Messages;
use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use vmux_ecs::{PageMetadata, PageOpenError, PageOpenHandled, PageOpenId, PageOpenTask};
use vmux_flex::Visibility;
use vmux_layout::stack::Stack;
use vmux_layout::tab::Tab;
use vmux_layout::{Browser, TerminalLayoutSpawnRequest};
use vmux_space::model::BOOTSTRAP_SPACE_ID;
use vmux_space::{SpaceConfig, SpaceOverrides};

use super::super::tests::test_settings;
use super::{handle_page_open, spawn_layout_requested_content};
use crate::Terminal;
use crate::launch::TerminalLaunch;

struct PageOpenFixture;

#[cfg(test)]
impl PageOpenFixture {
    fn active_space(app: &mut App) {
        app.world_mut().spawn((
            vmux_layout::space::Space,
            vmux_layout::space::SpaceId(BOOTSTRAP_SPACE_ID.into()),
            Name::new("earth"),
            vmux_layout::profile::Profile {
                name: "Personal".into(),
            },
            vmux_layout::space::CurrentSpace,
        ));
    }

    fn spawn(app: &mut App, stack: Entity, url: &str) -> Entity {
        let id = PageOpenId::new();
        app.world_mut()
            .entity_mut(stack)
            .insert(vmux_ecs::PageNavigation::new(id));
        app.world_mut()
            .spawn(PageOpenTask {
                id,
                stack,
                url: url.to_string(),
                request_id: None,
            })
            .id()
    }
}

#[test]
fn terminal_page_open_accepts_url_without_trailing_slash() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(test_settings())
        .add_systems(Update, handle_page_open);
    PageOpenFixture::active_space(&mut app);

    let stack = app.world_mut().spawn(Stack::bundle()).id();
    let task = PageOpenFixture::spawn(&mut app, stack, "vmux://terminal");

    app.update();

    assert!(app.world().get::<PageOpenHandled>(task).is_some());
    let mut terminals = app.world_mut().query_filtered::<&ChildOf, With<Terminal>>();
    assert_eq!(
        terminals
            .iter(app.world())
            .filter(|child_of| child_of.get() == stack)
            .count(),
        1
    );
}

#[test]
fn terminal_page_open_retains_the_previous_surface_until_commit() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(test_settings())
        .add_systems(Update, handle_page_open);
    PageOpenFixture::active_space(&mut app);

    let previous_metadata = PageMetadata {
        url: "vmux://projects/".into(),
        title: "Projects".into(),
        ..Default::default()
    };
    let stack = app.world_mut().spawn(Stack::bundle()).id();
    app.world_mut()
        .entity_mut(stack)
        .insert(previous_metadata.clone());
    let previous = app
        .world_mut()
        .spawn((Browser, previous_metadata.clone(), ChildOf(stack)))
        .id();
    PageOpenFixture::spawn(&mut app, stack, "vmux://terminal");

    app.update();

    assert!(app.world().get_entity(previous).is_ok());
    assert_eq!(
        app.world().get::<PageMetadata>(stack),
        Some(&previous_metadata)
    );
    let terminal = app
        .world_mut()
        .query_filtered::<Entity, With<Terminal>>()
        .iter(app.world())
        .next()
        .unwrap();
    assert!(
        app.world()
            .get::<vmux_layout::hosted_page::SurfaceHandoff>(terminal)
            .is_some()
    );
    assert_eq!(
        app.world().get::<Visibility>(terminal),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn open_terminal_page_uses_per_space_startup_dir() {
    let dir = tempfile::tempdir().unwrap();
    let mut spaces = SpaceConfig::default();
    spaces.spaces.insert(
        BOOTSTRAP_SPACE_ID.to_string(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(dir.path().to_string_lossy().into()),
            ..Default::default()
        },
    );

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(test_settings())
        .insert_resource(spaces)
        .add_systems(Update, handle_page_open);
    PageOpenFixture::active_space(&mut app);

    let stack = app.world_mut().spawn(Stack::bundle()).id();
    PageOpenFixture::spawn(&mut app, stack, "vmux://terminal");

    app.update();

    let mut launches = app
        .world_mut()
        .query_filtered::<&TerminalLaunch, With<Terminal>>();
    let launch = launches.iter(app.world()).next().expect("terminal spawned");
    assert_eq!(launch.cwd, dir.path().to_string_lossy());
}

#[test]
fn open_terminal_page_without_workspace_uses_shell_default() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(test_settings())
        .add_systems(Update, handle_page_open);
    PageOpenFixture::active_space(&mut app);

    let stack = app.world_mut().spawn(Stack::bundle()).id();
    PageOpenFixture::spawn(&mut app, stack, "vmux://terminal");

    app.update();

    let mut launches = app
        .world_mut()
        .query_filtered::<&TerminalLaunch, With<Terminal>>();
    let launch = launches.iter(app.world()).next().expect("terminal spawned");
    assert!(launch.cwd.is_empty());
}

#[test]
fn open_terminal_page_prefers_ancestor_tab_startup_dir() {
    let space_dir = tempfile::tempdir().unwrap();
    let tab_dir = tempfile::tempdir().unwrap();
    let mut spaces = SpaceConfig::default();
    spaces.spaces.insert(
        BOOTSTRAP_SPACE_ID.to_string(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(space_dir.path().to_string_lossy().into()),
            ..Default::default()
        },
    );

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(test_settings())
        .insert_resource(spaces)
        .add_systems(Update, handle_page_open);
    PageOpenFixture::active_space(&mut app);

    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "t".into(),
            startup_dir: Some(tab_dir.path().to_string_lossy().into()),
        })
        .id();
    let stack = app.world_mut().spawn((Stack::bundle(), ChildOf(tab))).id();
    PageOpenFixture::spawn(&mut app, stack, "vmux://terminal");

    app.update();

    let mut launches = app
        .world_mut()
        .query_filtered::<&TerminalLaunch, With<Terminal>>();
    let launch = launches.iter(app.world()).next().expect("terminal spawned");
    assert_eq!(
        launch.cwd,
        tab_dir.path().canonicalize().unwrap().to_string_lossy()
    );
}

#[test]
fn open_terminal_page_rejects_invalid_ancestor_tab_startup_dir() {
    let fallback_dir = tempfile::tempdir().unwrap();
    let mut spaces = SpaceConfig::default();
    spaces.spaces.insert(
        BOOTSTRAP_SPACE_ID.to_string(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(fallback_dir.path().to_string_lossy().into()),
            ..Default::default()
        },
    );

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(test_settings())
        .insert_resource(spaces)
        .add_systems(Update, handle_page_open);
    PageOpenFixture::active_space(&mut app);

    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "t".into(),
            startup_dir: Some("/no/such/vmux-tab-workspace".into()),
        })
        .id();
    let stack = app.world_mut().spawn((Stack::bundle(), ChildOf(tab))).id();
    let task = PageOpenFixture::spawn(&mut app, stack, "vmux://terminal");

    app.update();

    assert!(app.world().get::<PageOpenError>(task).is_some());
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Terminal>>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn layout_terminal_rejects_invalid_ancestor_tab_startup_dir() {
    let fallback_dir = tempfile::tempdir().unwrap();
    let mut spaces = SpaceConfig::default();
    spaces.spaces.insert(
        BOOTSTRAP_SPACE_ID.to_string(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(fallback_dir.path().to_string_lossy().into()),
            ..Default::default()
        },
    );

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_message::<TerminalLayoutSpawnRequest>()
        .insert_resource(test_settings())
        .insert_resource(spaces)
        .add_systems(Update, spawn_layout_requested_content);
    PageOpenFixture::active_space(&mut app);

    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "t".into(),
            startup_dir: Some("/no/such/vmux-tab-workspace".into()),
        })
        .id();
    let stack = app.world_mut().spawn((Stack::bundle(), ChildOf(tab))).id();
    app.world_mut()
        .resource_mut::<Messages<TerminalLayoutSpawnRequest>>()
        .write(TerminalLayoutSpawnRequest { stack });

    app.update();

    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Terminal>>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn restore_reattaches_saved_process_id_when_persistent_service_is_active() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(test_settings())
        .add_systems(Update, handle_page_open);
    PageOpenFixture::active_space(&mut app);
    app.world_mut().spawn(vmux_ecs::service::ServicePersistent);

    let saved_pid = vmux_api::protocol::ProcessId::new();
    let stack = app
        .world_mut()
        .spawn((
            Stack::bundle(),
            vmux_ecs::store::PageRestore,
            crate::SavedTerminalProcess {
                process_id: saved_pid.to_string(),
            },
        ))
        .id();
    let task = PageOpenFixture::spawn(&mut app, stack, "vmux://terminal/");

    app.update();

    assert!(app.world().get::<PageOpenHandled>(task).is_some());
    let mut terminals = app.world_mut().query_filtered::<(
        Entity,
        &vmux_api::protocol::ProcessId,
        Has<crate::PendingServiceCreate>,
        Has<super::super::bundles::PendingServiceAttach>,
    ), With<Terminal>>();
    let (_, pid, pending_create, pending_attach) = terminals
        .iter(app.world())
        .next()
        .expect("reattached terminal spawned");
    assert_eq!(*pid, saved_pid);
    assert!(!pending_create);
    assert!(pending_attach);
}
