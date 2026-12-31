use std::collections::HashMap;
use std::future::Future;
use std::iter;
use std::mem;
use std::pin::pin;
use std::task::{Context, Waker};

use crate::page::{PageComponentCatalog, PageMount, PageRegistration};
use crate::surface::Renderer;
use bevy_app::{App, Plugin, PreUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use dioxus_core::ElementId;
use vmux_api::{RouteMatch, RoutePattern};
use vmux_ecs::{
    JobWake, KeyboardOwner, PageMetadata, UiEmitEvent, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcPlugin, UiIpcSet, UiPageReady, UiReceiveRaw, UiWireFormat,
};
use vmux_flex::Display;

use crate::tui::dom::input::{
    DomInputPlugin, DomKeyInput, DomMouseInput, DomPasteInput, DomWheelInput,
};
use crate::tui::dom::{TuiDom, TuiDomTree, TuiPageComponent};
use crate::tui::elements::{NodeKind, ScrollWheelEvent};
use crate::tui::grid::{HitRegion, HitTest, TuiHitMap};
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
pub struct TuiPageRegistrationMount<F: Into<TuiPageComponent> + Copy + Send + Sync + 'static>(
    pub F,
);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiPage {
    pub mounted: bool,
}

#[derive(Component)]
#[component(on_add = on_add_page::<F>)]
pub struct TuiPageMount<F: Into<TuiPageComponent> + Copy + Send + Sync + 'static>(pub F);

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
    pub registrations: HashMap<Entity, TuiPageComponent>,
    pending_mounts: HashMap<Entity, TuiPageComponent>,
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
            bool::from(RouteMatch(
                RoutePattern::from((registration.url, registration.owns_subtree)),
                &metadata.url,
            ))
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
        let mut dom = TuiDom::from((
            component,
            revision.map_or(1, |value| value.0),
            active_palette,
        ));
        let palette = dom.tree.palette;
        dom.tree = TuiDomTree::from(palette);
        dom.dom.rebuild(&mut dom.tree);
        dom.snapshots.0.borrow_mut().values.clear();
        dom.rebuilt = true;
        let mut context = Context::from_waker(&waker);
        if pin!(dom.dom.wait_for_work()).poll(&mut context).is_ready() {
            waker.wake_by_ref();
        }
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
    dom.host.state.borrow_mut().navigation_revision = revision.0;
    let mut listeners = {
        let mut state = dom.host.state.borrow_mut();
        let Some(entries) = state.listeners.get_mut(event.id) else {
            return;
        };
        mem::take(entries)
    };
    let mut delivered = false;
    let mut retained = Vec::with_capacity(listeners.len());
    for mut listener in listeners.drain(..) {
        delivered = true;
        if listener(event.payload.as_ref()) {
            retained.push(listener);
        }
    }
    if !retained.is_empty() {
        let mut state = dom.host.state.borrow_mut();
        let slot = state.listeners.entry(event.id.to_string()).or_default();
        retained.append(slot);
        *slot = retained;
    }
    if delivered {
        event.receipt.mark_delivered();
        dom.tree.dirty = true;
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
    let Some((page, dom)) = focused_pages
        .iter()
        .next()
        .or_else(|| all_pages.iter().next())
        .and_then(|p| store.pages.get_mut(&p).map(|d| (p, d)))
    else {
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
                let nodes = &dom.tree.nodes;
                let (mut best, mut stack) = (None::<(i32, ElementId)>, vec![(ElementId(0), 0i32)]);
                while let Some((id, base_z)) = stack.pop() {
                    let Some(n) = nodes
                        .get(&id)
                        .filter(|n| !n.placeholder && n.spec.style.display != Display::None)
                    else {
                        continue;
                    };
                    let z = base_z.saturating_add(n.spec.style.z_index);
                    if matches!(n.spec.kind, NodeKind::Modal { .. })
                        && best.is_none_or(|(bz, _)| z >= bz)
                    {
                        best = Some((z, id));
                    }
                    let mut kids: Vec<_> = n
                        .children
                        .iter()
                        .filter_map(|&c| Some((nodes.get(&c)?.spec.style.z_index, c)))
                        .collect();
                    kids.sort_by_key(|&(cz, _)| cz);
                    stack.extend(kids.into_iter().rev().map(|(_, c)| (c, z)));
                }
                let modal = best.map(|(_, id)| id);
                let delta_y = match mouse.kind {
                    TuiMouseKind::ScrollUp => Some(-3),
                    TuiMouseKind::ScrollDown => Some(3),
                    _ => None,
                };
                let (col, row) = (mouse.col, mouse.row);
                let test = HitTest {
                    col,
                    row,
                    scrollable_only: delta_y.is_some(),
                };
                let Ok(hit) = HitRegion::try_from((test, hit_map.regions.as_slice())) else {
                    continue;
                };
                let target = hit.element;
                if let Some(m) = modal
                    && !iter::successors(Some(target), |c| nodes.get(c).and_then(|n| n.parent))
                        .any(|c| c == m)
                {
                    continue;
                }
                match delta_y {
                    Some(delta_y) => {
                        let wheel = ScrollWheelEvent { delta_y, col, row };
                        commands.trigger(DomWheelInput {
                            page,
                            target,
                            modal,
                            wheel,
                        });
                    }
                    None => commands.trigger(DomMouseInput {
                        page,
                        target,
                        modal,
                        mouse: *mouse,
                    }),
                }
            }
            TuiTerminalInput::Resize { .. } => dom.tree.dirty = true,
            _ => {}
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
        for (id, payload) in mem::take(&mut dom.host.state.borrow_mut().outbound) {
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
