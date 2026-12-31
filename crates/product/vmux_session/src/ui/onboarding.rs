use dioxus::prelude::*;
use vmux_api::session::{SessionManagerFilter, SessionManagerRoute};
use vmux_ui::components::avatar::ProviderThumbnail;
use vmux_ui::components::composer::ComposerButton;
use vmux_ui::components::composer_bar::{ComposerChip, ComposerChipVisual};
use vmux_ui::components::manager::{ManagerSearch, ManagerSearchRow};
use vmux_ui::components::prompt::{
    ConversationPrompt, PromptOption, PromptSelection, PromptSelectionChange,
};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::hooks::{UiStateBinding, send, use_theme};
use vmux_ui::i18n::translate;
use vmux_ui::icon::LineIcon;

use super::setup::Identity;
use crate::onboarding::{AgentOption, OnboardingConnect, OnboardingUiState};
use vmux_ui::components::choice::ChoiceKey;

#[component]
pub(super) fn Onboarding() -> Element {
    use_theme();
    let state = use_context::<UiStateBinding<OnboardingUiState>>()
        .state
        .read()
        .clone();
    let requested = try_consume_context::<vmux_ecs::PageMetadata>().and_then(|metadata| {
        Option::<String>::from(SessionManagerFilter(
            SessionManagerRoute(&metadata.url),
            "agent",
        ))
    });
    let mut entered = use_signal(|| false);
    use_effect(use_reactive!(|state, requested| {
        if entered() || state.starting {
            return;
        }
        let Some(id) = &requested else {
            return;
        };
        if state.agents.iter().any(|agent| agent.id == *id) {
            entered.set(true);
            let _ = send(&OnboardingConnect {
                agent_id: id.clone(),
            });
        }
    }));
    rsx! { Conversation { state } }
}

#[component]
fn Conversation(state: OnboardingUiState) -> Element {
    rsx! {
        super::surface::Page { accent: Identity::COLOR.to_string(), setup: true, onboarding_entry: true,
            super::surface::Transcript { id: "setup-scroll".to_string(), at_bottom: false,
                super::setup::Welcome { onboarding: state.clone(),
                    if state.failed {
                        p { class: "text-sm leading-relaxed", {translate("onboarding-setup-failed")} }
                    }
                }
            }
            super::surface::Dock {
                AgentSelector { state }
            }
        }
    }
}

#[component]
fn AgentSelector(state: OnboardingUiState) -> Element {
    let mut query = use_signal(String::new);
    let mut selected = use_signal(|| 0_usize);
    let initial_choice = if state.paused || state.failed {
        state.agent_id.clone()
    } else {
        String::new()
    };
    let mut choice = use_signal(move || initial_choice);
    let candidates = Candidates::from((&state, query().as_str()));
    let loading = state.agents.is_empty();
    let pending = state.starting;
    let searched = candidates.clone();
    let pointed = candidates.clone();
    let mut options = Vec::new();
    let mut icons = Vec::new();
    let mut details = Vec::new();
    for agent in &candidates.0 {
        options.push(PromptOption {
            value: agent.id.clone(),
            label: agent.name.clone(),
            description: String::new(),
            disabled: false,
        });
        icons.push(rsx! {
            ProviderThumbnail {
                src: (!agent.icon.is_empty()).then_some(agent.icon.clone()),
                seed: agent.id.clone(),
                background: String::new(),
                alt: agent.name.clone(),
                class: "size-5 text-[7px]".to_string(),
            }
        });
        details.push(rsx! {
            if agent.installed {
                span { class: "shrink-0 text-xs opacity-55", {translate("common-installed")} }
            }
        });
    }
    let chosen = choice();
    let agent = state.agents.iter().find(|agent| agent.id == chosen);
    let confirm_label = if agent
        .is_some_and(|agent| (state.paused || state.failed) && agent.id == state.agent_id)
    {
        translate("common-resume")
    } else {
        translate("common-continue")
    };
    let enabled = agent.is_some();
    let chip = agent.map(|agent| ComposerChip {
        label: agent.name.clone(),
        title: agent.name.clone(),
        visual: ComposerChipVisual::Agent {
            icon: vmux_api::PageIcon::from(agent.icon.clone()),
            seed: agent.id.clone(),
        },
        ..ComposerChip::default()
    });
    let agent_id = chosen.clone();
    let notice = rsx! {
        ConversationPrompt {
            question: Some(translate("onboarding-agent-question")),
            ManagerSearchRow { compact: true,
                ManagerSearch {
                    value: query(),
                    placeholder: translate("onboarding-search-agents"),
                    disabled: pending || loading,
                    inherit_color: true,
                    onsearch: move |value| { query.set(value); selected.set(0); },
                    onkeydown: Some(EventHandler::new(move |event: KeyboardEvent| {
                        if pending {
                            return;
                        }
                        let Ok(key) = ChoiceKey::try_from((&event, false)) else {
                            return;
                        };
                        if searched.0.is_empty() {
                            return;
                        }
                        let current = selected().min(searched.0.len() - 1);
                        let target = match key {
                            ChoiceKey::Next => {
                                let next = (current + 1).min(searched.0.len() - 1);
                                selected.set(next);
                                next
                            }
                            ChoiceKey::Previous => {
                                let previous = current.saturating_sub(1);
                                selected.set(previous);
                                previous
                            }
                            ChoiceKey::Submit => current,
                            ChoiceKey::Number(index) => index,
                        };
                        if let Some(agent) = searched.0.get(target) {
                            choice.set(agent.id.clone());
                        }
                        event.prevent_default();
                        event.stop_propagation();
                    })),
                }
            }
            if loading {
                for index in 0..3 {
                    Skeleton { key: "{index}", class: "h-8 w-full rounded-lg" }
                }
            } else if candidates.0.is_empty() {
                p { role: "status", class: "px-2 py-2 text-sm text-muted-foreground", {translate("common-no-results")} }
            } else {
                PromptSelection {
                    label: translate("onboarding-checklist-select"),
                    options,
                    leading: icons,
                    trailing: details,
                    selected: if chosen.is_empty() { Vec::new() } else { vec![chosen.clone()] },
                    viewport_class: "max-h-[min(14rem,35vh)]".to_string(),
                    disabled: pending,
                    on_change: move |change: PromptSelectionChange| {
                        if !pending {
                            if let Some(index) = pointed.0.iter().position(|agent| agent.id == change.value) {
                                selected.set(index);
                            }
                            choice.set(change.value);
                        }
                    },
                }
            }
        }
    };
    let action = Some(rsx! { ComposerButton {
        action_title: confirm_label.clone(), label: Some(confirm_label),
        icon: Some(LineIcon::Play), icon_class: "[&_path]:fill-current".to_string(),
        enabled: enabled && !pending,
        on_action: move |_| { if enabled && !pending { let _ = send(&OnboardingConnect { agent_id: choice() }); } },
    } });
    rsx! { super::setup::Frame { compact: true, onboarding: state, notice: Some(notice),
        super::setup::DisabledComposer { chip, agent_id, action }
    } }
}

