use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_transform::prelude::*;
use bevy_window::prelude::*;
use vmux_api::PageIcon;
use vmux_api::extension::{
    ExtRow, ExtensionPopupAnchor, ExtensionPopupEvent, ExtensionPopupSizeEvent,
};
use vmux_cef::prelude::{
    HostWindow, RequestNavigate, ResolvedWebviewUri, WebviewOpaqueWindowedBackground, WebviewSize,
    WebviewSource, WebviewWindowed, WebviewWindowedNativeFocus,
};
use vmux_contract::browser::{PopupHideRequest, PopupScriptRequest, PopupWebview};
use vmux_contract::layout::projection::{ExtensionPopupProjection, ExtensionPopupSizeProjection};
use vmux_contract::layout::surface::{Browser, LayoutCef};
use vmux_contract::{FixedWindowOverlay, WindowOverlay};
use vmux_ecs::{KeyboardOwner, PageMetadata};
use vmux_flex::prelude::{Node, PositionType, Val, Visibility};

use super::super::super::model::{
    ExtensionModel, ExtensionModelEvent, ExtensionPopup, ExtensionWindowId,
};
use super::super::super::windows::{
    EmitWindowModelEvent, ExtensionWindowSequence, FIRST_VIRTUAL_WINDOW_ID,
    LastFocusedExtensionWindow, VirtualExtensionWindow, VirtualPopupUrl, VirtualWindowHost,
    VirtualWindowOwner, VirtualWindowSnapshot, VirtualWindowTabs, VirtualWindowUrls,
    WINDOW_ID_NONE,
};
use super::PopupUrl;

pub(super) struct PopupLifecyclePlugin;

impl Plugin for PopupLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_show)
            .add_observer(on_attach)
            .add_observer(on_retire)
            .add_observer(on_close_owner);
    }
}

#[derive(Event)]
struct AttachPopup {
    owner: Entity,
    entry: ExtRow,
    url: String,
    anchor: ExtensionPopupAnchor,
    window_id: i32,
    explicit_window: bool,
}

#[derive(Event)]
pub(super) struct RetirePopup {
    pub(super) entity: Entity,
    pub(super) window_id: Option<i32>,
    pub(super) clear_owner_projection: Option<Entity>,
}

#[derive(Event)]
pub(super) struct CloseOwnerPopups {
    pub(super) owner: Entity,
}

#[derive(Event)]
pub(super) struct ShowPopup {
    pub(super) owner: Entity,
    pub(super) entry: ExtRow,
    pub(super) url: String,
    pub(super) anchor: ExtensionPopupAnchor,
    pub(super) window_id: Option<i32>,
}

