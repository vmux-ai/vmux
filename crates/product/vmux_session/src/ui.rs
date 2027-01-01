#![allow(non_snake_case)]

use self::agent::DetailsToggle;
use self::approval::ChatApprovalDock;
use self::composer::ChatDock;
use self::keys::use_chat_keys;
use self::state::use_chat;
use self::transcript::ChatTranscript;
use dioxus::prelude::*;
use vmux_api::input::KeyStroke;
use vmux_api::mcp::McpServersUiState;
use vmux_api::session::SessionRouteUrl;
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use vmux_ui::components::empty_state::SkeletonRows;
use vmux_ui::components::notice_banner::{NoticeBanner, NoticeTone};
use vmux_ui::dom::{DocumentSelection, DomSelection};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{KeyClaimed, UiStateBinding, use_theme, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::navigation::PageNavigation;
use vmux_ui::prompt_recall::PromptHistoryDirection;

pub use manager::SessionCollection;

mod activity;
mod conversation;
mod format;

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::ChatUiState, crate::state::SessionCatalogUiState, crate::state::SessionDetailUiState, crate::onboarding::OnboardingUiState, crate::onboarding::KeyEntryUiState, vmux_api::input::KeyClaimsUiState, vmux_api::mcp::McpServersUiState],
    subtree,
    dom_group = "agent-conversation",
    preserve_title,
    no_favicon,
    document_url = "vmux://start/",
    takes = vmux_ecs::PageMetadata
)]
pub(crate) struct ChatPage;

#[cfg(feature = "host")]
#[vmux_page::page(
    page = "agent-onboarding",
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::ChatUiState, crate::state::SessionCatalogUiState, crate::state::SessionDetailUiState, crate::onboarding::OnboardingUiState, crate::onboarding::KeyEntryUiState, vmux_api::input::KeyClaimsUiState, vmux_api::mcp::McpServersUiState],
    document_url = "vmux://start/",
    dom_group = "agent-conversation",
    preserve_title,
    no_favicon,
    takes = vmux_ecs::PageMetadata
)]
pub(crate) struct AgentOnboardingPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    use_ui_state::<McpServersUiState>();
    use_ui_state::<crate::state::ChatUiState>();
    use_ui_state::<crate::state::SessionCatalogUiState>();
    use_ui_state::<crate::state::SessionDetailUiState>();
    use_ui_state::<crate::onboarding::OnboardingUiState>();
    use_ui_state::<crate::onboarding::KeyEntryUiState>();
    let details_open = use_signal(|| false);
    let onboarding = use_context::<UiStateBinding<crate::onboarding::OnboardingUiState>>();
    let route = try_consume_context::<vmux_ecs::PageMetadata>()
        .and_then(|metadata| vmux_session::Route::try_from(metadata.url.as_str()).ok());
    match route {
        Some(vmux_session::Route::Manager) => rsx! { manager::SessionsManager {} },
        Some(vmux_session::Route::Provider { kind, sid }) => rsx! { PendingSession { kind, sid } },
        Some(vmux_session::Route::Setup) => {
            let session_id = onboarding.state.read().session_id.clone();
            if session_id.is_empty() {
                rsx! { onboarding::Onboarding {} }
            } else {
                rsx! { SessionDetail { key: "{session_id}", session_id, details_open } }
            }
        }
        Some(vmux_session::Route::Session(id)) => {
            let session_id = id.0;
            rsx! { SessionDetail { key: "{session_id}", session_id, details_open } }
        }
        None => rsx! { SessionDetail { session_id: String::new(), details_open } },
    }
}

#[component]
fn PendingSession(kind: String, sid: String) -> Element {
    let detail = use_context::<UiStateBinding<crate::state::SessionDetailUiState>>();
    let failed = detail
        .state
        .read()
        .pending_provider
        .as_ref()
        .is_some_and(|provider| provider.kind == kind && provider.sid == sid && provider.failed);
    rsx! {
        main { class: "session-chat-page flex h-dvh flex-col overflow-hidden bg-background text-foreground",
            div { class: "mx-auto w-full max-w-3xl px-3 pt-3 sm:px-4 md:px-6",
                if failed {
                    NoticeBanner {
                        tone: NoticeTone::Warning,
                        title: translate("sessions-history-unavailable"),
                        action_label: Some(translate("sessions-title")),
                        on_action: move |_| {
                            let () = PageNavigation::from(String::from(SessionRouteUrl(
                                &vmux_session::Route::Manager,
                                "vmux",
                            )))
                            .into();
                        },
                    }
                } else {
                    transcript::TranscriptSkeleton {}
                }
            }
        }
    }
}

