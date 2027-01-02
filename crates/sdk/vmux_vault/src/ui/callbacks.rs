use dioxus::prelude::*;

use crate::state::{ConnectionProvider, Destination};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Callbacks {
    pub on_sync: EventHandler<()>,
    pub on_select_provider: EventHandler<ConnectionProvider>,
    pub on_select_destination: EventHandler<Destination>,
    pub on_select_owner: EventHandler<String>,
    pub on_repository_name: EventHandler<String>,
    pub on_select_repository: EventHandler<String>,
    pub on_privacy: EventHandler<bool>,
    pub on_workflow_create: EventHandler<()>,
    pub on_workflow_connect: EventHandler<()>,
    pub on_generate_recovery_key: EventHandler<()>,
    pub on_recovery_confirmation: EventHandler<String>,
    pub on_recovery_input: EventHandler<String>,
}
