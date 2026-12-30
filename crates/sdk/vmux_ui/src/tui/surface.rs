use std::collections::HashMap;
use std::task::Waker;

use crate::page::{PageComponentCatalog, PageMount, PageRegistration};
use crate::surface::Renderer;
use bevy_app::{App, Plugin, PreUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use dioxus_core::ElementId;
use vmux_api::RoutePattern;
use vmux_ecs::{
    JobWake, KeyboardOwner, PageMetadata, UiEmitEvent, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcPlugin, UiIpcSet, UiPageReady, UiReceiveRaw, UiWireFormat,
};
use vmux_flex::Display;

use crate::tui::dom::input::{
    DomInputPlugin, DomKeyInput, DomMouseInput, DomPasteInput, DomWheelInput,
};
use crate::tui::dom::{TuiDom, TuiDomMut, TuiPageComponent};
use crate::tui::elements::{NodeKind, ScrollWheelEvent};
use crate::tui::grid::{HitTest, TuiHitMap};
use crate::tui::input::{TuiMouseKind, TuiTerminalInput};
use crate::tui::terminal_plugin::{TuiInputSet, TuiSession};
use crate::tui::theme::TuiPalette;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuiPageRegistration {
    pub url: &'static str,
    pub owns_subtree: bool,
}

#[derive(Component)]
#[component(on_add = on_add_registration::<F>)]
pub struct TuiPageRegistrationMount<F: Into<TuiPageComponent> + Copy + Send + Sync + 'static>(F);

impl TuiPageRegistration {
    pub fn page(url: &'static str, component: TuiPageComponent) -> impl Bundle {
        (
            Self {
                url,
                owns_subtree: false,
            },
            TuiPageRegistrationMount(component),
        )
    }

    pub fn subtree(url: &'static str, component: TuiPageComponent) -> impl Bundle {
        (
            Self {
                url,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(component),
        )
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiPage {
    pub mounted: bool,
}

#[derive(Component)]
#[component(on_add = on_add_page::<F>)]
pub struct TuiPageMount<F: Into<TuiPageComponent> + Copy + Send + Sync + 'static>(F);

impl TuiPage {
    pub fn new(component: TuiPageComponent) -> (Self, TuiPageMount<TuiPageComponent>) {
        (Self { mounted: false }, TuiPageMount(component))
    }
}

fn on_add_registration<F: Into<TuiPageComponent> + Copy + Send + Sync + 'static>(
    mut world: DeferredWorld,
    context: HookContext,
) {
    let Some(component) = world
        .get::<TuiPageRegistrationMount<F>>(context.entity)
        .map(|mount| mount.0.into())
    else {
        return;
    };
    let entity = context.entity;
    world
        .commands()
        .queue(RegisterTuiPageRegistration { entity, component });
    world
        .commands()
        .entity(entity)
        .try_remove::<TuiPageRegistrationMount<F>>();
}

fn on_add_page<F: Into<TuiPageComponent> + Copy + Send + Sync + 'static>(
    mut world: DeferredWorld,
    context: HookContext,
) {
    let Some(component) = world
        .get::<TuiPageMount<F>>(context.entity)
        .map(|mount| mount.0.into())
    else {
        return;
    };
    let entity = context.entity;
    world
        .commands()
        .queue(RegisterTuiPageMount { entity, component });
    world
        .commands()
        .entity(entity)
        .try_remove::<TuiPageMount<F>>();
}

struct RegisterTuiPageRegistration {
    entity: Entity,
    component: TuiPageComponent,
}

impl Command for RegisterTuiPageRegistration {
    type Out = ();

    fn apply(self, world: &mut World) {
        if !world.contains_non_send::<TuiDomStore>() {
            world.init_non_send::<TuiDomStore>();
        }
        world
            .non_send_mut::<TuiDomStore>()
            .registrations
            .insert(self.entity, self.component);
    }
}

struct RegisterTuiPageMount {
    entity: Entity,
    component: TuiPageComponent,
}

impl Command for RegisterTuiPageMount {
    type Out = ();

    fn apply(self, world: &mut World) {
        if !world.contains_non_send::<TuiDomStore>() {
            world.init_non_send::<TuiDomStore>();
        }
        world
            .non_send_mut::<TuiDomStore>()
            .pending_mounts
            .insert(self.entity, self.component);
    }
}

#[derive(Default)]
pub struct TuiDomStore {
    pub(crate) pages: HashMap<Entity, TuiDom>,
    registrations: HashMap<Entity, TuiPageComponent>,
    pending_mounts: HashMap<Entity, TuiPageComponent>,
}

impl TuiDomStore {
    pub fn registration(&self, entity: Entity) -> Option<TuiPageComponent> {
        self.registrations.get(&entity).copied()
    }
}

pub struct TuiSurfacePlugin;

impl Plugin for TuiSurfacePlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<TuiDomStore>()
            .init_non_send::<PageComponentCatalog>()
            .add_plugins(DomInputPlugin)
            .add_observer(deliver_host_emit)
            .add_observer(cleanup_discarded_page)
            .add_observer(cleanup_discarded_registration)
            .add_observer(cleanup_discarded_page_mount)
            .add_systems(
                PreUpdate,
                (resolve_pages, ApplyDeferred, mount_pages)
                    .chain()
                    .before(TuiInputSet::Route),
            )
            .add_systems(PreUpdate, route_input.in_set(TuiInputSet::Route))
            .add_systems(Update, flush_outbound.in_set(UiIpcSet::Sync));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<UiIpcPlugin>(),
            "TuiSurfacePlugin requires UiIpcPlugin"
        );
    }
}