fn on_retire(
    trigger: On<RetirePopup>,
    If(model): If<Single<&ExtensionModel>>,
    If(mut last_focused): If<Single<&mut LastFocusedExtensionWindow>>,
    windows: Query<
        (
            Entity,
            &ExtensionWindowId,
            &VirtualWindowSnapshot,
            Option<&VirtualWindowHost>,
            Option<&VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut commands: Commands,
) {
    let event = trigger.event();
    commands.trigger(PopupHideRequest {
        webview: event.entity,
    });
    commands.entity(event.entity).try_despawn();
    if let Some(id) = event.window_id
        && let Some((entity, _, snap, host, owner)) =
            windows.iter().find(|(_, wid, ..)| wid.0 == id)
    {
        let (focused, host_id, owner) =
            (snap.focused, host.map(|h| h.0), owner.map(|o| o.0.clone()));
        commands.entity(entity).despawn();
        commands.trigger(EmitWindowModelEvent {
            owner: owner.clone(),
            event: ExtensionModelEvent::WindowRemoved { window_id: id },
        });
        if focused {
            let fallback = host_id
                .filter(|id| model.windows.iter().any(|w| w.id == *id))
                .or_else(|| model.windows.iter().find(|w| w.focused).map(|w| w.id))
                .or_else(|| model.windows.first().map(|w| w.id))
                .unwrap_or(WINDOW_ID_NONE);
            last_focused.0 = (fallback >= 0).then_some(fallback);
            commands.trigger(EmitWindowModelEvent {
                owner,
                event: ExtensionModelEvent::WindowFocusChanged {
                    window_id: fallback,
                },
            });
        }
    }
    if let Some(owner) = event.clear_owner_projection {
        commands
            .entity(owner)
            .insert(ExtensionPopupProjection(ExtensionPopupEvent::default()));
    }
}

fn on_close_owner(
    trigger: On<CloseOwnerPopups>,
    popups: Query<(Entity, &ExtensionPopup, Option<&ExtensionWindowId>)>,
    mut commands: Commands,
) {
    let owner = trigger.event().owner;
    let mut found = false;
    for (entity, popup, id) in &popups {
        if popup.owner == owner {
            found = true;
            commands.trigger(RetirePopup {
                entity,
                window_id: id.map(|id| id.0),
                clear_owner_projection: None,
            });
        }
    }
    if found {
        commands
            .entity(owner)
            .insert(ExtensionPopupProjection(ExtensionPopupEvent::default()));
    }
}

fn on_show(
    trigger: On<ShowPopup>,
    popups: Query<(&ExtensionPopup, Option<&ExtensionWindowId>)>,
    layouts: Query<Option<&HostWindow>, With<LayoutCef>>,
    native_windows: Query<&ExtensionWindowId, With<Window>>,
    If(model): If<Single<&ExtensionModel>>,
    If(mut window_state): If<
        Single<(
            &mut ExtensionWindowSequence,
            &mut LastFocusedExtensionWindow,
        )>,
    >,
    mut virtual_windows: Query<
        (
            &ExtensionWindowId,
            &mut VirtualWindowSnapshot,
            Option<&VirtualPopupUrl>,
            Option<&VirtualWindowOwner>,
        ),
        With<VirtualExtensionWindow>,
    >,
    mut commands: Commands,
) {
    let req = trigger.event();
    let (owner, entry, url) = (req.owner, &req.entry, req.url.as_str());
    let owns_popup = |id: i32| {
        virtual_windows
            .iter()
            .find(|(wid, ..)| wid.0 == id)
            .is_some_and(|(_, snap, popup_url, _)| {
                snap.window_type == "popup"
                    && popup_url.is_some_and(|u| PopupUrl(&u.0).owned_by(&entry.id))
            })
    };
    if !PopupUrl(url).owned_by(&entry.id) || req.window_id.is_some_and(|id| !owns_popup(id)) {
        return;
    }
    let existing_id = popups.iter().find_map(|(p, id)| {
        (p.owner == owner && p.extension_id == entry.id)
            .then_some(id.map(|i| i.0))
            .flatten()
            .filter(|&id| owns_popup(id))
    });
    let id = if let Some(id) = req.window_id.or(existing_id) {
        if let Some((_, snap, _, win_owner)) = virtual_windows.iter().find(|(wid, ..)| wid.0 == id)
        {
            let changed = window_state.1.0 != Some(id) || !snap.focused;
            let win_owner = win_owner.map(|o| o.0.clone());
            for (wid, mut window, ..) in &mut virtual_windows {
                window.focused = wid.0 == id;
            }
            window_state.1.0 = Some(id);
            if changed {
                commands.trigger(EmitWindowModelEvent {
                    owner: win_owner,
                    event: ExtensionModelEvent::WindowFocusChanged { window_id: id },
                });
            }
        }
        id
    } else {
        let Some(host) = layouts.get(owner).ok().flatten() else {
            return;
        };
        let Ok(host_win_id) = native_windows.get(host.0) else {
            return;
        };
        let Some(host_snap) = model.windows.iter().find(|w| w.id == host_win_id.0) else {
            return;
        };
        let new_id = window_state.0.0;
        window_state.0.0 = new_id.saturating_add(1).max(FIRST_VIRTUAL_WINDOW_ID);
        for (_, mut window, ..) in &mut virtual_windows {
            window.focused = false;
        }
        window_state.1.0 = Some(new_id);
        let mut window = host_snap.clone();
        (window.id, window.window_type, window.focused) = (new_id, "popup".into(), true);
        let ext_owner = url::Url::parse(url)
            .ok()
            .filter(|u| u.scheme() == "chrome-extension")
            .and_then(|u| u.host_str().map(str::to_string));
        let mut spawned = commands.spawn((
            Name::new("Extension window"),
            VirtualExtensionWindow,
            ExtensionWindowId(new_id),
            VirtualWindowSnapshot::from(&window),
            VirtualWindowHost(host_snap.id),
            VirtualWindowUrls(vec![url.to_string()]),
            VirtualPopupUrl(url.to_string()),
            VirtualWindowTabs::default(),
        ));
        if let Some(ext) = ext_owner.as_deref() {
            spawned.insert(VirtualWindowOwner(ext.to_string()));
        }
        commands.trigger(EmitWindowModelEvent {
            owner: ext_owner.clone(),
            event: ExtensionModelEvent::WindowCreated(window),
        });
        commands.trigger(EmitWindowModelEvent {
            owner: ext_owner,
            event: ExtensionModelEvent::WindowFocusChanged { window_id: new_id },
        });
        new_id
    };
    commands.trigger(AttachPopup {
        owner,
        entry: entry.clone(),
        url: req.url.clone(),
        anchor: req.anchor,
        window_id: id,
        explicit_window: req.window_id.is_some(),
    });
}

fn on_attach(
    trigger: On<AttachPopup>,
    popups: Query<(
        Entity,
        &ExtensionPopup,
        &PageMetadata,
        Option<&ExtensionWindowId>,
    )>,
    layouts: Query<Option<&HostWindow>, With<LayoutCef>>,
    mut commands: Commands,
) {
    let req = trigger.event();
    let (owner, entry, url, id) = (req.owner, &req.entry, req.url.as_str(), req.window_id);
    let existing = popups.iter().find_map(|(e, p, m, wid)| {
        (p.owner == owner && p.extension_id == entry.id).then_some((
            e,
            m.url.clone(),
            wid.map(|i| i.0),
        ))
    });
    if let Some((entity, prev_url, prev_id)) = existing {
        if let Some(prev_id) = prev_id.filter(|&prev| prev != id) {
            commands.trigger(RetirePopup {
                entity: Entity::PLACEHOLDER,
                window_id: Some(prev_id),
                clear_owner_projection: None,
            });
        }
        commands
            .entity(entity)
            .insert((ExtensionWindowId(id), KeyboardOwner));
        if req.explicit_window && prev_url != url {
            commands.trigger(RequestNavigate {
                webview: entity,
                url: url.to_string(),
            });
        } else if prev_id != Some(id) {
            commands.trigger(PopupScriptRequest {
                webview: entity,
                script: format!("globalThis.__vmuxPopupWindowId = {id};"),
            });
        }
    } else {
        for (entity, _, _, existing_id) in popups.iter().filter(|(_, p, _, _)| p.owner == owner) {
            commands.trigger(RetirePopup {
                entity,
                window_id: existing_id.map(|i| i.0),
                clear_owner_projection: None,
            });
        }
        let Ok(host) = layouts.get(owner) else {
            return;
        };
        let mut entity = commands.spawn(PopupBrowserBundle::from((url, entry, owner, id)));
        if let Some(host) = host {
            entity.insert(HostWindow(host.0));
        }
        commands
            .entity(owner)
            .insert(ExtensionPopupSizeProjection::from(PopupSizeProjection(
                entry.id.clone(),
            )));
    }
    commands
        .entity(owner)
        .insert(ExtensionPopupProjection::from(PopupProjection(
            entry.clone(),
            req.anchor,
        )));
}

struct PopupProjection(ExtRow, ExtensionPopupAnchor);

impl From<PopupProjection> for ExtensionPopupProjection {
    fn from(PopupProjection(entry, anchor): PopupProjection) -> Self {
        Self(ExtensionPopupEvent {
            id: entry.id,
            name: entry.name,
            icon: entry.icon,
            anchor,
        })
    }
}

struct PopupSizeProjection(String);

impl From<PopupSizeProjection> for ExtensionPopupSizeProjection {
    fn from(PopupSizeProjection(id): PopupSizeProjection) -> Self {
        Self(ExtensionPopupSizeEvent {
            id,
            width: 360.0,
            height: 600.0,
        })
    }
}

#[derive(Bundle)]
struct PopupBrowserBundle {
    browser: Browser,
    overlay: WindowOverlay,
    fixed_overlay: FixedWindowOverlay,
    windowed: WebviewWindowed,
    native_focus: WebviewWindowedNativeFocus,
    opaque: WebviewOpaqueWindowedBackground,
    metadata: PageMetadata,
    source: WebviewSource,
    resolved: ResolvedWebviewUri,
    size: WebviewSize,
    transform: Transform,
    node: Node,
    visibility: Visibility,
    name: Name,
    popup: ExtensionPopup,
    window_id: ExtensionWindowId,
    popup_webview: PopupWebview,
}

impl From<(&str, &ExtRow, Entity, i32)> for PopupBrowserBundle {
    fn from((url, entry, owner, id): (&str, &ExtRow, Entity, i32)) -> Self {
        Self {
            browser: Browser,
            overlay: WindowOverlay,
            fixed_overlay: FixedWindowOverlay,
            windowed: WebviewWindowed,
            native_focus: WebviewWindowedNativeFocus,
            opaque: WebviewOpaqueWindowedBackground,
            metadata: PageMetadata {
                title: entry.name.clone(),
                url: url.to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            source: WebviewSource::from(url),
            resolved: ResolvedWebviewUri(url.to_string()),
            size: WebviewSize(Vec2::new(1280.0, 720.0)),
            transform: Transform::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
            visibility: Visibility::Hidden,
            name: Name::new(format!("Extension popup: {}", entry.name)),
            popup: ExtensionPopup {
                owner,
                extension_id: entry.id.clone(),
            },
            window_id: ExtensionWindowId(id),
            popup_webview: PopupWebview,
        }
    }
}
