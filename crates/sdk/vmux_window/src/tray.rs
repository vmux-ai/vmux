use std::collections::HashMap;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use image::ImageFormat;
use image::imageops::FilterType;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use vmux_menu::{Entry, EventSender, MenuPlugin, MenuSet, Selection};

use crate::platform::{Host, WindowPlatform};

const TRAY_ICON_SIZE: u32 = 16;

struct DecodedIcon {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

impl TryFrom<&TrayIconData> for DecodedIcon {
    type Error = String;

    fn try_from(data: &TrayIconData) -> Result<Self, Self::Error> {
        if !data.png.is_empty() {
            let image = image::load_from_memory_with_format(&data.png, ImageFormat::Png)
                .map_err(|error| error.to_string())?;
            let rgba = image
                .resize_exact(TRAY_ICON_SIZE, TRAY_ICON_SIZE, FilterType::Lanczos3)
                .into_rgba8();
            return Ok(Self {
                rgba: rgba.into_raw(),
                width: TRAY_ICON_SIZE,
                height: TRAY_ICON_SIZE,
            });
        }
        if data.rgba.is_empty() || data.width == 0 || data.height == 0 {
            return Err("tray icon data is empty".to_string());
        }
        let expected = (data.width as usize)
            .saturating_mul(data.height as usize)
            .saturating_mul(4);
        if data.rgba.len() != expected {
            return Err(format!(
                "tray icon RGBA length {} does not match {}x{}",
                data.rgba.len(),
                data.width,
                data.height
            ));
        }
        Ok(Self {
            rgba: data.rgba.clone(),
            width: data.width,
            height: data.height,
        })
    }
}

struct NativeTrayIcon(Icon);

impl TryFrom<&TrayIconData> for NativeTrayIcon {
    type Error = String;

