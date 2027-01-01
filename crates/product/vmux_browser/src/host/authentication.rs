use bevy_app::prelude::Plugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands as EcsCommands, SystemState};
use vmux_api::PageIcon;
use vmux_api::browser::{BrowserModalBoundsRequest, BrowserModalCloseRequest, BrowserModalState};
use vmux_cef::prelude::IpcEventRawChannel;
use vmux_cef::prelude::{Browsers, HostWindow, JsEmitEventPlugin, Receive, execute_js};
use vmux_contract::agent::AgentRequestApplySet;
use vmux_contract::browser::{BrowserAuthDismissed, BrowserAuthTarget};
use vmux_contract::layout::BrowserModalProjection;
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::layout::window::{FocusedWindow, WindowHost};
use vmux_ecs::{IngressSet, PageMetadata, PipelinePlugin, UiEvent, UiIpcEventPlugin};
use vmux_flex::prelude::Visibility;

use crate::BrowserBundle;

pub(super) struct AuthenticationPlugin;

impl Plugin for AuthenticationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::PopupWebviewsPlugin,
            PipelinePlugin,
            UiIpcEventPlugin::<(BrowserModalBoundsRequest, BrowserModalCloseRequest)>::default(),
            JsEmitEventPlugin::<Dismiss>::default(),
        ))
        .add_message::<Open>()
        .add_message::<crate::WebviewLoadCompleted>()
        .init_resource::<IpcEventRawChannel>()
        .add_observer(bounds)
        .add_observer(close)
        .add_observer(dismiss)
        .add_systems(
            Update,
            (open, dispose, publish).chain().after(AgentRequestApplySet),
        )
        .add_systems(Update, install_escape.after(crate::BrowserLoadSet))
        .add_systems(PreUpdate, sync_focus.in_set(IngressSet::Input));
    }
}

#[derive(Message, Clone)]
pub(super) struct Open {
    pub id: String,
    pub owner: Entity,
    pub window: Entity,
    pub source: Entity,
    pub view: Entity,
    pub url: String,
    pub title: String,
    pub icon: PageIcon,
}

#[derive(Component)]
struct AuthenticationPopup {
    id: String,
    source: Entity,
    view: Entity,
}

struct ModalStateInput<'a>(&'a AuthenticationPopup, &'a PageMetadata);

impl From<ModalStateInput<'_>> for BrowserModalState {
    fn from(ModalStateInput(popup, metadata): ModalStateInput<'_>) -> Self {
        let origin = url::Url::parse(&metadata.url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
            .unwrap_or_default();
        let icon = metadata.icon.as_ref();
        Self {
            id: popup.id.clone(),
            title: metadata.title.clone(),
            origin,
            icon: (!icon.is_empty()).then(|| icon.to_string()),
        }
    }
}

fn open(
    world: &mut World,
    state: &mut SystemState<(
        MessageReader<Open>,
        Query<(Entity, &AuthenticationPopup, &ChildOf, &PageMetadata)>,
        Query<&BrowserAuthTarget>,
        EcsCommands,
    )>,
) {
    let requests: Vec<_> = {
        let Ok((mut requests, ..)) = state.get_mut(world) else {
            return;
        };
        requests.read().cloned().collect()
    };
    for request in requests {
        {
            let Ok((_, popups, auth_targets, mut commands)) = state.get_mut(world) else {
                continue;
            };
            if !auth_targets
                .get(request.view)
                .is_ok_and(|target| target.source == request.source)
            {
                continue;
            }
            let previous: Vec<_> = popups
                .iter()
                .filter(|(_, _, parent, _)| parent.parent() == request.owner)
                .map(|(entity, ..)| entity)
                .collect();
            for entity in previous {
                commands.trigger(crate::PopupHideRequest { webview: entity });
                commands.spawn(crate::RetiredInfrastructureWebview(entity));
                commands.entity(entity).try_despawn();
            }
            let metadata = PageMetadata {
                url: request.url.clone(),
                title: request.title.clone(),
                icon: request.icon.clone(),
                ..Default::default()
            };
            let popup = AuthenticationPopup {
                id: request.id.clone(),
                source: request.source,
                view: request.view,
            };
            commands
                .spawn(BrowserBundle::from((
                    request.url.as_str(),
                    request.title.as_str(),
                )))
                .insert((
                    metadata,
                    Name::new(format!("Authentication: {}", request.title)),
                    popup,
                    ChildOf(request.owner),
                    HostWindow(request.window),
                    WindowHost(request.window),
                    vmux_contract::WindowOverlay,
                    vmux_contract::FixedWindowOverlay,
                    crate::PopupWebview,
                    crate::InfrastructureWebview,
                    Visibility::Hidden,
                ));
        }
        state.apply(world);
    }
}

