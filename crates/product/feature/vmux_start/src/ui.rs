#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::composer::PromptComposer;
use vmux_ui::components::manager::ManagerPage;
use vmux_ui::components::message::{MessageFrame, WelcomeLayout};
use vmux_ui::components::progress::TaskSteps;
use vmux_ui::components::prompt::PromptConfirmation;

use vmux_ui::hooks::use_theme;
use vmux_ui::i18n::translate;

use vmux_command::{CommandBarUi, CommandPalette, CommandPaletteSurface};

#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, vmux_api::command_bar::CommandBarUiState, vmux_api::input::KeyClaimsUiState, vmux_api::session::SetupReadinessUiState]
)]
pub(crate) struct StartPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let state: Signal<vmux_api::command_bar::CommandBarUiState> = CommandBarUi::use_state();
    let readiness =
        vmux_ui::hooks::use_ui_state::<vmux_api::session::SetupReadinessUiState>().state;
    let composer = state.read().palette.projection.composer.clone();
    let setup = readiness.read().pending || composer.agent_url.is_empty();
    let offline_only = composer.offline_only;
    let space_id = composer.space_id.clone();
    let agent_url = (!composer.agent_url.is_empty()).then_some(composer.agent_url.clone());

    rsx! {
        document::Title { "Any prompt. Anything, done." }
        document::Meta { name: "description", content: "Any prompt. Anything, done." }
        ManagerPage {
            div {
                class: "flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain bg-background px-4 py-6 text-foreground sm:px-8 sm:py-8",
                div { class: if setup { "m-auto flex w-full max-w-3xl flex-col gap-3" } else { "m-auto flex w-full max-w-2xl flex-col gap-3" },
                    if setup {
                        SetupWelcome {}
                    } else {
                    div { class: "flex items-start justify-between gap-3 px-1 text-left",
                        div { class: "flex flex-col items-start gap-1",
                            h1 { class: "text-2xl font-semibold tracking-tight text-foreground", "vmux" }
                            p { class: "text-ui text-muted-foreground", {translate("start-tagline")} }
                        }
                        if !space_id.is_empty() {
                            button {
                                r#type: "button",
                                class: if offline_only {
                                    "mt-1 inline-flex shrink-0 items-center gap-1.5 rounded-full border border-border-strong bg-popover px-2.5 py-1 text-ui-xs font-medium text-foreground shadow-xs transition-colors hover:bg-card"
                                } else {
                                    "mt-1 inline-flex shrink-0 items-center gap-1.5 rounded-full border border-border bg-card px-2.5 py-1 text-ui-xs font-medium text-muted-foreground shadow-xs transition-colors hover:border-control-border-hover hover:bg-popover hover:text-foreground"
                                },
                                title: translate("space-offline-hint"),
                                aria_pressed: offline_only,
                                onclick: move |_| {
                                    let _ = vmux_ui::hooks::send(&vmux_api::space::SpaceOfflineModeRequest {
                                        space_id: space_id.clone(),
                                        offline_only: !offline_only,
                                    });
                                },
                                vmux_ui::icon::LineIconView {
                                    icon: if offline_only {
                                        vmux_ui::icon::LineIcon::ShieldCheck
                                    } else {
                                        vmux_ui::icon::LineIcon::Shield
                                    },
                                    class: "size-3.5 shrink-0".to_string(),
                                }
                                span {
                                    if offline_only {
                                        {translate("space-offline-badge")}
                                    } else {
                                        {translate("space-offline-toggle")}
                                    }
                                }
                            }
                        }
                    }
                    div { class: "relative w-full",
                        CommandPalette {
                            state,
                            surface: CommandPaletteSurface::Start,
                            on_close: move |_| {},
                            on_activity: move |_| {},
                        }
                    }
                    vmux_ui::components::starter_prompts::StarterPrompts {
                        on_choose: move |text| {
                            let _ = vmux_ui::hooks::send(&vmux_api::command_bar::PromptRequest {
                                text,
                                target_url: agent_url.clone(),
                                attachments: Vec::new(),
                            });
                        },
                    }
                    }
                }
            }
        }
    }
}

