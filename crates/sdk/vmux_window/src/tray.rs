#[cfg(feature = "menu")]
use bevy_app::{App, Plugin, Startup, Update};
#[cfg(feature = "menu")]
use bevy_ecs::error::{ContextExt, Result as EcsResult, ResultSeverityExt};
#[cfg(feature = "menu")]
use bevy_ecs::prelude::*;

#[cfg(feature = "menu")]
use crate::menu::{Entry, MenuPlugin, MenuSet, Selection};

pub use model::{
    CreateTrayRequest, IconImage, InjectTrayIconClick, InjectTrayMenuClick, RemoveTrayRequest,
    SetIconImageRequest, TrayBackend, TrayHandleGuard, TrayIcon, TrayIconClicked, TrayId,
    TrayMenuItemClicked, TrayMenuItemId, TrayMenuItemKind, TrayRecordedAction, TrayRecordedActions,
    UpdateTrayRequest,
};
pub use plugin::{TrayPlugin, TraySet};

mod dispatch;
mod lifecycle;
pub(crate) mod model;
mod plugin;

#[cfg(feature = "menu")]
const WINDOW_TRAY_ID: &str = "vmux_window_primary";

#[cfg(feature = "menu")]
#[derive(Clone, Debug, Default)]
pub struct WindowTrayPlugin {
    pub config: Option<TrayConfig>,
}

#[cfg(feature = "menu")]
impl WindowTrayPlugin {
    pub fn new(config: TrayConfig) -> Self {
        Self {
            config: Some(config),
        }
    }
}

#[cfg(feature = "menu")]
impl Plugin for WindowTrayPlugin {
    fn build(&self, app: &mut App) {
        if let Some(config) = &self.config {
            let existing = app
                .world_mut()
                .query_filtered::<Entity, With<TrayConfig>>()
                .iter(app.world())
                .next();
            if let Some(entity) = existing {
                if let Some(mut slot) = app.world_mut().get_mut::<TrayConfig>(entity) {
                    *slot = config.clone();
                }
            } else {
                app.world_mut()
                    .spawn((Name::new("Tray config"), config.clone()));
            }
        }
        app.add_plugins(TrayPlugin)
            .add_message::<TrayItemUpdate>()
            .add_message::<TrayIconUpdate>()
            .add_message::<TrayItemSelected>()
            .add_systems(Startup, setup.in_set(WindowTraySet::Setup))
            .add_systems(
                Update,
                forward_selections
                    .in_set(MenuSet::Dispatch)
                    .in_set(WindowTraySet::Dispatch)
                    .after(TraySet::Dispatch),
            )
            .add_systems(Update, apply_updates.in_set(WindowTraySet::Apply));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<MenuPlugin>(),
            "WindowTrayPlugin requires MenuPlugin"
        );
    }
}

#[cfg(feature = "menu")]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowTraySet {
    Setup,
    Dispatch,
    Apply,
}

#[cfg(feature = "menu")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayIconData {
    pub png: Vec<u8>,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[cfg(feature = "menu")]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayConfig {
    pub tooltip: String,
    pub title: Option<String>,
    pub icon: TrayIconData,
    pub icon_as_template: bool,
}

#[cfg(feature = "menu")]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayItem {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub separator_before: bool,
    pub order: u32,
}

#[cfg(feature = "menu")]
#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayItemUpdate {
    pub id: String,
    pub label: Option<String>,
    pub enabled: Option<bool>,
}

#[cfg(feature = "menu")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TrayIconUpdate {
    pub icon: TrayIconData,
    pub as_template: bool,
}

#[cfg(feature = "menu")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TrayItemSelected {
    pub id: String,
}

