use dioxus::prelude::*;

use crate::{ClipboardOperation, HardwareButton, KeyModifiers, Touch};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Callbacks {
    pub on_touch: EventHandler<Touch>,
    pub on_input_text: EventHandler<String>,
    pub on_input_key: EventHandler<u16>,
    pub on_input_modified_key: EventHandler<(u16, KeyModifiers)>,
    pub on_hardware_button: EventHandler<HardwareButton>,
    pub on_clipboard: EventHandler<ClipboardOperation>,
    pub on_software_keyboard: EventHandler<()>,
    pub on_record_toggle: EventHandler<()>,
    pub on_save_baseline: EventHandler<()>,
    pub on_visual_diff: EventHandler<()>,
    pub on_toggle_logs: EventHandler<()>,
    pub on_logs_filter: EventHandler<String>,
    pub on_logs_refresh: EventHandler<()>,
    pub on_logs_clear: EventHandler<()>,
}
