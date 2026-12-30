pub use bevy_app::{PostUpdate, Update};
pub use bevy_ecs::prelude::{IntoScheduleConfigs, Res, Resource, With};

pub(in crate::ui_state) use super::super::state::{CacheStore, UiStateStore};
pub use super::super::*;
pub use crate::channel::wire::{BinEvent, UiEventPermissions, UiStateProjection};
pub use crate::ui::{UiEmitEvent, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision};

mod cache;
mod delivery;

#[vmux_macro::contract(Default, Eq)]
pub struct DocMeta {
    pub revision: u64,
    pub path: String,
}

#[vmux_macro::contract(Default, Eq)]
pub struct DocTheme {
    pub font_family: String,
}

#[vmux_macro::contract(Copy, Default, Eq)]
pub struct DocDirty {
    pub dirty: bool,
}

#[vmux_macro::contract(Default, Eq)]
pub struct DocViewport {
    pub rows: u32,
}

#[vmux_macro::ui_state_patch(Default)]
pub struct DocUiStatePatch {
    pub meta: Option<DocMeta>,
    pub viewport: Option<DocViewport>,
    pub theme: Option<DocTheme>,
    pub dirty: Option<DocDirty>,
}

#[vmux_macro::ui_state(Default, Eq, patch = DocUiStatePatch)]
pub struct DocUiState {
    pub meta: Option<DocMeta>,
    pub viewport: Option<DocViewport>,
    pub theme: Option<DocTheme>,
    pub dirty: Option<DocDirty>,
}

impl UiStateProjection<DocUiStatePatch> for DocUiState {
    fn navigation_seed(&self) -> Option<Self> {
        Some(Self {
            theme: self.theme.clone(),
            ..Self::default()
        })
    }

    fn navigation_ready(&self) -> bool {
        self.meta.is_some() && self.viewport.is_some()
    }

    fn apply(&mut self, patch: DocUiStatePatch) {
        if let Some(meta) = patch.meta {
            if self
                .meta
                .as_ref()
                .is_none_or(|current| current.revision != meta.revision)
            {
                self.viewport = None;
                self.dirty = None;
            }
            self.meta = Some(meta);
        }
        if let Some(viewport) = patch.viewport {
            self.viewport = Some(viewport);
        }
        if let Some(theme) = patch.theme {
            self.theme = Some(theme);
        }
        if let Some(dirty) = patch.dirty {
            self.dirty = Some(dirty);
        }
    }
}

type DocFrame = UiStateFrame<DocUiState, <DocUiState as UiStateContract>::Update>;

struct ReadyPage;

impl ReadyPage {
    fn identify(app: &mut App, entity: Entity, url: &'static str) {
        app.world_mut().entity_mut(entity).insert((
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
            UiIpcReady,
        ));
        if app.world().get::<crate::PageMetadata>(entity).is_none() {
            app.world_mut()
                .entity_mut(entity)
                .insert(crate::PageMetadata {
                    url: url.to_string(),
                    ..Default::default()
                });
        }
    }

    fn allow<S: UiStateContract>(app: &mut App, url: &'static str) {
        app.world_mut().spawn(UiEventPermissions {
            url,
            owns_subtree: false,
            permissions: &[S::PERMISSION],
        });
    }

    fn authorize<S: UiStateContract>(app: &mut App, entity: Entity, url: &'static str) {
        Self::identify(app, entity, url);
        Self::allow::<S>(app, url);
    }
}

#[derive(Resource, Default)]
struct Emitted {
    frames: Vec<DocFrame>,
    state: DocUiState,
}

#[derive(Resource)]
struct Targets {
    file: Entity,
    direct: Entity,
}

#[derive(Resource, Default)]
struct Delivered {
    writes: Vec<Entity>,
}

#[vmux_macro::ui_state(Default, Eq)]
struct SnapshotState {
    value: u32,
}

#[derive(Resource, Default)]
struct SnapshotEmitted {
    frames: Vec<UiStateFrame<SnapshotState, SnapshotState>>,
    state: SnapshotState,
}

#[vmux_macro::ui_state_patch(Default)]
struct PatchStatePatch {
    first: Option<u32>,
    second: Option<String>,
}

#[vmux_macro::ui_state(Default, Eq, patch = PatchStatePatch)]
struct PatchState {
    first: u32,
    second: String,
}

impl UiStateProjection<PatchStatePatch> for PatchState {
    fn apply(&mut self, patch: PatchStatePatch) {
        if let Some(first) = patch.first {
            self.first = first;
        }
        if let Some(second) = patch.second {
            self.second = second;
        }
    }
}

#[vmux_macro::ui_state_patch(Default)]
struct TransientStatePatch {
    value: Option<u32>,
    reveal: Option<String>,
}

#[vmux_macro::ui_state(Default, Eq, patch = TransientStatePatch)]
struct TransientState {
    value: u32,
    reveal: Option<String>,
}