fn resolve_pages(
    mut explicit_mounts: Query<(Entity, &mut PageMount), Without<TuiPage>>,
    surfaces: Query<(Entity, &PageMetadata), (Without<TuiPage>, Without<PageMount>)>,
    registrations: Query<&PageRegistration>,
    mut catalog: NonSendMut<PageComponentCatalog>,
    mut store: NonSendMut<TuiDomStore>,
    mut commands: Commands,
) {
    for (entity, mut mount) in &mut explicit_mounts {
        if mount.mounted || mount.renderer != Renderer::Tui {
            continue;
        }
        let Some(component) = catalog.mounted.remove(&entity) else {
            continue;
        };
        mount.mounted = true;
        store.pending_mounts.insert(entity, component);
        commands.entity(entity).insert(TuiPage { mounted: false });
    }
    if surfaces.is_empty() {
        return;
    }
    let registered: Vec<PageRegistration> = registrations.iter().copied().collect();
    if registered.is_empty() {
        return;
    }
    for (entity, metadata) in &surfaces {
        if let Some(registration) = registered.iter().find(|registration| {
            RoutePattern::new(registration.url, registration.owns_subtree).matches(&metadata.url)
        }) && let Some(&component) = catalog.registered.get(registration.slot)
        {
            store.pending_mounts.insert(entity, component);
            commands.entity(entity).insert(TuiPage { mounted: false });
        }
    }
}

fn cleanup_discarded_page_mount(
    trigger: On<Discard<PageMount>>,
    mut catalog: NonSendMut<PageComponentCatalog>,
) {
    catalog.mounted.remove(&trigger.event_target());
}

fn mount_pages(
    mut pages: Query<(Entity, &mut TuiPage, Option<&UiIpcNavigationRevision>), Changed<TuiPage>>,
    palettes: Query<&TuiPalette>,
    mut store: NonSendMut<TuiDomStore>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake
        .as_deref()
        .map(|wake| wake.0.clone())
        .unwrap_or_else(|| Waker::noop().clone());
    let active_palette = palettes.iter().next().copied().unwrap_or_default();
    for (entity, mut page, revision) in &mut pages {
        if page.mounted {
            continue;
        }
        let Some(component) = store.pending_mounts.remove(&entity) else {
            continue;
        };
        let mut dom = TuiDom::mount_with_palette(
            component,
            revision.map_or(1, |value| value.0),
            active_palette,
        );
        TuiDomMut(&mut dom).rebuild(&waker);
        store.pages.insert(entity, dom);
        page.mounted = true;
        commands.trigger(UiPageReady { page: entity });
    }
}

fn cleanup_discarded_page(trigger: On<Discard<TuiPage>>, mut store: NonSendMut<TuiDomStore>) {
    let entity = trigger.event_target();
    store.pages.remove(&entity);
    store.pending_mounts.remove(&entity);
}

fn cleanup_discarded_registration(
    trigger: On<Discard<TuiPageRegistration>>,
    mut store: NonSendMut<TuiDomStore>,
) {
    store.registrations.remove(&trigger.event_target());
}

