use std::collections::HashMap;

#[cfg(target_os = "macos")]
use objc2_foundation::MainThreadMarker;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use vmux_menu::EventSender;

use crate::{TrayConfig, TrayIconData, TrayItem};

const TRAY_ICON_SIZE: u32 = 16;

pub(crate) struct DecodedIcon {
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

pub(crate) fn decode_rgba(data: &TrayIconData) -> Result<DecodedIcon, String> {
    if !data.png.is_empty() {
        let image = image::load_from_memory_with_format(&data.png, image::ImageFormat::Png)
            .map_err(|error| error.to_string())?;
        let rgba = image
            .resize_exact(
                TRAY_ICON_SIZE,
                TRAY_ICON_SIZE,
                image::imageops::FilterType::Lanczos3,
            )
            .into_rgba8();
        return Ok(DecodedIcon {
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
    Ok(DecodedIcon {
        rgba: data.rgba.clone(),
        width: data.width,
        height: data.height,
    })
}

struct TrayHandle {
    tray: TrayIcon,
    items: HashMap<String, MenuItem>,
}

#[derive(Default)]
pub(crate) struct TrayRuntime {
    handle: Option<TrayHandle>,
    handler_installed: bool,
}

impl TrayRuntime {
    fn available() -> bool {
        #[cfg(target_os = "macos")]
        {
            MainThreadMarker::new().is_some()
        }
        #[cfg(target_os = "linux")]
        {
            gtk::is_initialized()
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            true
        }
    }

    fn native_id(id: &str) -> String {
        format!("vmux_tray_{id}")
    }

    fn build_icon(data: &TrayIconData) -> Result<Icon, String> {
        let decoded = decode_rgba(data)?;
        Icon::from_rgba(decoded.rgba, decoded.width, decoded.height)
            .map_err(|error| error.to_string())
    }

    fn ensure_handler(&mut self, sender: &EventSender) {
        if self.handler_installed || !Self::available() {
            return;
        }
        let sender = sender.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            sender.send(event.id.0);
        }));
        self.handler_installed = true;
    }

    pub(crate) fn install(
        &mut self,
        config: &TrayConfig,
        specs: &[&TrayItem],
        sender: &EventSender,
    ) -> Result<Vec<String>, String> {
        let bindings = specs
            .iter()
            .map(|spec| Self::native_id(&spec.id))
            .collect::<Vec<_>>();
        if !Self::available() {
            return Ok(bindings);
        }
        self.ensure_handler(sender);

        let menu = Menu::new();
        let mut items = HashMap::with_capacity(specs.len());
        for (spec, native_id) in specs.iter().zip(&bindings) {
            if spec.separator_before {
                menu.append(&PredefinedMenuItem::separator())
                    .map_err(|error| error.to_string())?;
            }
            let item = MenuItem::with_id(native_id.clone(), &spec.label, spec.enabled, None);
            menu.append(&item).map_err(|error| error.to_string())?;
            items.insert(spec.id.clone(), item);
        }

        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(&config.tooltip)
            .with_icon_as_template(config.icon_as_template);
        if !config.icon.is_empty() {
            builder = builder.with_icon(Self::build_icon(&config.icon)?);
        }
        let tray = builder.build().map_err(|error| error.to_string())?;
        self.handle = Some(TrayHandle { tray, items });
        Ok(bindings)
    }

    pub(crate) fn update_item(&self, id: &str, label: Option<&str>, enabled: Option<bool>) {
        let Some(handle) = &self.handle else {
            return;
        };
        let Some(item) = handle.items.get(id) else {
            return;
        };
        if let Some(label) = label {
            item.set_text(label);
        }
        if let Some(enabled) = enabled {
            item.set_enabled(enabled);
        }
    }

    pub(crate) fn update_icon(&self, data: &TrayIconData, as_template: bool) -> Result<(), String> {
        let Some(handle) = &self.handle else {
            return Ok(());
        };
        let icon = Self::build_icon(data)?;
        #[cfg(target_os = "macos")]
        {
            handle
                .tray
                .set_icon_with_as_template(Some(icon), as_template)
                .map_err(|error| error.to_string())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = as_template;
            handle
                .tray
                .set_icon(Some(icon))
                .map_err(|error| error.to_string())
        }
    }
}
