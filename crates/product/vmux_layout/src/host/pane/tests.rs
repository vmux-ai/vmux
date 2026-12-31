use super::open::BesideOpenPlugin;
use super::*;
use crate::LauncherDismissRequest;
use crate::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use crate::stack::{Stack, StackBundle};
use bevy_ecs::message::Messages;
use bevy_math::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{PageManifest, PagePlacement, PageReuse, PageSplitAxis, PageSplitPreference};
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget};
use vmux_flex::prelude::*;

mod beside_anchor;
mod beside_batch;
mod beside_reuse;
mod directional;
mod zoom;

fn register_placement_pages(app: &mut App) {
    for manifest in [
        PageManifest {
            route: "vmux://sessions/",
            url: "vmux://sessions/",
            asset_host: "sessions",
            owns_subtree: true,
            title: "Sessions",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: false,
            startup: false,
            reports_title: true,
            placement: PagePlacement {
                group: "assistant",
                auxiliary: true,
                reuse: PageReuse::Route,
                ..PagePlacement::DEFAULT
            },
        },
        PageManifest {
            route: "vmux://terminal/",
            url: "vmux://terminal/",
            asset_host: "terminal",
            owns_subtree: true,
            title: "Terminal",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: false,
            startup: false,
            reports_title: false,
            placement: PagePlacement {
                group: "terminal",
                refresh: true,
                split: Some(PageSplitPreference {
                    anchor_group: "browser",
                    allowed_groups: &["assistant", "browser"],
                    axis: PageSplitAxis::Column,
                }),
                ..PagePlacement::DEFAULT
            },
        },
        PageManifest {
            route: "file://",
            url: "vmux://files/",
            asset_host: "files",
            owns_subtree: false,
            title: "Files",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: false,
            startup: false,
            reports_title: false,
            placement: PagePlacement {
                group: "files",
                refresh: true,
                reuse: PageReuse::Fragmentless,
                ..PagePlacement::DEFAULT
            },
        },
    ] {
        app.world_mut().spawn(manifest);
    }
}

fn test_settings() -> LayoutSettings {
    LayoutSettings {
        radius: 0.0,
        window: WindowSettings { padding: 0.0 },
        pane: PaneSettings {
            gap: 0.0,
            ..Default::default()
        },
        side_sheet: SideSheetSettings::default(),
        focus_ring: FocusRingSettings::default(),
    }
}

fn place_pane_with_url(app: &mut App, parent: Entity, seq: u64, size: Vec2, url: &str) -> Entity {
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            SpawnSeq(seq),
            Node::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(parent),
            ComputedNode::from_origin(size),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(pane),
        ))
        .id();
    app.world_mut().entity_mut(stack).insert(PageMetadata {
        url: url.to_string(),
        ..Default::default()
    });
    pane
}

fn stack_in_pane(app: &App, pane: Entity) -> Entity {
    let stacks: Vec<Entity> = app
        .world()
        .get::<Children>(pane)
        .map(|c| {
            c.iter()
                .filter(|&e| app.world().get::<Stack>(e).is_some())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(stacks.len(), 1, "expected one stack in pane");
    stacks[0]
}

fn page_open_requests(app: &App) -> Vec<PageOpenRequest> {
    let messages = app.world().resource::<Messages<PageOpenRequest>>();
    let mut cursor = messages.get_cursor();
    cursor.read(messages).cloned().collect()
}

fn materialize_page_metadata(app: &mut App) {
    for request in page_open_requests(app) {
        if let PageOpenTarget::Stack(stack) = request.target {
            app.world_mut().entity_mut(stack).insert(PageMetadata {
                url: request.url,
                ..Default::default()
            });
        }
    }
}

fn open_beside_app() -> App {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<OpenBesideRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<LauncherDismissRequest>()
        .add_plugins(BesideOpenPlugin);
    app.world_mut().spawn(SpawnCounter::default());
    register_placement_pages(&mut app);
    app
}
