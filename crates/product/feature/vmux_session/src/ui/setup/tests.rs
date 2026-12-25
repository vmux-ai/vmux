use super::*;
use crate::event::ChatSnapshot;
use crate::state::ChatUiState;
use dioxus::core::{AttributeValue, Mutation, VirtualDom};
use dioxus_html::{
    Code, EventData, Location, Modifiers, SerializedFormData, SerializedHtmlEventConverter,
    SerializedKeyboardData, SerializedMouseData,
};
use std::{cell::RefCell, rc::Rc};
use vmux_api::BinEvent;
use vmux_ui::transport::{HostBinding, PageHost};

struct Notice<'a>(&'a str);

impl<'a> Notice<'a> {
    fn of(html: &'a str) -> Self {
        for node in html.split('<') {
            let Some(attributes) = node.strip_prefix("div ") else {
                continue;
            };
            let attributes = attributes.split('>').next().unwrap();
            if attributes.contains(" aria-hidden=") {
                return Self(attributes);
            }
        }
        panic!("the notice must expose its interaction state");
    }

    fn hidden(&self) -> bool {
        self.0.contains("aria-hidden=\"true\"") && self.0.contains(" inert")
    }
}

#[derive(Default)]
struct Dom {
    inert: std::collections::HashSet<dioxus::core::ElementId>,
}

impl Dom {
    fn apply(&mut self, edits: &[Mutation]) {
        for edit in edits {
            if let Mutation::SetAttribute {
                name: "inert",
                value,
                id,
                ..
            } = edit
            {
                if matches!(value, AttributeValue::None) {
                    self.inert.remove(id);
                } else {
                    self.inert.insert(*id);
                }
            }
        }
    }

    fn blocked(&self) -> bool {
        !self.inert.is_empty()
    }
}

#[derive(Default)]
struct Host(RefCell<Vec<String>>);

impl Host {
    fn binding(self: &Rc<Self>) -> HostBinding {
        let host = Rc::clone(self);
        HostBinding::new(PageHost {
            send: Box::new(move |id, bytes| {
                if id == ChatAuthenticate::id() {
                    let request =
                        rkyv::from_bytes::<ChatAuthenticate, rkyv::rancor::Error>(bytes).unwrap();
                    host.0.borrow_mut().push(request.method_id);
                } else if id == ChatSaveKey::id() {
                    let request =
                        rkyv::from_bytes::<ChatSaveKey, rkyv::rancor::Error>(bytes).unwrap();
                    assert_eq!(request.key.expose(), "private-test-api-key");
                    host.0.borrow_mut().push("key".into());
                } else if id == crate::event::ChatSubmit::id()
                    || id == crate::event::ChatDraftChanged::id()
                {
                    panic!("credential input must not enter the chat draft or prompt path");
                } else if id == crate::event::ChatRetrySession::id() {
                    host.0.borrow_mut().push("retry".into());
                } else if id == crate::event::ChatStop::id() {
                    host.0.borrow_mut().push("stop".into());
                } else if id == ChatCancelSetup::id() {
                    host.0.borrow_mut().push("cancel".into());
                } else if id == OnboardingChooseAgent::id() {
                    host.0.borrow_mut().push("choose-agent".into());
                } else if id == vmux_api::command_bar::OpenRequest::id() {
                    let request = rkyv::from_bytes::<
                        vmux_api::command_bar::OpenRequest,
                        rkyv::rancor::Error,
                    >(bytes)
                    .unwrap();
                    host.0.borrow_mut().push(request.value);
                }
                Ok(())
            }),
            ..PageHost::default()
        })
    }
}