#[derive(Clone)]
struct Candidates(Vec<AgentOption>);

impl From<(&OnboardingUiState, &str)> for Candidates {
    fn from((state, query): (&OnboardingUiState, &str)) -> Self {
        let needle = query.trim().to_lowercase();
        let mut agents = Vec::new();
        if !needle.is_empty() {
            for agent in &state.agents {
                if agent.name.to_lowercase().contains(&needle)
                    || agent.id.to_lowercase().contains(&needle)
                {
                    agents.push(agent.clone());
                }
            }
            agents.sort_by(|l, r| l.name.cmp(&r.name).then_with(|| l.id.cmp(&r.id)));
            return Self(agents);
        }
        for family in 0..6 {
            let mut candidate: Option<&AgentOption> = None;
            for agent in &state.agents {
                let agent_family = match agent.id.as_str() {
                    "claude" | "claude-acp" => Some(0),
                    "codex" | "codex-acp" => Some(1),
                    "mistral-vibe" | "vibe" | "vibe-acp" => Some(2),
                    "gemini" | "gemini-cli" => Some(3),
                    "opencode" | "opencode-acp" => Some(4),
                    "goose" | "goose-acp" => Some(5),
                    _ => None,
                };
                if agent_family != Some(family) {
                    continue;
                }
                let rank =
                    |a: &AgentOption| (a.installed, a.environment_key, a.id == state.agent_id);
                if candidate.is_some_and(|current| rank(agent) <= rank(current)) {
                    continue;
                }
                candidate = Some(agent);
            }
            if let Some(agent) = candidate {
                agents.push(agent.clone());
            }
            if agents.len() == 3 {
                break;
            }
        }
        if agents.is_empty() {
            agents.clone_from(&state.agents);
            agents.sort_by(|l, r| {
                r.installed
                    .cmp(&l.installed)
                    .then_with(|| l.name.cmp(&r.name))
            });
            agents.truncate(3);
        }
        let mut remaining: Vec<_> = state
            .agents
            .iter()
            .filter(|agent| !agents.iter().any(|s| s.id == agent.id))
            .cloned()
            .collect();
        remaining.sort_by(|l, r| l.name.cmp(&r.name).then_with(|| l.id.cmp(&r.id)));
        agents.extend(remaining);
        Self(agents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, ElementId, Mutation, Mutations, VirtualDom};
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedFormData, SerializedHtmlEventConverter,
        SerializedKeyboardData, SerializedMouseData,
    };
    use rkyv::rancor;
    use std::{cell::RefCell, rc::Rc};
    use vmux_api::BinEvent;
    use vmux_ui::components::composer::PROMPT_INPUT_ID;
    use vmux_ui::components::starter_prompts::StarterPrompt;
    use vmux_ui::transport::{HostBinding, PageHost};