    fn try_from(data: &TrayIconData) -> Result<Self, Self::Error> {
        let decoded = DecodedIcon::try_from(data)?;
        Icon::from_rgba(decoded.rgba, decoded.width, decoded.height)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

struct TrayHandle {
    tray: TrayIcon,
    items: HashMap<String, MenuItem>,
}

#[derive(Default)]
struct TrayRuntime {
    handle: Option<TrayHandle>,
    handler_installed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TrayPlugin {
    pub config: Option<TrayConfig>,
}

impl TrayPlugin {
    pub fn new(config: TrayConfig) -> Self {
        Self {
            config: Some(config),
        }
    }
}

impl Plugin for TrayPlugin {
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
        app.init_non_send::<TrayRuntime>()
            .add_message::<TrayItemUpdate>()
            .add_message::<TrayIconUpdate>()
            .add_message::<TrayItemSelected>()
            .add_systems(Startup, setup.in_set(TraySet::Setup))
            .add_systems(
                Update,
                dispatch_selections
                    .in_set(MenuSet::Dispatch)
                    .in_set(TraySet::Dispatch),
            )
            .add_systems(Update, apply_updates.in_set(TraySet::Apply));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<MenuPlugin>(),
            "TrayPlugin requires MenuPlugin"
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TraySet {
    Setup,
    Dispatch,
    Apply,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayIconData {
    pub png: Vec<u8>,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl TrayIconData {
    pub fn from_png(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            png: bytes.into(),
            rgba: Vec::new(),
            width: 0,
            height: 0,
        }
    }

    pub fn from_rgba(rgba: Vec<u8>, width: u32, height: u32) -> Self {
        Self {
            png: Vec::new(),
            rgba,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.png.is_empty() && self.rgba.is_empty()
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayConfig {
    pub tooltip: String,
    pub title: Option<String>,
    pub icon: TrayIconData,
    pub icon_as_template: bool,
}

impl TrayConfig {
    pub fn new(tooltip: impl Into<String>) -> Self {
        Self {
            tooltip: tooltip.into(),
            ..Self::default()
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn with_icon(mut self, icon: TrayIconData, as_template: bool) -> Self {
        self.icon = icon;
        self.icon_as_template = as_template;
        self
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct TrayItem {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub separator_before: bool,
    pub order: u32,
}

impl TrayItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>, enabled: bool, order: u32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            enabled,
            separator_before: false,
            order,
        }
    }

    pub fn with_separator_before(mut self) -> Self {
        self.separator_before = true;
        self
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TrayItemUpdate {
    pub id: String,
    pub label: Option<String>,
    pub enabled: Option<bool>,
}

impl TrayItemUpdate {
    pub fn label(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: Some(label.into()),
            enabled: None,
        }
    }

    pub fn enabled(id: impl Into<String>, enabled: bool) -> Self {
        Self {
            id: id.into(),
            label: None,
            enabled: Some(enabled),
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TrayIconUpdate {
    pub icon: TrayIconData,
    pub as_template: bool,
}

impl TrayIconUpdate {
    pub fn new(icon: TrayIconData, as_template: bool) -> Self {
        Self { icon, as_template }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TrayItemSelected {
    pub id: String,
}

fn setup(
    configs: Query<&TrayConfig>,
    items: Query<(Entity, &TrayItem)>,
    sender: Res<EventSender>,
    mut runtime: NonSendMut<TrayRuntime>,
    mut commands: Commands,
) {
    let Some(config) = configs.iter().next() else {
        return;
    };
    let mut ordered: Vec<(Entity, &TrayItem)> = items.iter().collect();
    ordered.sort_by_key(|(_, item)| item.order);
    let bindings: Vec<String> = ordered
        .iter()
        .map(|(_, item)| format!("vmux_tray_{}", item.id))
        .collect();
    if Host::tray_available() {
        if !runtime.handler_installed {
            let sender = sender.clone();
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                sender.send(event.id.0);
            }));
            runtime.handler_installed = true;
        }
        let menu = Menu::new();
        let mut native_items = HashMap::with_capacity(ordered.len());
        for ((_, spec), native_id) in ordered.iter().zip(&bindings) {
            if spec.separator_before
                && let Err(error) = menu.append(&PredefinedMenuItem::separator())
            {
                tracing::error!(%error, "failed to initialize system tray");
                return;
            }
            let item = MenuItem::with_id(native_id.clone(), &spec.label, spec.enabled, None);
            if let Err(error) = menu.append(&item) {
                tracing::error!(%error, "failed to initialize system tray");
                return;
            }
            native_items.insert(spec.id.clone(), item);
        }
        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(&config.tooltip)
            .with_icon_as_template(config.icon_as_template);
        if let Some(title) = &config.title {
            builder = builder.with_title(title);
        }
        if !config.icon.is_empty() {
            match NativeTrayIcon::try_from(&config.icon) {
                Ok(icon) => builder = builder.with_icon(icon.0),
                Err(error) => {
                    tracing::error!(%error, "failed to initialize system tray");
                    return;
                }
            }
        }
        match builder.build() {
            Ok(tray) => {
                runtime.handle = Some(TrayHandle {
                    tray,
                    items: native_items,
                });
            }
            Err(error) => {
                tracing::error!(%error, "failed to initialize system tray");
                return;
            }
        }
    }
    for ((entity, _), native_id) in ordered.into_iter().zip(bindings) {
        commands.entity(entity).insert(Entry::identified(native_id));
    }
}

fn dispatch_selections(
    mut selections: MessageReader<Selection>,
    items: Query<&TrayItem>,
    mut selected: MessageWriter<TrayItemSelected>,
) {
    for selection in selections.read() {
        if let Ok(item) = items.get(selection.0) {
            selected.write(TrayItemSelected {
                id: item.id.clone(),
            });
        }
    }
}

fn apply_updates(
    runtime: NonSend<TrayRuntime>,
    mut items: Query<&mut TrayItem>,
    mut item_updates: MessageReader<TrayItemUpdate>,
    mut icon_updates: MessageReader<TrayIconUpdate>,
) {
    for update in item_updates.read() {
        for mut item in &mut items {
            if item.id != update.id {
                continue;
            }
            if let Some(label) = &update.label {
                item.label.clone_from(label);
            }
            if let Some(enabled) = update.enabled {
                item.enabled = enabled;
            }
        }
        if let Some(handle) = &runtime.handle
            && let Some(item) = handle.items.get(&update.id)
        {
            if let Some(label) = update.label.as_deref() {
                item.set_text(label);
            }
            if let Some(enabled) = update.enabled {
                item.set_enabled(enabled);
            }
        }
    }
    if let Some(update) = icon_updates.read().last()
        && let Some(handle) = &runtime.handle
    {
        match NativeTrayIcon::try_from(&update.icon)
            .and_then(|icon| Host::set_tray_icon(&handle.tray, icon.0, update.as_template))
        {
            Ok(()) => {}
            Err(error) => tracing::error!(%error, "failed to update tray icon"),
        }
    }
    if runtime.handle.is_some() {
        Host::pump_tray_events();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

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
        let image = image::RgbaImage::from_pixel(4, 4, image::Rgba([224, 38, 38, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode sample png");
        bytes
    }

    #[test]
    fn decodes_png_icon_to_16x16_rgba() {
        let decoded = DecodedIcon::try_from(&TrayIconData::from_png(sample_png()))
            .expect("png icon should decode");

        assert_eq!(decoded.width, 16);
        assert_eq!(decoded.height, 16);
        assert_eq!(decoded.rgba.len(), 16 * 16 * 4);
        assert_eq!(&decoded.rgba[0..4], &[224, 38, 38, 255]);
    }

    #[test]
    fn rejects_invalid_png_and_mismatched_rgba_dimensions() {
        assert!(DecodedIcon::try_from(&TrayIconData::from_png(vec![1, 2, 3])).is_err());
        assert!(DecodedIcon::try_from(&TrayIconData::from_rgba(vec![0; 8], 4, 4)).is_err());
        assert!(DecodedIcon::try_from(&TrayIconData::default()).is_err());
    }

    #[test]
    fn tray_item_selection_and_updates_route_through_ecs() {
        let config =
            TrayConfig::new("Sample App").with_icon(TrayIconData::from_png(sample_png()), true);

        let mut app = App::new();
        app.add_plugins((MenuPlugin, TrayPlugin::new(config)))
            .init_resource::<RecordedSelections>()
            .add_systems(
                Startup,
                (|mut commands: Commands| {
                    commands.spawn(TrayItem::new("toggle", "Close Window", true, 0));
                    commands.spawn(TrayItem::new("quit", "Quit", true, 1).with_separator_before());
                })
                .before(TraySet::Setup),
            )
            .add_systems(
                Update,
                record_selections
                    .in_set(MenuSet::Dispatch)
                    .after(TraySet::Dispatch),
            );

        app.update();

        let toggle_native_id = {
            let mut query = app.world_mut().query::<(&Entry, &TrayItem)>();
            query
                .iter(app.world())
                .find_map(|(entry, item)| (item.id == "toggle").then(|| entry.id.clone().unwrap()))
                .expect("toggle tray item entity exists")
        };

        app.world().resource::<EventSender>().send(toggle_native_id);
        app.world_mut()
            .resource_mut::<Messages<TrayItemUpdate>>()
            .write(TrayItemUpdate {
                id: "toggle".into(),
                label: Some("Open Window".into()),
                enabled: Some(false),
            });

        app.update();

        assert_eq!(
            app.world().resource::<RecordedSelections>().0,
            vec!["toggle".to_string()]
        );
        let mut query = app.world_mut().query::<&TrayItem>();
        let toggle = query
            .iter(app.world())
            .find(|item| item.id == "toggle")
            .expect("toggle tray item remains");
        assert_eq!(toggle.label, "Open Window");
        assert!(!toggle.enabled);
    }
}
