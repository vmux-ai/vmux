use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_cef::prelude::*;
use vmux_contract::command_bar::PendingCommandBarReveal;
use vmux_contract::layout::PendingWebviewReveal;
use vmux_contract::layout::surface::Browser;
use vmux_ecs::page::PageReady;
use vmux_ecs::{DomainSet, PageOpenSet, PipelinePlugin, UiIpcSet};

use crate::BrowserSystemSet;

pub struct BrowserSchedulePlugin;

impl Plugin for BrowserSchedulePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .configure_sets(
                Update,
                BrowserSystemSet::SyncCefBackend.before(WebviewSet::CreateAndResize),
            )
            .add_systems(
                Update,
                sync_cef_backend
                    .in_set(BrowserSystemSet::SyncCefBackend)
                    .after(PageOpenSet::Fallback)
                    .after(BrowserSystemSet::SpawnPopupStacks),
            )
            .configure_sets(
                Update,
                UiEventSystems::Flush
                    .before(DomainSet::Command)
                    .before(PageOpenSet::ResolveTarget),
            )
            .configure_sets(
                Update,
                WebviewSet::CreateAndResize.after(DomainSet::Reconcile),
            )
            .configure_sets(
                Update,
                UiIpcSet::Dispatch
                    .before(DomainSet::Command)
                    .before(PageOpenSet::ResolveTarget),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn sync_cef_backend(
    browser_entities: Populated<Entity, With<Browser>>,
    webviews: Query<
        (Entity, Has<WebviewNativeOverlay>, Has<WebviewWindowed>),
        (With<Browser>, With<WebviewSource>),
    >,
    child_of: Query<&ChildOf>,
    host_windows: Query<&HostWindow>,
    mut browsers: NonSendMut<Browsers>,
    mut commands: Commands,
) {
    let mut moved = Vec::new();
    for entity in &browser_entities {
        let mut current = entity;
        let mut inherited = None;
        while let Ok(parent) = child_of.get(current).map(Relationship::get) {
            if let Ok(host) = host_windows.get(parent) {
                inherited = Some(*host);
                break;
            }
            current = parent;
        }
        let Some(inherited) = inherited else {
            continue;
        };
        if host_windows.get(entity).ok() != Some(&inherited) {
            commands.entity(entity).insert(inherited);
            moved.push(entity);
        }
    }

    let mut recreate = Vec::new();
    for (entity, native_overlay, _) in &webviews {
        let stale_backend = browsers
            .is_windowed(&entity)
            .is_some_and(|windowed| !windowed);
        let stale_overlay = browsers.has_browser(entity) && native_overlay;
        if stale_backend || stale_overlay || moved.contains(&entity) {
            recreate.push(entity);
        }
    }
    for entity in &recreate {
        browsers.close(entity);
    }
    for (entity, native_overlay, windowed) in &webviews {
        let needs_recreate = recreate.contains(&entity);
        let settled = windowed && !native_overlay && !needs_recreate;
        if settled {
            continue;
        }
        let mut entity = commands.entity(entity);
        entity
            .insert(WebviewWindowed)
            .remove::<WebviewNativeOverlay>();
        if needs_recreate {
            entity
                .remove::<PageReady>()
                .remove::<PendingWebviewReveal>()
                .remove::<PendingCommandBarReveal>();
        }
    }
}
