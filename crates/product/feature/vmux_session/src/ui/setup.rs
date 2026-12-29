use super::state::Chat;
use crate::onboarding::OnboardingUiState;
use crate::onboarding::{
    ChatAuthenticate, ChatCancelSetup, ChatSaveKey, KeyEntryUiState, OnboardingChooseAgent,
};
use dioxus::prelude::*;
use vmux_api::protocol::AuthenticationMethod;
use vmux_ui::agent_accent::AgentAccent;
use vmux_ui::components::api_key::ApiKeyEntry;
use vmux_ui::components::avatar::ProviderThumbnail;
use vmux_ui::components::composer::{
    ComposerButton, ComposerFrame, ComposerNotice, PromptComposer, PromptComposerMode, ShortcutHint,
};
use vmux_ui::components::composer_bar::{ComposerBar, ComposerChip};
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
    let task = Task::of(chat, &onboarding);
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
    rsx! { Welcome { agent_name: chat.header_name(), chat: Some(chat), onboarding: state } }
}

#[component]
pub(super) fn Controls(chat: Chat) -> Element {
    use_ui_state::<OnboardingUiState>();
    let onboarding = UiStateBinding::<OnboardingUiState>::use_context()
        .state
        .read()
        .clone();
    let keys = UiStateBinding::<KeyEntryUiState>::use_context()
        .state
        .read()
        .clone();
    let connection = Connection::of(chat, !keys.key_variable.is_empty());
    let selected = use_signal(|| "connect".to_string());
    let resumable = onboarding.paused || chat.status() == "errored";
    let busy =
        chat.authentication_pending() || chat.setup_busy() && chat.status() != "authentication";
    let choosing =
        !resumable && !busy && chat.status() == "authentication" && !chat.key_input_requested();
    let notice =
        choosing.then(|| rsx! { ConnectionControls { chat, keys: keys.clone(), selected } });
    let action = if resumable {
        Some(
            rsx! { ComposerButton { action_title: translate("common-resume"), label: Some(translate("common-resume")),
                icon: Some(LineIcon::Play), icon_class: "[&_path]:fill-current".to_string(), enabled: !keys.pending,
                on_action: move |_| Choice::Retry.choose(),
            } },
        )
    } else if busy {
        Some(
            rsx! { ComposerButton { mode: PromptComposerMode::Stop, action_title: translate("common-stop"), on_action: move |_| Choice::Cancel.choose() } },
        )
    } else if choosing {
        let available = if selected() == "key" {
            connection.key
        } else {
            connection.method.is_some()
        };
        Some(
            rsx! { ComposerButton { action_title: translate("common-continue"), label: Some(translate("common-continue")),
                icon: Some(LineIcon::Play), icon_class: "[&_path]:fill-current".to_string(), enabled: available && !keys.pending,
                on_action: move |_| { if selected() == "key" { chat.request_key_input(true); } else { connection.connect(chat); } },
            } },
        )
    } else {
        None
    };
    let on_choose = (!keys.pending && !chat.authentication_pending())
        .then_some(EventHandler::new(move |_| Choice::ChangeAgent.choose()));
    let key_entry = !resumable
        && !busy
        && chat.status() == "authentication"
        && chat.key_input_requested()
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
    let agent_id = chat.map(|chat| chat.agent()).unwrap_or(agent_id);
    let accent = AgentAccent::for_agent(&agent_id);
    rsx! {
        PromptComposer {
            shared_transition: true, input_disabled: true, caret_visible: false,
            value: String::new(), placeholder: translate("onboarding-composer-wait"),
            accent_color: chat.map(|chat| chat.accent().css).unwrap_or_else(|| Identity::COLOR.to_string()), accent_gradient: accent.grad.to_string(),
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
        .or_else(|| chat.map(|chat| chat.agent_chip()))
        .map(|mut chip| {
            if let Some(on_choose) = on_choose {
                chip.title = Choice::ChangeAgent.label();
                chip = chip.opens(on_choose);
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

impl Task {
    fn of(chat: Option<Chat>, state: &OnboardingUiState) -> Self {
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
            name = chat.header_name();
        }
        let mut steps = Vec::new();
        for key in [
            "onboarding-checklist-select",
            "onboarding-checklist-install",
            "onboarding-checklist-connect",
        ] {
            steps.push(translate(key));
        }
        let status = chat.map(|chat| chat.status()).unwrap_or_default();
        let mut completed = Vec::new();
        if chat.is_some() || state.starting || state.paused || !state.session_id.is_empty() {
            completed.push(0);
        }
        if agent.is_some_and(|agent| agent.installed)
            || matches!(status.as_str(), "authentication" | "idle" | "streaming")
        {
            completed.push(1);
        }
        if chat.is_some_and(|chat| !chat.setup_pending())
            && matches!(status.as_str(), "idle" | "streaming")
        {
            completed.push(2);
        }
        let pending = if state.paused || status == "errored" {
            None
        } else if chat.is_some_and(|chat| chat.authentication_pending()) {
            Some(2)
        } else if chat.is_some_and(|chat| chat.setup_busy()) {
            Some(1)
        } else if state.starting {
            Some(0)
        } else {
            None
        };
        let message = if state.paused {
            Self::message("onboarding-setup-paused-agent", &name)
        } else if chat.is_some_and(|chat| chat.authentication_pending()) {
            Self::message("onboarding-login-finish-agent", &name)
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
    fn message(key: &str, name: &str) -> String {
        translate_with(key, &[("agent", TranslationValue::String(name))])
    }
}

#[component]
fn ConnectionControls(chat: Chat, keys: KeyEntryUiState, mut selected: Signal<String>) -> Element {
    let connection = Connection::of(chat, !keys.key_variable.is_empty());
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

impl Connection {
    fn of(chat: Chat, key: bool) -> Self {
        let methods = chat.authentication_methods();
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

    fn connect(&self, chat: Chat) {
        if let Some(method) = &self.method {
            chat.request_key_input(false);
            let _ = send(&ChatAuthenticate {
                method_id: method.id.clone(),
            });
        } else if self.key {
            chat.request_key_input(true);
        }
    }
}

#[component]
fn SetupComposer(chat: Chat, keys: KeyEntryUiState) -> Element {
    if chat.status() == "authentication"
        && chat.key_input_requested()
        && !keys.key_variable.is_empty()
    {
        return rsx! {
            ApiKeyEntry {
                pending: keys.pending,
                failed: keys.failed,
                accent_color: chat.accent().css,
                footer: Some(rsx! { ShortcutHint { shortcut: "Esc", label: translate("common-cancel") } }),
                on_stop: Some(EventHandler::new(move |_| chat.stop_or_flush())),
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
    let label = phase.label();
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

impl Phase {
    fn label(self) -> String {
        translate(match self {
            Self::Preparation => "agent-preparing",
            Self::Installation => "setup-installing",
        })
    }
}

#[derive(Clone, Copy)]
enum Choice {
    Retry,
    Cancel,
    ChangeAgent,
}

impl Choice {
    fn label(&self) -> String {
        match self {
            Self::Retry => translate("common-retry"),
            Self::Cancel => translate("common-cancel"),
            Self::ChangeAgent => translate("composer-choose-agent"),
        }
    }

    fn choose(&self) {
        match self {
            Self::Retry => {
                let _ = send(&crate::event::ChatRetrySession);
            }
            Self::Cancel => {
                let _ = send(&ChatCancelSetup);
            }
            Self::ChangeAgent => {
                let _ = send(&OnboardingChooseAgent);
            }
        }
    }
}

pub(super) struct Identity;

impl Identity {
    pub(super) const COLOR: &str = "#6366f1";
    pub(super) const NAME_KEY: &str = "onboarding-guide";
}

#[cfg(test)]
mod tests;