#[component]
fn SessionDetail(session_id: String, mut details_open: Signal<bool>) -> Element {
    let chat = use_chat(session_id.clone());
    let detail = use_context::<UiStateBinding<crate::state::SessionDetailUiState>>();
    let keys = use_chat_keys(chat);
    use_context_provider(|| keys);
    let accent_color = chat.snapshot.value.read().accent_color.clone();
    let details = {
        let state = detail.state.read();
        state
            .session
            .as_ref()
            .filter(|session| session.id == session_id)
            .map(|session| {
                (
                    session.clone(),
                    state.repository.clone(),
                    state.stages.clone(),
                    state.plan.clone(),
                )
            })
    };
    let details_available = details.is_some();
    let plan_summary = details
        .as_ref()
        .and_then(|(session, _, _, _)| session.plan_summary.clone());

    rsx! {
        surface::Page {
            accent: accent_color,
            setup: (chat.setup_pending)(),
            on_keydown: move |event: KeyboardEvent| {
                if keys.claim.resolves {
                    let _ = KeyClaimed::from((&keys.claim, &event, |stroke: KeyStroke| {
                        let copies = stroke.mods.ctrl
                            && !stroke.mods.alt
                            && !stroke.mods.super_key
                            && stroke.code == "KeyC";
                        if copies {
                            return bool::from(DocumentSelection);
                        }
                        let moves_caret = !(stroke.mods.super_key || stroke.mods.alt)
                            && match stroke.code.as_str() {
                                "ArrowUp" | "ArrowDown" => !stroke.mods.ctrl,
                                "KeyN" | "KeyP" => stroke.mods.ctrl,
                                _ => false,
                            };
                        if !moves_caret || chat.selector.read().active.is_some() {
                            return false;
                        }
                        let draft = chat.root.read().composer_draft.clone();
                        let DomSelection { start, end } = DomSelection::from(PROMPT_INPUT_ID);
                        PromptHistoryDirection::try_from((
                            stroke.key.as_str(),
                            stroke.mods.ctrl,
                            draft.as_str(),
                            start,
                            end,
                        ))
                        .is_err()
                    }));
                }
                if event.default_action_enabled() && !(chat.in_use)() && !(chat.setup_pending)() {
                    let modifiers = event.modifiers();
                    if !(modifiers.meta() || modifiers.ctrl() || modifiers.alt()) {
                        let key = event.key().to_string();
                        let mut updated = chat.root.read().composer_draft.clone();
                        let handled = match key.as_str() {
                            "Backspace" => {
                                updated.pop();
                                true
                            }
                            "Delete" => true,
                            _ if key.chars().count() == 1 => {
                                updated.push_str(&key);
                                true
                            }
                            _ => false,
                        };
                        if handled {
                            event.prevent_default();
                            chat.edit_draft.call(updated);
                            () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
                        }
                    }
                }
            },
            if !(chat.setup_pending)() { DetailsToggle {
                details_available,
                details_open: details_open(),
                plan_summary,
                on_details_toggle: move |_| details_open.set(!details_open()),
            } }
            div { class: "flex min-h-0 flex-1 overflow-hidden",
                section { class: "relative flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden",
                    ChatTranscript { chat, reserve_details_toggle: !details_open() }
                    div {
                        class: "relative isolate z-20 -mt-8 before:pointer-events-none before:absolute before:inset-x-0 before:-top-12 before:bottom-0 before:-z-10 before:bg-[linear-gradient(to_bottom,transparent,var(--background)_3rem)]",
                        ChatApprovalDock { chat }
                        ChatDock { chat }
                    }
                }
                div {
                    class: if details_open() {
                        "visible absolute inset-y-0 right-0 z-40 flex h-full min-h-0 w-[min(19rem,100%)] shrink-0 overflow-hidden bg-background opacity-100 transition-[width,opacity,transform,visibility] duration-200 ease-out motion-reduce:transition-none lg:static lg:w-[19rem] lg:translate-x-0"
                    } else {
                        "invisible pointer-events-none absolute inset-y-0 right-0 z-40 flex h-full min-h-0 w-[min(19rem,100%)] shrink-0 translate-x-full overflow-hidden bg-background opacity-0 transition-[width,opacity,transform,visibility] duration-200 ease-out motion-reduce:transition-none lg:static lg:w-0 lg:translate-x-3"
                    },
                    aria_hidden: (!details_open()).to_string(),
                    if let Some((session, repository, stages, plan)) = details {
                        manager::SessionMetaPanel { session, repository, stages, plan }
                    } else if details_open() {
                        SkeletonRows {
                            count: 3,
                            row_height: 52,
                            show_trailing: false,
                            class: "w-[19rem] p-4".to_string(),
                        }
                    }
                }
            }
        }
    }
}

pub mod agent;
pub mod approval;
mod authentication;
pub mod composer;
mod error;
mod item;
mod keys;
mod manager;
mod manager_controller;
mod manager_model;
mod onboarding;
mod scroll;
mod setup;
mod state;
mod surface;
mod transcript;

#[derive(Clone, Copy)]
pub(super) struct FilePlacement(pub(super) Signal<f64>);

impl Default for FilePlacement {
    fn default() -> Self {
        let placement = Self(use_signal(|| 0.0));
        use_context_provider(|| placement)
    }
}

#[cfg(all(test, feature = "host"))]
mod page_routing_tests {
    #[test]
    fn setup_and_connected_conversations_preserve_the_same_document_and_dom() {
        let setup = super::AgentOnboardingPage::page();
        let session = super::ChatPage::page();
        assert!(vmux_page::DomPreserved::from((setup, session)).0);
        assert!(vmux_page::DomPreserved::from((session, setup)).0);
    }
}
