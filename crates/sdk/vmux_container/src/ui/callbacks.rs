use dioxus::prelude::EventHandler;

use crate::ChangeOperation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Routes {
    pub vm: &'static str,
    pub docker: &'static str,
    pub containers: &'static str,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Callbacks {
    pub on_start_engine: EventHandler<()>,
    pub on_stop_engine: EventHandler<()>,
    pub on_refresh_engine_logs: EventHandler<()>,
    pub on_save_settings: EventHandler<(String, u8, u32)>,
    pub on_inspect: EventHandler<(String, bool)>,
    pub on_container_operation: EventHandler<(Vec<String>, ChangeOperation)>,
    pub on_log_filter: EventHandler<String>,
    pub on_navigate: EventHandler<String>,
    pub on_open_external: EventHandler<String>,
    pub on_prompt: EventHandler<String>,
}
