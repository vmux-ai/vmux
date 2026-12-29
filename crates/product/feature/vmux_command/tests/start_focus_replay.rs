#![cfg(feature = "host")]

use std::{cell::RefCell, rc::Rc};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_api::command_bar::{
    CommandBarFocusEffect, CommandBarOpenEvent, CommandBarUiState, CommandPaletteUiState,
};
use vmux_api::{BinEvent, UiStateFrame};
use vmux_cef::prelude::Browsers;
use vmux_command::{CommandBarUi, CommandPalette, CommandPaletteSurface};
use vmux_ecs::{UiStatePlugin, UiStateWrite};
use vmux_ui::components::composer::PROMPT_INPUT_ID;
use vmux_ui::transport::{BytesListener, HostBinding, HostEffect, PageHost};

#[component]
fn StartFocusFixture() -> Element {
    let state = CommandBarUi::use_state().state;
    rsx! { CommandPalette {
        state,
        surface: CommandPaletteSurface::Start,
        on_close: move |_| {},
        on_activity: move |_| {},
    } }
}

#[derive(Default)]
struct FocusHost {
    listeners: RefCell<Vec<BytesListener>>,
    focused: RefCell<Vec<String>>,
}

impl FocusHost {
    fn binding(self: &Rc<Self>) -> HostBinding {
        let listen_host = Rc::clone(self);
        let effect_host = Rc::clone(self);
        HostBinding::new(PageHost {
            listen: Box::new(move |id, listener| {
                if id == CommandBarUiState::id() {
                    listen_host.listeners.borrow_mut().push(listener);
                }
                Ok(())
            }),
            effect: Some(Box::new(move |effect| {
                if let HostEffect::Focus { element } = effect {
                    effect_host.focused.borrow_mut().push(element);
                }
            })),
            ..PageHost::default()
        })
    }

    fn receive(&self, bytes: &[u8]) {
        for listener in &mut *self.listeners.borrow_mut() {
            listener(bytes);
        }
    }
}

struct FocusPage {
    host: Rc<FocusHost>,
    dom: VirtualDom,
}

impl FocusPage {
    fn new() -> Self {
        let host = Rc::new(FocusHost::default());
        let mut dom = VirtualDom::new(StartFocusFixture);
        dom.provide_root_context(host.binding());
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        dom.render_immediate_to_vec();
        Self { host, dom }
    }

    fn receive(&mut self, bytes: &[u8]) {
        self.host.receive(bytes);
        self.dom.render_immediate_to_vec();
        self.dom.render_immediate_to_vec();
    }
}

#[derive(Resource, Default)]
struct Emitted(Vec<(Entity, Vec<u8>)>);

impl Emitted {
    fn record(event: On<vmux_ecs::UiEmitEvent>, mut emitted: ResMut<Self>) {
        if event.id == CommandBarUiState::id() {
            event.receipt.mark_delivered();
            emitted
                .0
                .push((event.target, event.payload.as_ref().to_vec()));
        }
    }

    fn take(&mut self, view: Entity) -> Vec<u8> {
        let position = self
            .0
            .iter()
            .rposition(|(target, _)| *target == view)
            .unwrap();
        self.0.remove(position).1
    }
}

struct Cache {
    app: App,
}

impl Cache {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            UiStatePlugin::<CommandBarUiState>::default(),
        ))
        .insert_non_send(Browsers::default())
        .init_resource::<Emitted>()
        .add_observer(Emitted::record);
        app.world_mut().spawn(vmux_api::UiEventPermissions {
            url: "vmux://start/",
            owns_subtree: false,
            permissions: &[CommandBarUiState::PERMISSION],
        });
        Self { app }
    }

    fn page(&mut self) -> Entity {
        let view = self
            .app
            .world_mut()
            .spawn((
                vmux_ecs::PageMetadata {
                    url: "vmux://start/".into(),
                    ..Default::default()
                },
                vmux_ecs::UiIpcGeneration(1),
                vmux_ecs::UiIpcNavigationRevision(1),
                vmux_ecs::UiIpcEpoch(1),
                vmux_ecs::UiIpcReady,
            ))
            .id();
        self.app
            .world_mut()
            .non_send_mut::<Browsers>()
            .set_externally_hosted(view);
        view
    }

    fn take(&mut self, view: Entity) -> Vec<u8> {
        self.app.world_mut().resource_mut::<Emitted>().take(view)
    }
}

#[test]
fn reopening_start_keeps_workspace_data_without_replaying_another_pages_focus() {
    let mut cache = Cache::new();
    let first = cache.page();
    let state = CommandBarUiState {
        snapshot: CommandBarOpenEvent {
            open_id: vmux_api::command_bar::OpenId(1),
            ..Default::default()
        },
        palette: CommandPaletteUiState {
            open_id: vmux_api::command_bar::OpenId(1),
            projection: vmux_api::command_bar::CommandPaletteProjection {
                query: "kept draft".into(),
                composer: vmux_api::command_bar::CommandPaletteComposer {
                    cwd: "/project".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        },
        focus: CommandBarFocusEffect { revision: 9 },
        ..Default::default()
    };
    cache
        .app
        .world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(
            first,
            &vmux_api::command_bar::CommandBarUiStatePatch {
                snapshot: Some(Box::new(state.snapshot)),
                palette: Some(Box::new(state.palette)),
                focus: Some(state.focus),
                ..Default::default()
            },
        ));
    cache.app.update();
    let mut selected = FocusPage::new();
    selected.receive(&cache.take(first));
    assert_eq!(
        selected.host.focused.borrow().len(),
        1,
        "live focus must still be delivered"
    );
    cache.app.world_mut().despawn(first);
    let reopened = cache.page();
    cache
        .app
        .world_mut()
        .trigger(vmux_ecs::UiPageReady { page: reopened });
    cache.app.update();
    cache.app.update();
    let bytes = cache.take(reopened);
    let frame = rkyv::from_bytes::<
        UiStateFrame<CommandBarUiState, vmux_api::command_bar::CommandBarUiStatePatch>,
        rkyv::rancor::Error,
    >(&bytes)
    .unwrap();
    let UiStateFrame::Snapshot(restored) = frame else {
        panic!("cache restoration must provide a snapshot");
    };
    assert_eq!(restored.palette.projection.query, "kept draft");
    assert_eq!(restored.palette.projection.composer.cwd, "/project");
    let mut spare = FocusPage::new();
    spare.receive(&bytes);
    assert!(
        spare.host.focused.borrow().is_empty(),
        "a cached Start cannot claim another page's caret"
    );
    cache
        .app
        .world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(
            reopened,
            &CommandBarFocusEffect { revision: 1 },
        ));
    cache.app.update();
    spare.receive(&cache.take(reopened));
    assert_eq!(
        *spare.host.focused.borrow(),
        [PROMPT_INPUT_ID],
        "a new page's first focus request cannot be shadowed by cached revision 9"
    );
    assert_eq!(selected.host.focused.borrow().len(), 1);
}
