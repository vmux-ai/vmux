use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_api::input::{KeyClaimsUiState, KeyContextRequest, KeyStroke};
use vmux_ecs::page::HostedUiPlugin;
use vmux_ui::components::page_address::{PageToolbar, ToolbarControl};
use vmux_ui::dom::DocumentSelection;
use vmux_ui::hooks::{
    ClaimedCommand, KeyClaimed, Unclaimed, send, use_key_claim, use_theme, use_ui_state,
};
use vmux_ui::i18n::translate;
use vmux_ui::theme::ThemeUiState;
use vmux_vault::ui::{Callbacks, Page};
use vmux_vault::{ConnectionProvider, Destination, Session, SessionState};

use bridge::VaultEventBridgePlugin;
use contract::{
    VaultDestinationSelectRequest, VaultGenerateRecoveryKeyRequest, VaultOwnerSelectRequest,
    VaultPrivacyRequest, VaultProviderSelectRequest, VaultRecoveryConfirmationRequest,
    VaultRecoveryInputRequest, VaultRefreshRequest, VaultRepositoryNameRequest,
    VaultRepositorySelectRequest, VaultSyncRequest, VaultUiState, VaultWorkflowConnectRequest,
    VaultWorkflowCreateRequest,
};

mod bridge;
mod contract;
#[cfg(test)]
mod tests;

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "vault",
    component = VaultPageView,
    states = [
        PageAddressUiState,
        ThemeUiState,
        VaultUiState,
        KeyClaimsUiState
    ],
    subtree
)]
pub(crate) struct VaultPage;

pub(crate) struct VaultPagePlugin;

impl Plugin for VaultPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            VaultPage::plugin(),
            HostedUiPlugin::<Session>::new(VaultPage::manifest()),
            VaultEventBridgePlugin,
        ));
    }
}

#[component]
fn VaultPageView() -> Element {
    use_theme();
    let state = use_ui_state::<VaultUiState>().state;
    let keys = use_key_claim(Unclaimed::Forwards, move || {
        vec!["page == vault".to_string()]
    });
    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });

    let current = state();
    let snapshot = SessionState::from(&current);
    let callbacks = Callbacks {
        on_sync: EventHandler::new(move |()| {
            let _ = send(&VaultSyncRequest);
        }),
        on_select_provider: EventHandler::new(move |provider: ConnectionProvider| {
            let _ = send(&VaultProviderSelectRequest { provider });
        }),
        on_select_destination: EventHandler::new(move |destination: Destination| {
            let _ = send(&VaultDestinationSelectRequest { destination });
        }),
        on_select_owner: EventHandler::new(move |owner: String| {
            let _ = send(&VaultOwnerSelectRequest { owner });
        }),
        on_repository_name: EventHandler::new(move |name: String| {
            let _ = send(&VaultRepositoryNameRequest { name });
        }),
        on_select_repository: EventHandler::new(move |repository: String| {
            let _ = send(&VaultRepositorySelectRequest { repository });
        }),
        on_privacy: EventHandler::new(move |private: bool| {
            let _ = send(&VaultPrivacyRequest { private });
        }),
        on_workflow_create: EventHandler::new(move |()| {
            let _ = send(&VaultWorkflowCreateRequest);
        }),
        on_workflow_connect: EventHandler::new(move |()| {
            let _ = send(&VaultWorkflowConnectRequest);
        }),
        on_generate_recovery_key: EventHandler::new(move |()| {
            let _ = send(&VaultGenerateRecoveryKeyRequest);
        }),
        on_recovery_confirmation: EventHandler::new(move |value: String| {
            let _ = send(&VaultRecoveryConfirmationRequest { value });
        }),
        on_recovery_input: EventHandler::new(move |value: String| {
            let _ = send(&VaultRecoveryInputRequest { value });
        }),
    };

    rsx! {
        Page {
            state: snapshot,
            callbacks,
            toolbar: Some(rsx! {
                PageToolbar {
                    controls: vec![ToolbarControl::from((translate("common-refresh"), move |_| {
                        let _ = send(&VaultRefreshRequest { load_repositories: false });
                    }))],
                }
            }),
            onkeydown: move |event: KeyboardEvent| {
                let claimed = ClaimedCommand::from((&keys, &event)).0.is_some();
                let _ = KeyClaimed::from((&keys, &event, |stroke: KeyStroke| {
                    if stroke.repeat {
                        return true;
                    }
                    if stroke.mods.ctrl
                        && !stroke.mods.alt
                        && !stroke.mods.super_key
                        && stroke.code == "KeyC"
                        && bool::from(DocumentSelection)
                    {
                        return true;
                    }
                    (stroke.mods.super_key || stroke.mods.alt) && !claimed
                }));
            },
        }
    }
}
