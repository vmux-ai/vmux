use dioxus::prelude::*;

use crate::ArgsPatch;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Callbacks {
    pub on_navigate: EventHandler<(String, MouseEvent)>,
    pub on_disabled: EventHandler<bool>,
    pub on_text: EventHandler<(u64, String)>,
    pub on_checked: EventHandler<(u64, bool)>,
    pub on_choice: EventHandler<(u64, String)>,
    pub on_dialog: EventHandler<(u64, bool)>,
    pub on_progress: EventHandler<(u64, f64)>,
    pub on_click: EventHandler<(u64, String)>,
    pub on_reset: EventHandler<()>,
    pub on_menu: EventHandler<(u64, String)>,
    pub on_cursor: EventHandler<(u64, usize)>,
    pub on_agent: EventHandler<(u64, String)>,
    pub on_model: EventHandler<(u64, String)>,
    pub on_effort: EventHandler<(u64, String)>,
    pub on_permission: EventHandler<(u64, String)>,
    pub on_project: EventHandler<(u64, String)>,
    pub on_branch: EventHandler<(u64, String)>,
    pub on_submit: EventHandler<u64>,
    pub on_stop: EventHandler<u64>,
    pub on_attach: EventHandler<u64>,
    pub on_remove_attachment: EventHandler<(u64, usize)>,
    pub on_paste: EventHandler<u64>,
    pub on_status: EventHandler<(u64, String)>,
    pub on_configure: EventHandler<(u64, ArgsPatch)>,
    pub on_preset: EventHandler<(u64, usize)>,
    pub on_sidebar_filter: EventHandler<String>,
    pub on_icon_filter: EventHandler<String>,
    pub on_icon_size: EventHandler<u16>,
}