#[component]
fn Login(
    controls: bool,
    #[props(default)] pending: bool,
    #[props(default = "authentication".to_string())] status: String,
    #[props(default)] key_available: bool,
    #[props(default)] persisted_key_entry: bool,
) -> Element {
    let mut state = vmux_ui::hooks::use_ui_state::<ChatUiState>().state;
    use_hook(move || {
        state.set(ChatUiState {
            snapshot: ChatSnapshot {
                status,
                setup_pending: true,
                agent_id: "mistral-vibe".into(),
                agent_name: "Test ACP".into(),
                header_name: "Test ACP".into(),
                authentication_pending: pending,
                authentication_methods: vec![
                    vmux_api::protocol::AuthenticationMethod {
                        id: "api-key".into(),
                        name: "API Key".into(),
                        description: String::new(),
                    },
                    vmux_api::protocol::AuthenticationMethod {
                        id: "chat-gpt".into(),
                        name: "ChatGPT".into(),
                        description: String::new(),
                    },
                ],
                ..Default::default()
            },
            snapshot_ready: true,
            ..Default::default()
        })
    });
    let mut key_state = vmux_ui::hooks::use_ui_state::<KeyEntryUiState>().state;
    use_hook(move || {
        if key_available {
            key_state.set(KeyEntryUiState {
                key_variable: "OPENAI_API_KEY".into(),
                ..Default::default()
            });
        }
    });
    let mut setup = vmux_ui::hooks::use_ui_state::<OnboardingUiState>().state;
    use_hook(move || {
        if persisted_key_entry {
            setup.set(OnboardingUiState {
                session_id: "login-session".into(),
                key_entry_requested: true,
                ..Default::default()
            });
        }
    });
    let chat = super::super::state::use_chat("login-session".into());
    if controls {
        rsx! { super::super::composer::ChatDock { chat } }
    } else {
        rsx! { super::super::authentication::Authentication { chat } }
    }
}

#[test]
fn active_authentication_suspends_the_password_response_and_keeps_stop_available() {
    let mut dom = VirtualDom::new_with_props(
        Login,
        LoginProps {
            controls: true,
            pending: true,
            status: "authentication".into(),
            key_available: true,
            persisted_key_entry: true,
        },
    );
    dom.provide_root_context(Rc::new(Host::default()).binding());
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains(&translate("common-stop")));
    assert!(!html.contains("type=\"password\""));
}

#[test]
fn persisted_key_entry_reopens_the_password_response_without_authenticating_again() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let host = Rc::new(Host::default());
    let mut dom = VirtualDom::new_with_props(
        Login,
        LoginProps {
            controls: true,
            pending: false,
            status: "authentication".into(),
            key_available: true,
            persisted_key_entry: true,
        },
    );
    dom.provide_root_context(host.binding());
    dom.rebuild_in_place();
    assert!(dioxus_ssr::render(&dom).contains("type=\"password\""));
    assert!(host.0.borrow().is_empty());
}

#[test]
fn authentication_defaults_to_connect_when_a_key_can_also_be_entered() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let host = Rc::new(Host::default());
    let mut dom = VirtualDom::new_with_props(
        Login,
        LoginProps {
            persisted_key_entry: false,
            controls: true,
            pending: false,
            status: "authentication".into(),
            key_available: true,
        },
    );
    dom.provide_root_context(host.binding());
    let initial = dom.rebuild_to_vec();
    let button = initial
        .edits
        .iter()
        .find_map(|mutation| match mutation {
            Mutation::SetAttribute {
                name: "aria-label",
                value: AttributeValue::Text(value),
                id,
                ..
            } if value == &translate("common-continue") => Some(*id),
            _ => None,
        })
        .unwrap();
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        button,
    );
    dom.render_immediate_to_vec();
    assert_eq!(*host.0.borrow(), ["chat-gpt"]);
    assert!(!dioxus_ssr::render(&dom).contains("type=\"password\""));
}

