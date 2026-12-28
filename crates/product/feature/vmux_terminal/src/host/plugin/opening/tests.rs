use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_contract::layout::TerminalLayoutSpawnRequest;
use vmux_contract::layout::stack::StackBundle;
use vmux_contract::layout::surface::Browser;
use vmux_contract::layout::tab::Tab;
use vmux_contract::space::{BOOTSTRAP_SPACE_ID, SpaceOverrides, SpaceWorkspaces};
use vmux_contract::{PageOpenError, PageOpenHandled, PageOpenTask};
use vmux_ecs::{PageMetadata, PageOpenId};
use vmux_flex::Visibility;

use super::super::tests::test_settings;
use super::{TerminalOpeningPlugin, spawn_layout_requested_content};
use crate::Terminal;
use crate::launch::TerminalLaunch;
use vmux_test::TestTempDir;

struct PageOpenFixture;

#[cfg(test)]
impl PageOpenFixture {
    fn app(spaces: Option<SpaceWorkspaces>) -> App {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<TerminalLayoutSpawnRequest>()
            .add_plugins(TerminalOpeningPlugin);
        app.world_mut().spawn(test_settings());
        if let Some(spaces) = spaces {
            app.world_mut().spawn(spaces);
        }
        Self::active_space(&mut app);
        app
    }

    fn space_with_dir(dir: &TestTempDir) -> SpaceWorkspaces {
        let mut spaces = SpaceWorkspaces::default();
        spaces.spaces.insert(
            BOOTSTRAP_SPACE_ID.to_string(),
            SpaceOverrides {
                startup_url: None,
                startup_dir: Some(dir.path().to_string_lossy().into()),
                ..Default::default()
            },
        );
        spaces
    }

    fn active_space(app: &mut App) {
        app.world_mut().spawn((
            vmux_contract::layout::space::Space,
            vmux_contract::layout::space::SpaceId(BOOTSTRAP_SPACE_ID.into()),
            Name::new("earth"),
            vmux_contract::layout::space::SpaceProfile {
                name: "Personal".into(),
            },
            vmux_contract::layout::space::CurrentSpace,
        ));
    }

    fn spawn(app: &mut App, stack: Entity, url: &str) -> Entity {
        let id = PageOpenId::new();
        app.world_mut()
            .entity_mut(stack)
            .insert(vmux_contract::PageNavigation(id));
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
    let mut app = PageOpenFixture::app(None);

    let stack = app.world_mut().spawn(StackBundle::default()).id();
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
    let mut app = PageOpenFixture::app(None);

    let previous_metadata = PageMetadata {
        url: "vmux://projects/".into(),
        title: "Projects".into(),
        ..Default::default()
    };
    let stack = app.world_mut().spawn(StackBundle::default()).id();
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
            .get::<vmux_contract::layout::surface::SurfaceHandoff>(terminal)
            .is_some()
    );
    assert_eq!(
        app.world().get::<Visibility>(terminal),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn open_terminal_page_uses_per_space_startup_dir() {
    let dir = TestTempDir::new("vmux-term-space-dir").unwrap();
    let mut app = PageOpenFixture::app(Some(PageOpenFixture::space_with_dir(&dir)));

    let stack = app.world_mut().spawn(StackBundle::default()).id();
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
    let mut app = PageOpenFixture::app(None);

    let stack = app.world_mut().spawn(StackBundle::default()).id();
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
    let space_dir = TestTempDir::new("vmux-term-space-dir").unwrap();
    let tab_dir = TestTempDir::new("vmux-term-tab-dir").unwrap();
    let mut app = PageOpenFixture::app(Some(PageOpenFixture::space_with_dir(&space_dir)));

    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "t".into(),
            startup_dir: Some(tab_dir.path().to_string_lossy().into()),
        })
        .id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(tab)))
        .id();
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
    let fallback_dir = TestTempDir::new("vmux-term-fallback-dir").unwrap();
    let mut app = PageOpenFixture::app(Some(PageOpenFixture::space_with_dir(&fallback_dir)));

    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "t".into(),
            startup_dir: Some("/no/such/vmux-tab-workspace".into()),
        })
        .id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(tab)))
        .id();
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
    let fallback_dir = TestTempDir::new("vmux-term-layout-dir").unwrap();
    let spaces = PageOpenFixture::space_with_dir(&fallback_dir);

    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<TerminalLayoutSpawnRequest>()
        .add_systems(Update, spawn_layout_requested_content);
    app.world_mut().spawn((test_settings(), spaces));
    PageOpenFixture::active_space(&mut app);

    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "t".into(),
            startup_dir: Some("/no/such/vmux-tab-workspace".into()),
        })
        .id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(tab)))
        .id();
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
    let mut app = PageOpenFixture::app(None);
    app.world_mut().spawn(vmux_transport::ServicePersistent);

    let saved_pid = vmux_api::protocol::ProcessId::new();
    let stack = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            vmux_contract::store::PageRestore,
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