impl UiStateProjection<TransientStatePatch> for TransientState {
    fn apply(&mut self, patch: TransientStatePatch) {
        if let Some(value) = patch.value {
            self.value = value;
        }
        if let Some(reveal) = patch.reveal {
            self.reveal = Some(reveal);
        }
    }

    fn retain(&mut self) {
        self.reveal = None;
    }
}

#[derive(Resource, Default)]
struct TransientDelivery {
    accept: bool,
    frames: Vec<UiStateFrame<TransientState, TransientStatePatch>>,
}

#[derive(Resource, Default)]
struct PatchEmitted(Vec<PatchState>);

#[derive(Resource, Default)]
struct RejectedEmitted(usize);

#[derive(Resource)]
struct PatchTarget(Entity);

#[derive(Resource)]
struct RestoreTarget(Entity);

fn record_file(trigger: On<UiEmitEvent>, mut emitted: ResMut<Emitted>) {
    if trigger.event().id != DocUiState::id() {
        return;
    }
    trigger.event().receipt.mark_delivered();
    let frame = rkyv::from_bytes::<DocFrame, rkyv::rancor::Error>(trigger.event().payload.as_ref())
        .unwrap();
    match &frame {
        UiStateFrame::Snapshot(state) => emitted.state = state.clone(),
        UiStateFrame::Updates(updates) => {
            emitted.state =
                DocUiState::from_updates(Some(std::mem::take(&mut emitted.state)), updates.clone());
        }
    }
    emitted.frames.push(frame);
}

fn record_write(trigger: On<UiStateWrite<DocUiState>>, mut delivered: ResMut<Delivered>) {
    delivered.writes.push(trigger.event().webview);
}

fn record_snapshot(trigger: On<UiEmitEvent>, mut emitted: ResMut<SnapshotEmitted>) {
    if trigger.event().id != SnapshotState::id() {
        return;
    }
    trigger.event().receipt.mark_delivered();
    let frame =
        rkyv::from_bytes::<UiStateFrame<SnapshotState, SnapshotState>, rkyv::rancor::Error>(
            trigger.event().payload.as_ref(),
        )
        .unwrap();
    match &frame {
        UiStateFrame::Snapshot(state) => emitted.state = state.clone(),
        UiStateFrame::Updates(updates) => {
            emitted.state = SnapshotState::from_updates(
                Some(std::mem::take(&mut emitted.state)),
                updates.clone(),
            );
        }
    }
    emitted.frames.push(frame);
}

fn record_patch(trigger: On<UiEmitEvent>, mut emitted: ResMut<PatchEmitted>) {
    if trigger.event().id != PatchState::id() {
        return;
    }
    trigger.event().receipt.mark_delivered();
    let frame = rkyv::from_bytes::<UiStateFrame<PatchState, PatchStatePatch>, rkyv::rancor::Error>(
        trigger.event().payload.as_ref(),
    )
    .unwrap();
    let previous = emitted.0.pop();
    let state = match frame {
        UiStateFrame::Snapshot(state) => state,
        UiStateFrame::Updates(updates) => PatchState::from_updates(previous, updates),
    };
    emitted.0.push(state);
}

fn reject_snapshot(trigger: On<UiEmitEvent>, mut emitted: ResMut<RejectedEmitted>) {
    if trigger.event().id == SnapshotState::id() {
        emitted.0 += 1;
    }
}

fn record_transient(trigger: On<UiEmitEvent>, mut delivery: ResMut<TransientDelivery>) {
    if trigger.event().id != TransientState::id() {
        return;
    }
    let frame = rkyv::from_bytes::<
        UiStateFrame<TransientState, TransientStatePatch>,
        rkyv::rancor::Error,
    >(trigger.event().payload.as_ref())
    .unwrap();
    if delivery.accept {
        trigger.event().receipt.mark_delivered();
    }
    delivery.frames.push(frame);
}

fn push_patch(target: Res<PatchTarget>, mut writer: UiStateWriter<PatchState>) {
    writer.push(target.0, 7u32);
    writer.push(target.0, String::from("ready"));
}

fn restore_patch(target: Res<RestoreTarget>, mut writer: UiStateWriter<PatchState>) {
    writer.restore(
        target.0,
        Some(&crate::PageMetadata {
            url: "vmux://previous/".into(),
            ..Default::default()
        }),
        Some(PatchState {
            first: 7,
            second: "ready".into(),
        }),
    );
}

fn deliver(
    targets: Res<Targets>,
    pages: Query<(), With<UiState<DocUiState>>>,
    mut commands: Commands,
) {
    for target in [targets.file, targets.direct] {
        if pages.contains(target) {
            commands.trigger(UiStateWrite::<DocUiState>::from_event(
                target,
                &DocDirty::default(),
            ));
        }
    }
}