#[test]
fn authentication_is_a_guide_message_and_sign_in_is_a_composer_reply() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let host = Rc::new(Host::default());
    let mut message = VirtualDom::new_with_props(
        Login,
        LoginProps {
            persisted_key_entry: false,
            controls: false,
            pending: false,
            status: "authentication".into(),
            key_available: false,
        },
    );
    message.provide_root_context(host.binding());
    message.rebuild_in_place();
    let html = dioxus_ssr::render(&message);
    assert!(html.contains(&translate("onboarding-auth-question")));
    assert!(!html.contains("role=\"listbox\""));
    assert!(!html.contains("Sign in with browser"));
    let mut composer = VirtualDom::new_with_props(
        Login,
        LoginProps {
            persisted_key_entry: false,
            controls: true,
            pending: false,
            status: "authentication".into(),
            key_available: false,
        },
    );
    composer.provide_root_context(host.binding());
    let initial = composer.rebuild_to_vec();
    let html = dioxus_ssr::render(&composer);
    assert!(!html.contains("role=\"listbox\""));
    assert!(!html.contains("ChatGPT"));
    assert!(!html.contains("API Key"));
    let option = initial
        .edits
        .iter()
        .find_map(|mutation| match mutation {
            Mutation::SetAttribute {
                name: "aria-label",
                value: AttributeValue::Text(value),
                id,
                ..
            } if value == &translate("common-continue") => Some(*id),
            _ => None,
        })
        .expect("the provider sign-in method is selectable in the composer");
    composer.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        option,
    );
    composer.render_immediate_to_vec();
    assert_eq!(*host.0.borrow(), ["chat-gpt"]);
}

#[test]
fn busy_setup_keeps_disabled_composer_with_shared_stop() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    for (status, pending, key_available) in [
        ("preparing", false, false),
        ("installing", false, false),
        ("authentication", true, false),
        ("authentication", true, true),
    ] {
        let host = Rc::new(Host::default());
        let mut dom = VirtualDom::new_with_props(
            Login,
            LoginProps {
                persisted_key_entry: false,
                controls: true,
                pending,
                status: status.into(),
                key_available,
            },
        );
        dom.provide_root_context(host.binding());
        let initial = dom.rebuild_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains(&translate("common-stop")));
        assert!(initial.edits.iter().any(|edit| matches!(edit,
            Mutation::SetAttribute { name: "aria-label" | "title", value: AttributeValue::Text(value), .. } if value == &translate("common-stop"))));
        assert!(!html.contains(&translate("common-retry")));
        let choose_label = format!("aria-label=\"{}\"", translate("composer-choose-agent"));
        for button in html.split("<button").skip(1) {
            let attributes = button.split('>').next().unwrap();
            if attributes.contains(&choose_label) {
                assert!(!attributes.contains(" disabled=") && !attributes.ends_with(" disabled"));
                assert!(!attributes.contains("role=\"checkbox\""));
            }
        }
        if status != "authentication" {
            assert!(!html.contains("role=\"listbox\""));
        }
        assert!(!html.contains("type=\"password\""));
        let field = html
            .split("<textarea")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(field.contains(" disabled"));
        assert!(html.contains("<img") || html.contains("role=\"img\""));
        let stop = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-label",
                    value: AttributeValue::Text(value),
                    id,
                    ..
                } if value == &translate("common-stop") => Some(*id),
                _ => None,
            })
            .expect("busy setup must expose Stop");
        assert!(!initial.edits.iter().any(|edit| matches!(edit,
            Mutation::SetAttribute { name: "disabled", value: AttributeValue::Bool(true), id, .. } if *id == stop)));
        let keyboard = SerializedKeyboardData::new(
            Key::Enter,
            Code::Enter,
            Location::Standard,
            false,
            Modifiers::empty(),
            false,
        );
        dom.runtime().handle_event(
            "keydown",
            Event::new(EventData::Keyboard(keyboard).into_any(), true),
            stop,
        );
        dom.render_immediate_to_vec();
        assert!(host.0.borrow().is_empty());
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            stop,
        );
        dom.render_immediate_to_vec();
        assert_eq!(*host.0.borrow(), ["cancel"]);
    }
}

