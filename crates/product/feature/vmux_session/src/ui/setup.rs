use super::state::Chat;
use crate::event::ChatStop;
use crate::onboarding::OnboardingUiState;
use crate::onboarding::{
    ChatAuthenticate, ChatCancelSetup, ChatKeyEntryChanged, ChatSaveKey, KeyEntryUiState,
    OnboardingChooseAgent,
};
use dioxus::prelude::*;
use vmux_api::protocol::AuthenticationMethod;
use vmux_ui::agent_accent::AgentAccent;
use vmux_ui::components::api_key::ApiKeyEntry;
use vmux_ui::components::avatar::ProviderThumbnail;
use vmux_ui::components::composer::{
    ComposerButton, ComposerFrame, ComposerNotice, PromptComposer, PromptComposerMode, ShortcutHint,
};
use vmux_ui::components::composer_bar::{ComposerBar, ComposerChip, ComposerChipVisual};
use vmux_ui::components::message::MessageFrame;
use vmux_ui::components::progress::{Progress, ProgressIndicator, TaskSteps};
use vmux_ui::components::prompt::{
    ConversationPrompt, PromptOption, PromptSelection, PromptSelectionChange,
};
use vmux_ui::hooks::{UiStateBinding, send, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::LineIcon;

#[component]
pub(super) fn Turn(#[props(default)] agent_name: String, children: Element) -> Element {
    rsx! {
        MessageFrame {
            name: if agent_name.is_empty() { translate(Identity::NAME_KEY) } else { translate_with("onboarding-setup-agent", &[("agent", TranslationValue::String(&agent_name))]) },
            name_icon: (!agent_name.is_empty()).then(|| rsx! { ProviderThumbnail { src: None, seed: agent_name.clone(), background: String::new(), alt: String::new(), class: "size-3.5".to_string() } }),
            seed: "vmux-setup-agent".to_string(),
            reserve_metadata: false,
            {children}
        }
    }
}

#[component]
pub(super) fn Welcome(
    #[props(default)] agent_name: String,
    #[props(default)] chat: Option<Chat>,
    #[props(default)] onboarding: OnboardingUiState,
    #[props(default = rsx! {})] children: Element,
) -> Element {
    let task = Task::from((chat, &onboarding));
    rsx! {
        div { class: "onboarding-origin",
            Turn { agent_name: agent_name.clone(),
                p { class: "text-sm leading-relaxed", {if agent_name.is_empty() { translate("onboarding-start-description") } else { translate_with("onboarding-start-agent-description", &[("agent", TranslationValue::String(&agent_name))]) }} }
                TaskSteps { steps: task.steps, completed_steps: task.completed, pending_step: task.pending, current_step: Some(task.current) }
                if onboarding.paused { p { role: "status", class: "text-sm text-muted-foreground", {task.message} } }
                {children}
            }
        }
    }
}

#[component]
pub(super) fn ConnectedWelcome(chat: Chat) -> Element {
    let state = use_ui_state::<OnboardingUiState>().state.read().clone();
    let agent_name = chat.snapshot.value.read().header_name.clone();
    rsx! { Welcome { agent_name, chat: Some(chat), onboarding: state } }
}

#[component]
pub(super) fn Controls(chat: Chat) -> Element {
    use_ui_state::<OnboardingUiState>();
    let onboarding = use_context::<UiStateBinding<OnboardingUiState>>()
        .state
        .read()
        .clone();
    let keys = use_context::<UiStateBinding<KeyEntryUiState>>()
        .state
        .read()
        .clone();
    let connection = Connection::from((chat, !keys.key_variable.is_empty()));
    let selected = use_signal(|| "connect".to_string());
    let status = (chat.status)();
    let auth_pending = chat.snapshot.value.read().authentication_pending;
    let key_requested = (chat.key_entry_open)();
    let resumable = onboarding.paused || status == "errored";
    let busy = auth_pending || (chat.setup_busy)() && status != "authentication";
    let choosing = !resumable && !busy && status == "authentication" && !key_requested;
    let notice =
        choosing.then(|| rsx! { ConnectionControls { chat, keys: keys.clone(), selected } });
    let action = if resumable {
        Some(
            rsx! { ComposerButton { action_title: translate("common-resume"), label: Some(translate("common-resume")),
                icon: Some(LineIcon::Play), icon_class: "[&_path]:fill-current".to_string(), enabled: !keys.pending,
                on_action: move |_| { let _ = send(&crate::event::ChatRetrySession); },
            } },
        )
    } else if busy {
        Some(
            rsx! { ComposerButton { mode: PromptComposerMode::Stop, action_title: translate("common-stop"), on_action: move |_| { let _ = send(&ChatCancelSetup); } } },
        )
    } else if choosing {
        let available = if selected() == "key" {
            connection.key
        } else {
            connection.method.is_some()
        };
        let mut key_input_requested = chat.key_input_requested;
        Some(
            rsx! { ComposerButton { action_title: translate("common-continue"), label: Some(translate("common-continue")),
                icon: Some(LineIcon::Play), icon_class: "[&_path]:fill-current".to_string(), enabled: available && !keys.pending,
                on_action: move |_| {
                    if selected() == "key" {
                        key_input_requested.set(true);
                        let _ = send(&ChatKeyEntryChanged { requested: true });
                    } else if let Some(method) = &connection.method {
                        key_input_requested.set(false);
                        let _ = send(&ChatKeyEntryChanged { requested: false });
                        let _ = send(&ChatAuthenticate {
                            method_id: method.id.clone(),
                        });
                    } else if connection.key {
                        key_input_requested.set(true);
                        let _ = send(&ChatKeyEntryChanged { requested: true });
                    }
                },
            } },
        )
    } else {
        None
    };
    let on_choose = (!keys.pending && !auth_pending).then_some(EventHandler::new(move |_| {
        let _ = send(&OnboardingChooseAgent);
    }));
    let key_entry = !resumable
        && !busy
        && status == "authentication"
        && key_requested
        && !keys.key_variable.is_empty();
    rsx! { Frame { notice, onboarding,
        if key_entry {
            SetupComposer { chat, keys }
            DisabledComposerBar { chat: Some(chat), on_choose }
        } else {
            DisabledComposer { chat: Some(chat), on_choose, action }
        }
    } }
}

#[component]
pub(super) fn Frame(
    #[props(default)] notice: Option<Element>,
    #[props(default)] compact: bool,
    #[props(default)] onboarding: OnboardingUiState,
    children: Element,
) -> Element {
    rsx! {
        ComposerFrame {
            borderless: true,
            content_class: if compact { "p-0".to_string() } else { String::new() },
            notice: Some(rsx! { ComposerNotice { content: notice.map(|notice| rsx! { div { class: "setup-reply p-2", {notice} } }), class: "setup-notice".to_string() } }),
            div { aria_busy: onboarding.starting, {children} }
        }
    }
}

#[component]
pub(super) fn DisabledComposer(
    #[props(default)] chat: Option<Chat>,
    #[props(default)] chip: Option<ComposerChip>,
    #[props(default)] agent_id: String,
    #[props(default)] on_choose: Option<EventHandler<()>>,
    #[props(default)] action: Option<Element>,
) -> Element {
    let agent_id = chat
        .map(|chat| chat.snapshot.value.read().agent_id.clone())
        .unwrap_or(agent_id);
    let accent = AgentAccent::from(agent_id.as_str());
    let accent_color = chat
        .map(|chat| chat.snapshot.value.read().accent_color.clone())
        .unwrap_or_else(|| Identity::COLOR.to_string());
    rsx! {
        PromptComposer {
            shared_transition: true, input_disabled: true, caret_visible: false,
            value: String::new(), placeholder: translate("onboarding-composer-wait"),
            accent_color, accent_gradient: accent.grad.to_string(),
            action, action_title: translate("common-continue"), action_enabled: false,
            footer: Some(rsx! { DisabledComposerBar { chat, chip, on_choose } }),
            on_input: move |_| {}, on_keydown: move |_| {}, on_paste: move |_| {},
            on_attach: move |_| {}, on_remove_attachment: move |_| {}, on_action: move |_| {},
        }
    }
}

#[component]
fn DisabledComposerBar(
    #[props(default)] chat: Option<Chat>,
    #[props(default)] chip: Option<ComposerChip>,
    #[props(default)] on_choose: Option<EventHandler<()>>,
) -> Element {
    let chip = chip
        .or_else(|| {
            chat.map(|chat| {
                let snapshot = chat.snapshot.value.read();
                ComposerChip {
                    label: snapshot.header_name.clone(),
                    title: snapshot.header_name.clone(),
                    visual: ComposerChipVisual::Agent {
                        icon: snapshot.agent_icon.clone().into(),
                        seed: snapshot.agent_id.clone(),
                    },
                    ..ComposerChip::default()
                }
            })
        })
        .map(|mut chip| {
            if let Some(on_choose) = on_choose {
                chip.title = translate("composer-choose-agent");
                chip.disabled = false;
                chip.on_open = Some(on_choose);
            }
            chip
        });
    rsx! { ComposerBar { opened: None, agent: chip, compact: false } }
}

struct Task {
    steps: Vec<String>,
    completed: Vec<usize>,
    pending: Option<usize>,
    current: usize,
    message: String,
}

impl From<(Option<Chat>, &OnboardingUiState)> for Task {
    fn from((chat, state): (Option<Chat>, &OnboardingUiState)) -> Self {
        let agent = state.agents.iter().find(|agent| agent.id == state.agent_id);
        let mut name = String::new();
        if (state.starting
            || state.paused
            || state.failed
            || !state.session_id.is_empty()
            || chat.is_some())
            && let Some(agent) = agent
        {
            name.clone_from(&agent.name);
        }
        if name.is_empty()
            && let Some(chat) = chat
        {
            name = chat.snapshot.value.read().header_name.clone();
        }
        let mut steps = Vec::new();
        for key in [
            "onboarding-checklist-select",
            "onboarding-checklist-install",
            "onboarding-checklist-connect",
        ] {
            steps.push(translate(key));
        }
        let status = chat.map(|chat| (chat.status)()).unwrap_or_default();
        let mut completed = Vec::new();
        if chat.is_some() || state.starting || state.paused || !state.session_id.is_empty() {
            completed.push(0);
        }
        if agent.is_some_and(|agent| agent.installed)
            || matches!(status.as_str(), "authentication" | "idle" | "streaming")
        {
            completed.push(1);
        }
        if chat.is_some_and(|chat| !(chat.setup_pending)())
            && matches!(status.as_str(), "idle" | "streaming")
        {
            completed.push(2);
        }
        let pending = if state.paused || status == "errored" {
            None
        } else if chat.is_some_and(|chat| chat.snapshot.value.read().authentication_pending) {
            Some(2)
        } else if chat.is_some_and(|chat| (chat.setup_busy)()) {
            Some(1)
        } else if state.starting {
            Some(0)
        } else {
            None
        };
        let message = if state.paused {
            translate_with(
                "onboarding-setup-paused-agent",
                &[("agent", TranslationValue::String(&name))],
            )
        } else if chat.is_some_and(|chat| chat.snapshot.value.read().authentication_pending) {
            translate_with(
                "onboarding-login-finish-agent",
                &[("agent", TranslationValue::String(&name))],
            )
        } else {
            String::new()
        };
        let current =
            pending.unwrap_or_else(|| (0..3).find(|index| !completed.contains(index)).unwrap_or(2));
        Self {
            steps,
            completed,
            pending,
            current,
            message,
        }
    }
}

#[component]
fn ConnectionControls(chat: Chat, keys: KeyEntryUiState, mut selected: Signal<String>) -> Element {
    let connection = Connection::from((chat, !keys.key_variable.is_empty()));
    let options = vec![
        PromptOption {
            value: "connect".into(),
            label: translate("onboarding-connect"),
            description: translate("onboarding-connect-description"),
            disabled: connection.method.is_none(),
        },
        PromptOption {
            value: "key".into(),
            label: translate("onboarding-use-key"),
            description: translate("onboarding-use-key-description"),
            disabled: !connection.key,
        },
    ];
    rsx! {
        ConversationPrompt {
            question: Some(translate("onboarding-connection-choice")),
            PromptSelection { numbered: true, label: translate("onboarding-auth-question"), options, selected: vec![selected()], disabled: keys.pending,
                on_change: move |change: PromptSelectionChange| selected.set(change.value),
            }
        }
    }
}

#[derive(Clone)]
struct Connection {
    method: Option<AuthenticationMethod>,
    key: bool,
}

impl From<(Chat, bool)> for Connection {
    fn from((chat, key): (Chat, bool)) -> Self {
        let methods = chat.snapshot.value.read().authentication_methods.clone();
        let mut chosen = None;
        for method in &methods {
            if method.id == "api-key" {
                continue;
            }
            if chosen.is_none() || method.id == "chat-gpt" {
                chosen = Some(method.clone());
            }
            if method.id == "chat-gpt" {
                break;
            }
        }
        if chosen.is_none() {
            chosen = methods.first().cloned();
        }
        Self {
            method: chosen,
            key,
        }
    }
}

#[component]
fn SetupComposer(chat: Chat, keys: KeyEntryUiState) -> Element {
    if (chat.status)() == "authentication"
        && (chat.key_entry_open)()
        && !keys.key_variable.is_empty()
    {
        return rsx! {
            ApiKeyEntry {
                pending: keys.pending,
                failed: keys.failed,
                accent_color: chat.snapshot.value.read().accent_color.clone(),
                footer: Some(rsx! { ShortcutHint { shortcut: "Esc", label: translate("common-cancel") } }),
                on_stop: Some(EventHandler::new(move |_| { let _ = send(&ChatStop); })),
                on_submit: move |key| { let _ = send(&ChatSaveKey { key }); },
            }
        };
    }
    rsx! {}
}

#[component]
pub(super) fn ProgressTurn(
    phase: Phase,
    #[props(default)] agent_name: String,
    #[props(default)] detail: String,
    #[props(default)] percent: Option<u8>,
) -> Element {
    let label = translate(match phase {
        Phase::Preparation => "agent-preparing",
        Phase::Installation => "setup-installing",
    });
    let detail = detail.trim();
    let show_detail =
        !detail.is_empty() && detail != label && detail != translate("agent-preparing");
    rsx! {
        Turn { agent_name,
            div { role: "status", aria_live: "polite",
                span { "{label}" }
            }
            if show_detail { p { class: "text-xs text-muted-foreground", "{detail}" } }
            if phase == Phase::Installation {
                div { class: "w-full max-w-xs",
                    Progress { value: percent.map(|value| f64::from(value.min(100))), max: 100.0, aria_label: translate("setup-installing"),
                        ProgressIndicator {}
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Phase {
    Preparation,
    Installation,
}

pub(super) struct Identity;

impl Identity {
    pub(super) const COLOR: &str = "#6366f1";
    pub(super) const NAME_KEY: &str = "onboarding-guide";
}

#[cfg(test)]
mod tests;