#[cfg(feature = "menu")]
fn setup(
    configs: Query<&TrayConfig>,
    items: Query<(Entity, &TrayItem)>,
    mut create_requests: MessageWriter<CreateTrayRequest>,
    mut image_requests: MessageWriter<SetIconImageRequest>,
    mut commands: Commands,
) -> EcsResult {
    let Some(config) = configs.iter().next() else {
        return Ok(());
    };
    let mut ordered: Vec<(Entity, &TrayItem)> = items.iter().collect();
    ordered.sort_by_key(|(_, item)| item.order);
    let mut menu = Vec::with_capacity(ordered.len() * 2);
    for (_, item) in &ordered {
        if item.separator_before {
            menu.push(TrayMenuItemKind::Separator);
        }
        menu.push(TrayMenuItemKind::Action {
            id: TrayMenuItemId(item.id.clone()),
            label: item.label.clone(),
            enabled: item.enabled,
        });
    }
    let tray_id = TrayId(WINDOW_TRAY_ID.to_string());
    let validated_icon = if config.icon.png.is_empty() && config.icon.rgba.is_empty() {
        None
    } else {
        let candidate = IconImage {
            png: config.icon.png.clone(),
            rgba: config.icon.rgba.clone(),
            width: config.icon.width,
            height: config.icon.height,
            as_template: config.icon_as_template,
        };
        Some(
            IconImage::try_from(&candidate)
                .context("failed to initialize system tray")
                .error()?,
        )
    };
    create_requests.write(CreateTrayRequest {
        id: tray_id.clone(),
        tooltip: config.tooltip.clone(),
        title: config.title.clone(),
        icon_name: None,
        menu,
    });
    if let Some(image) = validated_icon {
        image_requests.write(SetIconImageRequest { id: tray_id, image });
    }
    for (entity, item) in ordered {
        commands.entity(entity).insert(Entry {
            id: Some(format!("vmux_tray_{}", item.id)),
            label: String::new(),
            enabled: true,
            accelerator: None,
        });
    }
    Ok(())
}

#[cfg(feature = "menu")]
fn forward_selections(
    mut menu_selections: MessageReader<Selection>,
    mut tray_clicks: MessageReader<TrayMenuItemClicked>,
    items: Query<&TrayItem>,
    mut selected: MessageWriter<TrayItemSelected>,
) {
    for selection in menu_selections.read() {
        if let Ok(item) = items.get(selection.0) {
            selected.write(TrayItemSelected {
                id: item.id.clone(),
            });
        }
    }
    for click in tray_clicks.read() {
        if click.tray_id.0 == WINDOW_TRAY_ID {
            selected.write(TrayItemSelected {
                id: click.item_id.0.clone(),
            });
        }
    }
}

#[cfg(feature = "menu")]
fn apply_updates(
    mut items: Query<&mut TrayItem>,
    mut item_updates: MessageReader<TrayItemUpdate>,
    mut icon_updates: MessageReader<TrayIconUpdate>,
    mut update_requests: MessageWriter<UpdateTrayRequest>,
    mut image_requests: MessageWriter<SetIconImageRequest>,
) -> EcsResult {
    let mut menu_changed = false;
    for update in item_updates.read() {
        for mut item in &mut items {
            if item.id != update.id {
                continue;
            }
            if let Some(label) = &update.label {
                item.label.clone_from(label);
                menu_changed = true;
            }
            if let Some(enabled) = update.enabled {
                item.enabled = enabled;
                menu_changed = true;
            }
        }
    }
    if menu_changed {
        let mut ordered: Vec<TrayItem> = items.iter().cloned().collect();
        ordered.sort_by_key(|item| item.order);
        let mut menu = Vec::with_capacity(ordered.len() * 2);
        for item in &ordered {
            if item.separator_before {
                menu.push(TrayMenuItemKind::Separator);
            }
            menu.push(TrayMenuItemKind::Action {
                id: TrayMenuItemId(item.id.clone()),
                label: item.label.clone(),
                enabled: item.enabled,
            });
        }
        update_requests.write(UpdateTrayRequest {
            id: TrayId(WINDOW_TRAY_ID.to_string()),
            tooltip: None,
            title: None,
            visible: None,
            menu: Some(menu),
        });
    }
    if let Some(update) = icon_updates.read().last() {
        let candidate = IconImage {
            png: update.icon.png.clone(),
            rgba: update.icon.rgba.clone(),
            width: update.icon.width,
            height: update.icon.height,
            as_template: update.as_template,
        };
        let image = IconImage::try_from(&candidate)
            .context("failed to update tray icon")
            .error()?;
        image_requests.write(SetIconImageRequest {
            id: TrayId(WINDOW_TRAY_ID.to_string()),
            image,
        });
    }
    Ok(())
}

#[cfg(all(test, feature = "menu"))]
mod tests {
    use super::*;
    use crate::menu::EventSender;

    #[derive(Resource, Default)]
    struct RecordedSelections(Vec<String>);

    fn record_selections(
        mut reader: MessageReader<TrayItemSelected>,
        mut recorded: ResMut<RecordedSelections>,
    ) {
        for event in reader.read() {
            recorded.0.push(event.id.clone());
        }
    }