    #[derive(Default)]
    struct Host(RefCell<Vec<(String, Vec<u8>)>>);

    impl Host {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let host = Rc::clone(self);
            HostBinding::from(PageHost {
                send: Box::new(move |id, bytes| {
                    host.0.borrow_mut().push((id.into(), bytes.into()));
                    Ok(())
                }),
                ..PageHost::default()
            })
        }
    }

    struct Fixture {
        dom: VirtualDom,
        host: Rc<Host>,
        initial: Mutations,
    }

    impl Fixture {
        fn new(starting: bool) -> Self {
            dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
            let host = Rc::new(Host::default());
            let state = OnboardingUiState {
                starting,
                agents: vec![
                    AgentOption {
                        id: "a".into(),
                        name: "Agent A".into(),
                        ..Default::default()
                    },
                    AgentOption {
                        id: "b".into(),
                        name: "Agent B".into(),
                        installed: true,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            };
            let mut dom = VirtualDom::new_with_props(Conversation, ConversationProps { state });
            dom.provide_root_context(host.binding());
            let initial = dom.rebuild_to_vec();
            Self { dom, host, initial }
        }

        fn element(&self, name: &str, label: &str) -> ElementId {
            self.initial
                .edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name: attribute,
                        value: AttributeValue::Text(value),
                        id,
                        ..
                    } if *attribute == name && value == label => Some(*id),
                    _ => None,
                })
                .expect("required setup control must be rendered")
        }

        fn selected(&self) -> String {
            let events = self.host.0.borrow();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].0, OnboardingConnect::id());
            rkyv::from_bytes::<OnboardingConnect, rancor::Error>(&events[0].1)
                .unwrap()
                .agent_id
        }

        fn press(&mut self, element: ElementId, key: Key, code: Code) {
            let keyboard = SerializedKeyboardData::new(
                key,
                code,
                Location::Standard,
                false,
                Modifiers::empty(),
                false,
            );
            self.dom.runtime().handle_event(
                "keydown",
                Event::new(EventData::Keyboard(keyboard).into_any(), true),
                element,
            );
            self.dom.render_immediate_to_vec();
        }

        fn click(&mut self, element: ElementId) {
            self.dom.runtime().handle_event(
                "click",
                Event::new(
                    EventData::Mouse(SerializedMouseData::default()).into_any(),
                    true,
                ),
                element,
            );
            self.dom.render_immediate_to_vec();
        }

        fn choose(&mut self, element: ElementId) {
            self.dom.runtime().handle_event(
                "change",
                Event::new(
                    EventData::Form(SerializedFormData {
                        value: "true".into(),
                        values: Vec::new(),
                        valid: true,
                    })
                    .into_any(),
                    true,
                ),
                element,
            );
            self.dom.render_immediate_to_vec();
        }

        fn search(&mut self, element: ElementId, value: &str) {
            self.dom.runtime().handle_event(
                "input",
                Event::new(
                    EventData::Form(SerializedFormData {
                        value: value.into(),
                        values: Vec::new(),
                        valid: true,
                    })
                    .into_any(),
                    true,
                ),
                element,
            );
            self.dom.render_immediate_to_vec();
        }
    }

    #[test]
    fn agent_selection_stays_editable_and_only_confirmation_starts_setup() {
        let mut fixture = Fixture::new(false);
        let html = dioxus_ssr::render(&fixture.dom);
        let progress = html.find("<ol ").expect("conversation progress");
        let composer = html
            .find("data-slot=\"composer-frame\"")
            .expect("response composer");
        assert!(progress < composer);
        assert!(!html.get(composer..).unwrap().contains("<ol "));
        let input = html
            .split("<textarea")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(input.contains(" disabled"));
        assert!(html.contains("role=\"radiogroup\""));
        for prompt in StarterPrompt::ALL {
            assert!(!html.contains(&String::from(prompt)));
        }
        assert!(!html.contains(&translate("onboarding-workspace-question")));
        assert!(!html.contains(&translate("tools-view-list")));
        assert!(!html.contains(&translate("onboarding-more-agents")));
        let choice = fixture.element("aria-label", "Agent A");
        let other = fixture.element("aria-label", "Agent B");
        let confirm = fixture.element("aria-label", &translate("common-continue"));
        fixture.choose(choice);
        assert!(fixture.host.0.borrow().is_empty());
        fixture.choose(other);
        assert!(fixture.host.0.borrow().is_empty());
        fixture.click(confirm);
        assert_eq!(fixture.selected(), "b");
    }

    #[test]
    fn choice_keyboard_activation_works_while_the_normal_composer_stays_disabled() {
        let mut fixture = Fixture::new(false);
        let html = dioxus_ssr::render(&fixture.dom);
        let input = html
            .split("<textarea")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(input.contains(" disabled"));
        let input = fixture.element("id", PROMPT_INPUT_ID);
        fixture.press(input, Key::Enter, Code::Enter);
        assert!(fixture.host.0.borrow().is_empty());
        let search = fixture.element("aria-label", &translate("onboarding-search-agents"));
        let confirm = fixture.element("aria-label", &translate("common-continue"));
        fixture.press(search, Key::Enter, Code::Enter);
        assert!(fixture.host.0.borrow().is_empty());
        fixture.click(confirm);
        assert_eq!(fixture.selected(), "b");
    }

    #[test]
    fn pending_setup_refuses_choice_clicks_keys_and_search() {
        let mut fixture = Fixture::new(true);
        let choice = fixture.element("aria-label", "Agent A");
        let search = fixture.element("aria-label", &translate("onboarding-search-agents"));
        fixture.choose(choice);
        fixture.press(choice, Key::Enter, Code::Enter);
        fixture.press(choice, Key::Character(" ".into()), Code::Space);
        fixture.search(search, "agent b");
        fixture.press(search, Key::Enter, Code::Enter);
        assert!(fixture.host.0.borrow().is_empty());
        assert!(dioxus_ssr::render(&fixture.dom).contains("Agent A"));
    }

    #[test]
    fn common_families_lead_the_complete_catalog_without_dropping_entries() {
        let mut state = OnboardingUiState {
            agent_id: "bob".into(),
            ..Default::default()
        };
        for (id, name, installed) in [
            ("bob", "Bob", true),
            ("claude-acp", "Claude Agent", false),
            ("claude", "Claude Code", true),
            ("codex-acp", "Codex", false),
            ("codex", "Codex", true),
            ("gemini", "Gemini CLI", false),
            ("mistral-vibe", "Mistral Vibe", false),
        ] {
            state.agents.push(AgentOption {
                id: id.into(),
                name: name.into(),
                installed,
                ..Default::default()
            });
        }
        let suggestions = Candidates::from((&state, ""));
        assert_eq!(
            suggestions
                .0
                .iter()
                .map(|agent| agent.id.as_str())
                .collect::<Vec<_>>(),
            [
                "claude",
                "codex",
                "mistral-vibe",
                "bob",
                "claude-acp",
                "codex-acp",
                "gemini"
            ]
        );
        assert_eq!(
            Candidates::from((&state, "codex"))
                .0
                .iter()
                .map(|agent| agent.id.as_str())
                .collect::<Vec<_>>(),
            ["codex", "codex-acp"]
        );
        assert_eq!(Candidates::from((&state, "bob")).0[0].id, "bob");
        assert_eq!(Candidates::from((&state, "vibe")).0[0].id, "mistral-vibe");
        assert_eq!(Candidates::from((&state, " ")).0.len(), state.agents.len());
    }

    #[test]
    fn custom_catalog_remains_complete_before_and_after_search() {
        let mut state = OnboardingUiState::default();
        for (id, name) in [
            ("a", "Agent A"),
            ("b", "Agent B"),
            ("c", "Agent C"),
            ("d", "Agent D"),
        ] {
            state.agents.push(AgentOption {
                id: id.into(),
                name: name.into(),
                ..Default::default()
            });
        }
        assert_eq!(Candidates::from((&state, "")).0.len(), 4);
        assert_eq!(Candidates::from((&state, "agent")).0.len(), 4);
        assert_eq!(Candidates::from((&state, "D")).0[0].id, "d");
        assert!(Candidates::from((&state, "missing")).0.is_empty());
    }

    #[test]
    fn search_selects_a_draft_and_confirmation_connects_the_result_once() {
        let mut fixture = Fixture::new(false);
        let search = fixture.element("aria-label", &translate("onboarding-search-agents"));
        let confirm = fixture.element("aria-label", &translate("common-continue"));
        fixture.search(search, "agent b");
        let html = dioxus_ssr::render(&fixture.dom);
        assert!(html.contains("Agent B"));
        assert!(!html.contains("Agent A"));
        assert!(fixture.host.0.borrow().is_empty());
        fixture.press(search, Key::Enter, Code::Enter);
        assert!(fixture.host.0.borrow().is_empty());
        fixture.click(confirm);
        assert_eq!(fixture.selected(), "b");
    }
}