#[component]
fn SetupWelcome() -> Element {
    rsx! {
        div {
            class: "flex h-[var(--vmux-welcome-height)] w-full flex-col gap-[var(--vmux-welcome-gap)]",
            style: WelcomeLayout::style(),
            div { class: "h-[var(--vmux-welcome-guide-height)] shrink-0",
                MessageFrame {
                    name: translate("onboarding-guide"),
                    seed: "vmux-setup-agent".to_string(),
                    p { class: "text-sm leading-relaxed", {translate("onboarding-start-description")} }
                    TaskSteps { steps: vec![translate("onboarding-checklist-select"), translate("onboarding-checklist-install"), translate("onboarding-checklist-connect")] }
                }
            }
            div { class: "h-[var(--vmux-welcome-composer-height)] shrink-0",
                PromptComposer {
                    shared_transition: true, input_disabled: true, caret_visible: false,
                    value: String::new(), placeholder: translate("onboarding-composer-wait"),
                    accent_color: "var(--primary)".to_string(), accent_gradient: String::new(),
                    footer: Some(rsx! {}),
                    action: Some(rsx! { PromptConfirmation {
                        sender: true,
                            confirm_label: translate("common-continue"),
                        on_confirm: move |_| {
                            let _ = vmux_ui::hooks::send(&vmux_api::command_bar::OpenRequest { value: "vmux://start/onboarding/agent".to_string(), open: Some(vmux_api::open_target::OpenTarget::InPlace) });
                        },
                    } }),
                    action_title: translate("common-continue"), action_enabled: true,
                    on_input: move |_| {}, on_keydown: move |_| {}, on_paste: move |_| {},
                    on_attach: move |_| {}, on_remove_attachment: move |_| {}, on_action: move |_| {},
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};
    use std::{cell::RefCell, rc::Rc};
    use vmux_api::{BinEvent, command_bar::OpenRequest};
    use vmux_ui::hooks::EventListenerError;
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    #[derive(Default)]
    struct Host(RefCell<Vec<OpenRequest>>);

    impl PageHost for Host {
        fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
            assert_eq!(id, OpenRequest::id());
            self.0
                .borrow_mut()
                .push(rkyv::from_bytes::<OpenRequest, rkyv::rancor::Error>(bytes).unwrap());
            Ok(())
        }

        fn listen(&self, _: &str, _: BytesListener) -> Result<(), EventListenerError> {
            Ok(())
        }
    }

    #[test]
    fn start_opens_the_setup_conversation_without_submitting_a_work_prompt() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let host = Rc::new(Host::default());
        let mut dom = VirtualDom::new(SetupWelcome);
        dom.provide_root_context(HostBinding(host.clone()));
        let initial = dom.rebuild_to_vec();
        assert!(host.0.borrow().is_empty());
        let html = dioxus_ssr::render(&dom);
        let input = html
            .split("<textarea")
            .nth(1)
            .expect("normal composer input")
            .split('>')
            .next()
            .unwrap();
        assert!(input.contains(" disabled"));
        for prompt in vmux_ui::components::starter_prompts::StarterPrompt::all() {
            assert!(!html.contains(&prompt.text()));
        }
        let label = translate("common-continue");
        let start = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-label",
                    value: AttributeValue::Text(value),
                    id,
                    ..
                } if value == &label => Some(*id),
                _ => None,
            })
            .expect("Start must be available on the welcome screen");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            start,
        );
        dom.render_immediate_to_vec();
        let requests = host.0.borrow();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].value, "vmux://start/onboarding/agent");
        assert_eq!(
            requests[0].open,
            Some(vmux_api::open_target::OpenTarget::InPlace)
        );
    }
}