    fn sample_png() -> Vec<u8> {
        vec![
            0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 0,
        ]
    }

    #[test]
    fn validates_png_and_rgba_tray_icons() {
        let png_data = TrayIconData {
            png: sample_png(),
            ..Default::default()
        };
        let png = IconImage::try_from(&IconImage {
            png: png_data.png,
            rgba: png_data.rgba,
            width: png_data.width,
            height: png_data.height,
            as_template: true,
        })
        .expect("valid png header should be accepted");
        assert!(png.as_template);
        assert_eq!(png.png, sample_png());

        let rgba_data = TrayIconData {
            rgba: [224, 38, 38, 255].repeat(16 * 16),
            width: 16,
            height: 16,
            ..Default::default()
        };
        let rgba = IconImage::try_from(&IconImage {
            png: rgba_data.png,
            rgba: rgba_data.rgba,
            width: rgba_data.width,
            height: rgba_data.height,
            as_template: false,
        })
        .expect("valid rgba should be accepted");
        assert!(!rgba.as_template);
        assert_eq!(rgba.width, 16);
        assert_eq!(rgba.height, 16);
        assert_eq!(rgba.rgba.len(), 16 * 16 * 4);
    }

    #[test]
    fn rejects_invalid_png_and_mismatched_rgba_dimensions() {
        assert!(
            IconImage::try_from(&IconImage {
                png: vec![1, 2, 3],
                as_template: true,
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            IconImage::try_from(&IconImage {
                rgba: vec![0; 8],
                width: 4,
                height: 4,
                ..Default::default()
            })
            .is_err()
        );
        assert!(IconImage::try_from(&IconImage::default()).is_err());
    }

    #[test]
    fn tray_item_selection_and_updates_route_through_ecs() {
        let config = TrayConfig {
            tooltip: "Sample App".into(),
            icon: TrayIconData {
                png: sample_png(),
                ..Default::default()
            },
            icon_as_template: true,
            ..Default::default()
        };

        let mut app = App::new();
        app.insert_resource(TrayBackend::Headless)
            .add_plugins((MenuPlugin, WindowTrayPlugin::new(config)))
            .init_resource::<RecordedSelections>()
            .add_systems(
                Startup,
                (|mut commands: Commands| {
                    commands.spawn(TrayItem {
                        id: "toggle".into(),
                        label: "Close Window".into(),
                        enabled: true,
                        order: 0,
                        ..Default::default()
                    });
                    commands.spawn(TrayItem {
                        id: "quit".into(),
                        label: "Quit".into(),
                        enabled: true,
                        separator_before: true,
                        order: 1,
                    });
                })
                .before(WindowTraySet::Setup),
            )
            .add_systems(
                Update,
                record_selections
                    .in_set(MenuSet::Dispatch)
                    .after(WindowTraySet::Dispatch),
            );

        app.update();

        let toggle_native_id = {
            let mut query = app.world_mut().query::<(&Entry, &TrayItem)>();
            query
                .iter(app.world())
                .find_map(|(entry, item)| (item.id == "toggle").then(|| entry.id.clone().unwrap()))
                .expect("toggle tray item entity exists")
        };

        let _ = app.world().resource::<EventSender>().send(toggle_native_id);
        app.world_mut().write_message(InjectTrayMenuClick {
            tray_id: TrayId(WINDOW_TRAY_ID.to_string()),
            item_id: TrayMenuItemId("quit".to_string()),
        });
        app.world_mut()
            .resource_mut::<Messages<TrayItemUpdate>>()
            .write(TrayItemUpdate {
                id: "toggle".into(),
                label: Some("Open Window".into()),
                enabled: Some(false),
            });

        app.update();
        app.update();

        assert_eq!(
            app.world().resource::<RecordedSelections>().0,
            vec!["toggle".to_string(), "quit".to_string()]
        );
        let mut query = app.world_mut().query::<&TrayItem>();
        let toggle = query
            .iter(app.world())
            .find(|item| item.id == "toggle")
            .expect("toggle tray item remains");
        assert_eq!(toggle.label, "Open Window");
        assert!(!toggle.enabled);

        let mut tray_query = app.world_mut().query::<(&TrayIcon, &IconImage)>();
        let (native_tray, image) = tray_query
            .single(app.world())
            .expect("native vmux_tray entity exists");
        assert_eq!(native_tray.id.0, WINDOW_TRAY_ID);
        assert_eq!(image.png, sample_png());
    }
}