#[test]
fn api_key_is_an_optional_choice_with_normal_composer_submission() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let host = Rc::new(Host::default());
    let mut dom = VirtualDom::new_with_props(
        Login,
        LoginProps {
            persisted_key_entry: false,
            controls: true,
            pending: false,
            status: "authentication".into(),
            key_available: true,
        },
    );
    dom.provide_root_context(host.binding());
    let initial = dom.rebuild_to_vec();
    let html = dioxus_ssr::render(&dom);
    assert!(!html.contains("type=\"password\""));
    assert!(!html.contains(&translate("onboarding-save-key")));
    let label = translate("onboarding-use-key");
    let choose = initial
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
        .expect("supported API key option must be available");
    dom.runtime().handle_event(
        "change",
        Event::new(
            EventData::Form(SerializedFormData {
                value: "key".into(),
                values: Vec::new(),
                valid: true,
            })
            .into_any(),
            true,
        ),
        choose,
    );
    dom.render_immediate_to_vec();
    assert!(host.0.borrow().is_empty());
    assert!(!dioxus_ssr::render(&dom).contains("type=\"password\""));
    let proceed = initial
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::SetAttribute {
                name: "aria-label",
                value: AttributeValue::Text(value),
                id,
                ..
            } if value == &translate("common-continue") => Some(*id),
            _ => None,
        })
        .unwrap();
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        proceed,
    );
    let fields = dom.render_immediate_to_vec();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("type=\"password\""));
    assert!(html.contains("Esc"));
    assert!(html.contains(&translate("common-cancel")));
    assert!(!html.contains("<textarea"));
    let password = html
        .split("<input")
        .find(|node| {
            node.split('>')
                .next()
                .is_some_and(|attrs| attrs.contains("type=\"password\""))
        })
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(!password.contains(" disabled=") && !password.ends_with(" disabled"));
    assert!(!html.contains(&translate("onboarding-save-key")));
    assert!(host.0.borrow().is_empty());
    let label = translate("onboarding-api-key");
    let input = fields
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
        .expect("selected key mode must expose the password input");
    dom.runtime().handle_event(
        "input",
        Event::new(
            EventData::Form(SerializedFormData {
                value: "private-test-api-key".into(),
                values: Vec::new(),
                valid: true,
            })
            .into_any(),
            true,
        ),
        input,
    );
    dom.render_immediate_to_vec();
    let keyboard = SerializedKeyboardData::new(
        Key::Enter,
        Code::Enter,
        Location::Standard,
        false,
        Modifiers::empty(),
        false,
    );
    dom.runtime().handle_event(
        "keydown",
        Event::new(EventData::Keyboard(keyboard).into_any(), true),
        input,
    );
    dom.render_immediate_to_vec();
    assert_eq!(*host.0.borrow(), ["key"]);
    assert!(!dioxus_ssr::render(&dom).contains("private-test-api-key"));
}

#[test]
fn progress_uses_one_label_and_exposes_real_or_indeterminate_installation_progress() {
    let label = translate("agent-preparing");
    let mut preparing = VirtualDom::new_with_props(
        ProgressTurn,
        ProgressTurnProps {
            phase: Phase::Preparation,
            agent_name: String::new(),
            detail: label.clone(),
            percent: None,
        },
    );
    let initial = preparing.rebuild_to_vec();
    assert_eq!(
        initial
            .edits
            .iter()
            .filter(
                |edit| matches!(edit, Mutation::CreateTextNode { value, .. } if value == &label)
            )
            .count(),
        1
    );
    for percent in [None, Some(72)] {
        let mut installing = VirtualDom::new_with_props(
            ProgressTurn,
            ProgressTurnProps {
                phase: Phase::Installation,
                agent_name: String::new(),
                detail: "Downloading package".into(),
                percent,
            },
        );
        installing.rebuild_in_place();
        let html = dioxus_ssr::render(&installing);
        assert!(html.contains("role=\"progressbar\""));
        if percent.is_some() {
            assert!(html.replace('"', "").contains("aria-valuenow=72"));
        } else {
            assert!(html.contains("data-state=\"indeterminate\""));
            assert!(!html.contains("aria-valuenow="));
        }
    }
}

#[component]
fn FailedSetup(#[props(default = true)] setup: bool) -> Element {
    let mut state = vmux_ui::hooks::use_ui_state::<ChatUiState>().state;
    use_hook(move || {
        state.set(ChatUiState {
            snapshot: ChatSnapshot {
                status: "errored".into(),
                error: "session/load timed out".into(),
                setup_pending: setup,
                ..Default::default()
            },
            snapshot_ready: true,
            ..Default::default()
        })
    });
    vmux_ui::hooks::use_ui_state::<KeyEntryUiState>();
    let chat = super::super::state::use_chat("failed-setup".into());
    let keys = super::super::keys::use_chat_keys(chat);
    use_context_provider(|| keys);
    rsx! { super::super::composer::ChatDock { chat } }
}