fn deliver_host_emit(
    trigger: On<UiEmitEvent>,
    mut store: NonSendMut<TuiDomStore>,
    authority: Query<(&UiIpcGeneration, &UiIpcNavigationRevision, &UiIpcEpoch)>,
    wake: Option<Res<JobWake>>,
) {
    let event = trigger.event();
    let Some(dom) = store.pages.get_mut(&event.target) else {
        return;
    };
    let Ok((generation, revision, epoch)) = authority.get(event.target) else {
        return;
    };
    if !(event.generation == generation.0
        && event.navigation_revision == revision.0
        && event.ipc_epoch == epoch.0
        && generation.0 != 0
        && revision.0 != 0
        && epoch.0 != 0)
    {
        return;
    }
    dom.host().set_navigation_revision(revision.0);
    if dom.deliver_host_bytes(event.id, event.payload.as_ref()) {
        event.receipt.mark_delivered();
        TuiDomMut(dom).tree_mut().mark_dirty();
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}

fn route_input(
    mut inputs: MessageReader<TuiTerminalInput>,
    focused_pages: Query<Entity, (With<TuiPage>, With<KeyboardOwner>)>,
    all_pages: Query<Entity, With<TuiPage>>,
    hits: Query<&TuiHitMap, With<TuiSession>>,
    mut store: NonSendMut<TuiDomStore>,
    mut commands: Commands,
) {
    let Some(page) = focused_pages
        .iter()
        .next()
        .or_else(|| all_pages.iter().next())
    else {
        return;
    };
    let Some(dom) = store.pages.get_mut(&page) else {
        return;
    };
    let hit_map = hits.iter().next();
    for event in inputs.read() {
        match event {
            TuiTerminalInput::Key(key) => commands.trigger(DomKeyInput { page, key: *key }),
            TuiTerminalInput::Paste(text) => commands.trigger(DomPasteInput {
                page,
                pasted: text.clone(),
            }),
            TuiTerminalInput::Mouse(mouse) => {
                let Some(hit_map) = hit_map.filter(|_| !mouse.modifiers.shift) else {
                    continue;
                };
                let mut best: Option<(i32, ElementId)> = None;
                let mut stack = vec![(ElementId(0), 0i32)];
                while let Some((id, base_z)) = stack.pop() {
                    let Some(node) = dom
                        .tree()
                        .node(id)
                        .filter(|n| !n.placeholder && n.spec.style.display != Display::None)
                    else {
                        continue;
                    };
                    let z = base_z.saturating_add(node.spec.style.z_index);
                    if matches!(node.spec.kind, NodeKind::Modal { .. })
                        && best.is_none_or(|(best_z, _)| z >= best_z)
                    {
                        best = Some((z, id));
                    }
                    let mut ordered: Vec<(i32, ElementId)> = node
                        .children
                        .iter()
                        .filter_map(|&c| Some((dom.tree().node(c)?.spec.style.z_index, c)))
                        .collect();
                    ordered.sort_by_key(|&(child_z, _)| child_z);
                    stack.extend(ordered.into_iter().rev().map(|(_, c)| (c, z)));
                }
                let modal = best.map(|(_, id)| id);
                let scroll_delta = match mouse.kind {
                    TuiMouseKind::ScrollUp => Some(-3),
                    TuiMouseKind::ScrollDown => Some(3),
                    _ => None,
                };
                let Some(hit) = (HitTest {
                    col: mouse.col,
                    row: mouse.row,
                    scrollable_only: scroll_delta.is_some(),
                })
                .find(&hit_map.regions)
                .filter(|h| {
                    modal.is_none_or(|m| h.element == m || dom.tree().is_descendant(h.element, m))
                }) else {
                    continue;
                };
                if let Some(delta_y) = scroll_delta {
                    commands.trigger(DomWheelInput {
                        page,
                        target: hit.element,
                        modal,
                        wheel: ScrollWheelEvent {
                            delta_y,
                            col: mouse.col,
                            row: mouse.row,
                        },
                    });
                } else {
                    commands.trigger(DomMouseInput {
                        page,
                        target: hit.element,
                        modal,
                        mouse: *mouse,
                    });
                }
            }
            TuiTerminalInput::Resize { .. } => TuiDomMut(dom).tree_mut().mark_dirty(),
            TuiTerminalInput::FocusGained
            | TuiTerminalInput::FocusLost
            | TuiTerminalInput::Interrupt => {}
        }
    }
}

fn flush_outbound(
    pages: Query<
        (
            Entity,
            &PageMetadata,
            &UiIpcGeneration,
            &UiIpcNavigationRevision,
            &UiIpcEpoch,
        ),
        With<TuiPage>,
    >,
    store: NonSend<TuiDomStore>,
    mut raw_events: MessageWriter<UiReceiveRaw>,
) {
    for (entity, metadata, generation, revision, epoch) in &pages {
        let Some(dom) = store.pages.get(&entity) else {
            continue;
        };
        for (id, payload) in dom.drain_outbound() {
            raw_events.write(UiReceiveRaw {
                page: entity,
                id,
                payload,
                format: UiWireFormat::Binary,
                page_url: metadata.url.clone(),
                generation: generation.0,
                navigation_revision: revision.0,
                ipc_epoch: epoch.0,
            });
        }
    }
}
