use bevy_app::App;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_contract::{OpenPolicy, OpenRequest};
use vmux_ecs::page::{HostsPage, PagePlugin};
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{PageMetadata, UiIpcPlugin};
use vmux_manifest::command::{
    Binding, CommandDefinition, CommandInvocation, CommandRuntimePlugin, KeyCombo, KeyContext,
    Keymap, Shortcut, Source, When,
};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_vault::{
    AuthorizationUrlRequested, Destination, DestinationSelectRequest, RefreshRequest, SyncRequest,
    VaultPlugin,
};

use crate::plugin::Feature as AppFeature;

use super::VaultPagePlugin;

#[derive(Resource, Default)]
struct RecordedVaultRequests {
    refreshes: usize,
    syncs: usize,
    destinations: Vec<Destination>,
}

fn record_requests(
    mut refreshes: MessageReader<RefreshRequest>,
    mut syncs: MessageReader<SyncRequest>,
    mut destinations: MessageReader<DestinationSelectRequest>,
    mut recorded: ResMut<RecordedVaultRequests>,
) {
    recorded.refreshes += refreshes.read().count();
    recorded.syncs += syncs.read().count();
    for request in destinations.read() {
        recorded.destinations.push(request.destination);
    }
}

fn vault_command_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        TimePlugin,
        UiIpcPlugin,
        PagePlugin,
        vmux_manifest::RegistryPlugin,
        CommandRuntimePlugin,
        ManifestPlugin::new(AppFeature::MANIFEST),
        VaultPlugin,
        VaultPagePlugin,
    ))
    .init_resource::<RecordedVaultRequests>()
    .add_systems(bevy_app::PostUpdate, record_requests);
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn build_keymap(app: &mut App) -> Keymap {
    let definitions = app
        .world_mut()
        .query::<&CommandDefinition>()
        .iter(app.world())
        .cloned()
        .collect::<Vec<_>>();
    Keymap::from(&definitions)
}

#[test]
fn vault_manifest_registers_scoped_shortcuts_with_cross_scope_isolation() {
    let mut app = vault_command_app();
    app.world_mut().spawn(CommandDefinition {
        id: "git_refresh_sample".into(),
        label: "Refresh Repository".into(),
        group: "Git".into(),
        shortcuts: vec![vmux_manifest::command::CommandShortcut {
            chord: false,
            key: "r".into(),
            when: Some("page == git".into()),
            repeatable: false,
        }],
        ..Default::default()
    });
    app.world_mut().spawn(CommandDefinition {
        id: "git_stash_sample".into(),
        label: "Stash Changes".into(),
        group: "Git".into(),
        shortcuts: vec![vmux_manifest::command::CommandShortcut {
            chord: false,
            key: "s".into(),
            when: Some("page == git".into()),
            repeatable: false,
        }],
        ..Default::default()
    });
    let mut keymap = build_keymap(&mut app);

    assert!(
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap).is_empty(),
        "page == vault and page == git sharing r/s must not report conflicts: {:?}",
        Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap)
    );

    let vault_context: KeyContext = ["page == vault"].into_iter().map(str::to_string).collect();
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vault_context)),
            &("r").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("vault_refresh".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vault_context)),
            &("s").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("vault_sync".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vault_context)),
            &("k").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("vault_generate_recovery_key".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vault_context)),
            &("1").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("vault_destination_create".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &vault_context)),
            &("2").parse::<KeyCombo>().ok().unwrap()
        ))
        .0,
        Some("vault_destination_existing".to_string())
    );
    assert_eq!(
        vmux_manifest::command::ScopedCommand::from((
            &vmux_manifest::command::KeymapView::from((&keymap, &KeyContext::default())),
            &("r").parse::<KeyCombo>().ok().unwrap(),
        ))
        .0,
        None
    );

    keymap.extend([(
        Source::User,
        Binding {
            shortcut: Shortcut::Direct(("r").parse::<KeyCombo>().ok().unwrap()),
            command: "vault_sync".to_string(),
            when: When::try_from("page == vault").ok(),
            repeatable: false,
        },
    )]);
    assert!(
        !Vec::<vmux_manifest::command::KeymapConflict>::from(&keymap).is_empty(),
        "same-scope duplicate in page == vault must report a conflict"
    );
}

#[test]
fn vault_commands_dispatch_canonical_requests_for_subscribed_page() {
    let mut app = vault_command_app();
    let page = app
        .world_mut()
        .spawn((
            HostsPage,
            PageMetadata {
                url: "vmux://vault/".to_string(),
                ..Default::default()
            },
        ))
        .id();
    app.update();
    assert!(app.world().get::<vmux_vault::Session>(page).is_some());

    app.world_mut()
        .write_message(CommandInvocation::from((page, "vault_refresh")));
    app.world_mut().write_message(CommandInvocation::from((
        page,
        "vault_destination_existing",
    )));
    app.world_mut()
        .write_message(CommandInvocation::from((page, "vault_destination_create")));
    app.update();
    app.update();
    app.update();

    let recorded = app.world().resource::<RecordedVaultRequests>();
    assert_eq!(recorded.refreshes, 1);
    assert_eq!(recorded.syncs, 0);
    assert_eq!(
        recorded.destinations,
        vec![Destination::Existing, Destination::Create]
    );
}

#[test]
fn authorization_url_bridges_to_open_request() {
    let mut app = vault_command_app();
    let target = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(AuthorizationUrlRequested {
        target,
        url: "https://github.com/login/device".to_string(),
    });
    app.update();

    let requests: Vec<OpenRequest> = app
        .world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .drain()
        .collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].url.as_deref(),
        Some("https://github.com/login/device")
    );
    assert_eq!(requests[0].policy, OpenPolicy::ReplaceStartup);
}