fn bounds(
    input: On<UiEvent<BrowserModalBoundsRequest>>,
    popups: Query<(Entity, &AuthenticationPopup, &ChildOf, &HostWindow)>,
    focused: FocusedWindow,
    mut commands: EcsCommands,
) {
    let request = &input.event().payload;
    let Ok(bounds) =
        crate::PopupBounds::try_from((request.left, request.top, request.width, request.height))
    else {
        return;
    };
    for (entity, popup, parent, host) in &popups {
        if popup.id == request.id && parent.parent() == input.event_target() {
            commands
                .entity(entity)
                .insert((bounds, Visibility::Visible));
            if Some(host.0) == focused.entity() {
                commands.entity(entity).insert(vmux_ecs::KeyboardOwner);
            } else {
                commands.entity(entity).remove::<vmux_ecs::KeyboardOwner>();
            }
        }
    }
}

fn sync_focus(
    popups: Populated<
        (
            Entity,
            &HostWindow,
            Option<&crate::PopupBounds>,
            &Visibility,
            Has<vmux_ecs::KeyboardOwner>,
        ),
        With<AuthenticationPopup>,
    >,
    focused: FocusedWindow,
    mut commands: EcsCommands,
) {
    for (entity, host, bounds, visibility, owns_keys) in &popups {
        let active = Some(host.0) == focused.entity()
            && bounds.is_some()
            && *visibility == Visibility::Visible;
        if active && !owns_keys {
            commands.entity(entity).insert(vmux_ecs::KeyboardOwner);
        } else if !active && owns_keys {
            commands.entity(entity).remove::<vmux_ecs::KeyboardOwner>();
        }
    }
}

fn close(
    input: On<UiEvent<BrowserModalCloseRequest>>,
    popups: Query<(Entity, &AuthenticationPopup, &ChildOf)>,
    mut commands: EcsCommands,
) {
    let target = popups
        .iter()
        .find(|(_, popup, parent)| {
            popup.id == input.event().payload.id && parent.parent() == input.event_target()
        })
        .map(|(entity, popup, _)| (entity, popup.view));
    let Some((entity, view)) = target else {
        return;
    };
    commands.trigger(BrowserAuthDismissed { view });
    commands.trigger(crate::PopupHideRequest { webview: entity });
    commands.spawn(crate::RetiredInfrastructureWebview(entity));
    commands.entity(entity).try_despawn();
}

fn dispose(
    popups: Query<(Entity, &AuthenticationPopup)>,
    auth_targets: Query<&BrowserAuthTarget>,
    mut commands: EcsCommands,
) {
    let stale: Vec<_> = popups
        .iter()
        .filter(|(_, popup)| {
            !auth_targets
                .get(popup.view)
                .is_ok_and(|target| target.source == popup.source)
        })
        .map(|(entity, _)| entity)
        .collect();
    for entity in stale {
        commands.trigger(crate::PopupHideRequest { webview: entity });
        commands.spawn(crate::RetiredInfrastructureWebview(entity));
        commands.entity(entity).try_despawn();
    }
}

fn publish(
    popups: Query<(&AuthenticationPopup, &ChildOf, &PageMetadata)>,
    layouts: Populated<(Entity, Option<&BrowserModalProjection>), With<LayoutCef>>,
    mut commands: EcsCommands,
) {
    for (owner, previous) in &layouts {
        let next = popups
            .iter()
            .find(|(_, parent, _)| parent.parent() == owner)
            .map(|(popup, _, metadata)| BrowserModalState::from(ModalStateInput(popup, metadata)))
            .unwrap_or_default();
        if previous.is_some_and(|prev| prev.0 == next) {
            continue;
        }
        commands.entity(owner).insert(BrowserModalProjection(next));
    }
}

#[vmux_api::contract]
struct Dismiss {
    channel: String,
}

fn dismiss(
    input: On<Receive<Dismiss>>,
    popups: Query<(Entity, &AuthenticationPopup)>,
    mut commands: EcsCommands,
) {
    if input.payload.channel != "vmux-authentication-popup-close" {
        return;
    }
    let target = popups
        .get(input.webview)
        .ok()
        .map(|(entity, popup)| (entity, popup.view));
    let Some((entity, view)) = target else {
        return;
    };
    commands.trigger(BrowserAuthDismissed { view });
    commands.trigger(crate::PopupHideRequest { webview: entity });
    commands.spawn(crate::RetiredInfrastructureWebview(entity));
    commands.entity(entity).try_despawn();
}

fn install_escape(
    mut loaded: PopulatedMessageReader<crate::WebviewLoadCompleted>,
    popups: Query<(), With<AuthenticationPopup>>,
    browsers: NonSend<Browsers>,
) {
    for event in loaded.read() {
        if popups.contains(event.webview) {
            execute_js(
                &browsers,
                &event.webview,
                r#"document.addEventListener('keydown', event => { if (event.key === 'Escape') { event.preventDefault(); cef.emit({channel:'vmux-authentication-popup-close'}); } }, true);"#,
            );
        }
    }
}
