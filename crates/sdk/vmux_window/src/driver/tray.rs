use std::collections::HashMap;

#[cfg(target_os = "macos")]
use objc2_foundation::MainThreadMarker;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use vmux_menu::{EventDispatch, EventSender};

use crate::tray::{TrayConfig, TrayIconData, TrayItem};

const TRAY_ICON_SIZE: u32 = 16;

pub(crate) struct DecodedIcon {
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

pub(crate) struct TrayHandle {
    tray: TrayIcon,
    items: HashMap<String, MenuItem>,
}

#[derive(Default)]
pub(crate) struct TrayRuntime {
    pub(crate) handle: Option<TrayHandle>,
    pub(crate) handler_installed: bool,
}

pub(crate) struct TrayDriver;

impl TrayDriver {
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

    pub(crate) fn install_tray(
        runtime: &mut TrayRuntime,
        config: &TrayConfig,
        specs: &[&TrayItem],
        sender: &EventSender,
    ) -> Result<Vec<String>, String> {
        let bindings = specs
            .iter()
            .map(|spec| TrayRuntime::native_id(&spec.id))
            .collect::<Vec<_>>();
        if !runtime.available() {
            return Ok(bindings);
        }
        if !runtime.handler_installed {
            let sender = sender.clone();
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                EventDispatch(&sender).send(event.id.0);
            }));
            runtime.handler_installed = true;
        }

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
        if let Some(title) = &config.title {
            builder = builder.with_title(title);
        }
        if !config.icon.is_empty() {
            builder = builder.with_icon(TrayRuntime::build_icon(&config.icon)?);
        }
        let tray = builder.build().map_err(|error| error.to_string())?;
        runtime.handle = Some(TrayHandle { tray, items });
        Ok(bindings)
    }
}

impl TrayRuntime {
    fn available(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            MainThreadMarker::new().is_some()
        }
        #[cfg(target_os = "linux")]
        {
            if gtk::is_initialized() {
                true
            } else {
                gtk::gdk::set_allowed_backends("x11");
                gtk::init().is_ok()
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            true
        }
    }

    pub(crate) fn pump_events(&self) {
        #[cfg(target_os = "linux")]
        if self.handle.is_some() {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
        }
    }

    fn native_id(id: &str) -> String {
        format!("vmux_tray_{id}")
    }

    fn build_icon(data: &TrayIconData) -> Result<Icon, String> {
        let decoded = TrayDriver::decode_rgba(data)?;
        Icon::from_rgba(decoded.rgba, decoded.width, decoded.height)
            .map_err(|error| error.to_string())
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
