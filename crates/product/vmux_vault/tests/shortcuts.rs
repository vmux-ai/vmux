#![cfg(feature = "host")]

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::page::PagePlugin;
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{UiEvent, UiPageReady};
use vmux_manifest::command::{
    Binding, CommandDefinition, CommandInvocation, CommandRuntimePlugin, KeyCombo, KeyContext,
    Keymap, Shortcut, Source, When,
};
use vmux_vault::VaultPlugin;
use vmux_vault::state::{
    VaultDestination, VaultDestinationSelectRequest, VaultRefreshRequest, VaultSyncRequest,
};

#[derive(Resource, Default)]
struct RecordedVaultRequests {
    refreshes: usize,
    syncs: usize,
    destinations: Vec<VaultDestination>,
}

fn record_refresh(
    _trigger: On<UiEvent<VaultRefreshRequest>>,
    mut recorded: ResMut<RecordedVaultRequests>,
) {
    recorded.refreshes += 1;
}

fn record_sync(
    _trigger: On<UiEvent<VaultSyncRequest>>,
    mut recorded: ResMut<RecordedVaultRequests>,
) {
    recorded.syncs += 1;
}

fn record_destination(
    trigger: On<UiEvent<VaultDestinationSelectRequest>>,
    mut recorded: ResMut<RecordedVaultRequests>,
) {
    recorded
        .destinations
        .push(trigger.event().payload.destination);
}

fn vault_command_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        vmux_manifest::RegistryPlugin,
        CommandRuntimePlugin,
        VaultPlugin,
    ))
    .init_resource::<RecordedVaultRequests>()
    .add_observer(record_refresh)
    .add_observer(record_sync)
    .add_observer(record_destination);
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
    Keymap::defaults_with(&definitions)
}

#[test]
fn vault_manifest_registers_scoped_shortcuts_with_cross_scope_isolation() {
    let mut app = vault_command_app();
    app.world_mut().spawn(
        CommandDefinition::new("git_refresh_sample", "Refresh Repository", "Git")
            .direct_when("r", Some("page == git")),
    );
    app.world_mut().spawn(
        CommandDefinition::new("git_stash_sample", "Stash Changes", "Git")
            .direct_when("s", Some("page == git")),
    );
    let mut keymap = build_keymap(&mut app);

    assert!(
        keymap.conflicts().is_empty(),
        "page == vault and page == git sharing r/s must not report conflicts: {:?}",
        keymap.conflicts()
    );

    let vault_context: KeyContext = ["page == vault"].into_iter().map(str::to_string).collect();
    assert_eq!(
        keymap
            .in_context(&vault_context)
            .scoped(&KeyCombo::parse("r").unwrap()),
        Some("vault_refresh".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&vault_context)
            .scoped(&KeyCombo::parse("s").unwrap()),
        Some("vault_sync".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&vault_context)
            .scoped(&KeyCombo::parse("k").unwrap()),
        Some("vault_generate_recovery_key".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&vault_context)
            .scoped(&KeyCombo::parse("1").unwrap()),
        Some("vault_destination_create".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&vault_context)
            .scoped(&KeyCombo::parse("2").unwrap()),
        Some("vault_destination_existing".to_string())
    );
    assert_eq!(
        keymap
            .in_context(&KeyContext::default())
            .scoped(&KeyCombo::parse("r").unwrap()),
        None
    );

    keymap.extend(
        Source::User,
        [Binding {
            shortcut: Shortcut::Direct(KeyCombo::parse("r").unwrap()),
            command: "vault_sync".to_string(),
            when: When::parse("page == vault"),
            repeatable: false,
        }],
    );
    assert!(
        !keymap.conflicts().is_empty(),
        "same-scope duplicate in page == vault must report a conflict"
    );
}

#[test]
fn vault_commands_dispatch_canonical_ui_events_for_subscribed_page() {
    let mut app = vault_command_app();
    let page = app
        .world_mut()
        .spawn(vmux_ecs::PageMetadata {
            url: "vmux://vault/".to_string(),
            ..Default::default()
        })
        .id();
    app.world_mut().trigger(UiPageReady { page });
    app.update();

    app.world_mut()
        .write_message(CommandInvocation::new(page, "vault_refresh"));
    app.world_mut()
        .write_message(CommandInvocation::new(page, "vault_destination_existing"));
    app.world_mut()
        .write_message(CommandInvocation::new(page, "vault_destination_create"));
    app.update();

    let recorded = app.world().resource::<RecordedVaultRequests>();
    assert_eq!(recorded.refreshes, 1);
    assert_eq!(recorded.syncs, 0);
    assert_eq!(
        recorded.destinations,
        vec![VaultDestination::Existing, VaultDestination::Create]
    );
}