#[test]
fn setup_failure_offers_resume_on_the_current_step_without_submitting_work() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let host = Rc::new(Host::default());
    let mut dom = VirtualDom::new_with_props(FailedSetup, FailedSetupProps { setup: true });
    dom.provide_root_context(host.binding());
    let initial = dom.rebuild_to_vec();
    let html = dioxus_ssr::render(&dom);
    let field = html
        .split("<textarea")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(field.contains(" disabled"));
    assert!(!html.contains("<ol "));
    let label = translate("common-resume");
    let retry = initial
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
        .expect("failed setup must offer a current-step Resume action");
    dom.runtime().handle_event(
        "click",
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        ),
        retry,
    );
    dom.render_immediate_to_vec();
    assert_eq!(*host.0.borrow(), ["retry"]);
}

#[test]
fn ordinary_resume_failure_keeps_the_work_composer() {
    let host = Rc::new(Host::default());
    let mut dom = VirtualDom::new_with_props(FailedSetup, FailedSetupProps { setup: false });
    dom.provide_root_context(host.binding());
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    let textarea = html
        .split("<textarea")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(!textarea.contains(" disabled="));
    assert!(!html.contains(&translate("composer-choose-agent")));
}

#[test]
fn recovery_sends_resume_and_change_intent_without_discarding_the_owned_view() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    for (label, event) in [
        ("common-resume", "retry"),
        ("composer-choose-agent", "choose-agent"),
    ] {
        let host = Rc::new(Host::default());
        let mut dom = VirtualDom::new_with_props(FailedSetup, FailedSetupProps { setup: true });
        dom.provide_root_context(host.binding());
        let initial = dom.rebuild_to_vec();
        assert!(!dioxus_ssr::render(&dom).contains(&translate("common-cancel")));
        let label = translate(label);
        let button = initial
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
            .expect("recovery choice must be present");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            button,
        );
        dom.render_immediate_to_vec();
        assert_eq!(*host.0.borrow(), [event]);
    }
}

#[component]
fn NoticePreview() -> Element {
    let mut expanded = use_signal(|| true);
    rsx! {
        button { id: String::from("toggle-notice"), onclick: move |_| expanded.set(!expanded()), "Toggle" }
        ComposerFrame {
            notice: Some(rsx! { ComposerNotice { content: expanded().then(|| rsx! { button { id: "retained-notice", "Connect" } }) } }),
            input { id: String::from("persistent-composer") }
        }
    }
}

#[test]
fn collapsing_a_notice_keeps_its_visual_content_inert_and_the_composer_mounted() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let mut dom = VirtualDom::new(NoticePreview);
    let initial = dom.rebuild_to_vec();
    let mut rendered = Dom::default();
    rendered.apply(&initial.edits);
    assert!(!rendered.blocked());
    let mut toggle = None;
    let mut composer = None;
    for edit in &initial.edits {
        if let Mutation::SetAttribute {
            name: "id",
            value: AttributeValue::Text(value),
            id,
            ..
        } = edit
        {
            match value.as_str() {
                "toggle-notice" => toggle = Some(*id),
                "persistent-composer" => composer = Some(*id),
                _ => {}
            }
        }
    }
    let toggle = toggle.expect("the notice can be toggled");
    let composer = composer.expect("the composer must be mounted");
    for expanded in [false, true, false] {
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            toggle,
        );
        let changed = dom.render_immediate_to_vec();
        rendered.apply(&changed.edits);
        assert_eq!(rendered.blocked(), !expanded);
        for edit in changed.edits {
            assert!(!matches!(edit, Mutation::Remove { id } if id == composer));
            assert!(!matches!(edit, Mutation::ReplaceWith { id, .. } if id == composer));
        }
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("id=\"retained-notice\""));
        assert!(html.contains("id=\"persistent-composer\""));
        assert_eq!(
            Notice::of(&html).hidden(),
            !expanded,
            "{}",
            Notice::of(&html).0
        );
    }
}
