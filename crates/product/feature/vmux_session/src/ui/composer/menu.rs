use crate::ui::format::ResumeMenuState;
use crate::ui::state::Chat;
use dioxus::prelude::*;
use vmux_api::command_bar::CommandBarResultItem;
use vmux_ui::command_bar::ResultRow;
use vmux_ui::components::prompt_box::PromptPopup;
use vmux_ui::components::prompt_media_options::PromptMediaOptions;
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::i18n::translate;

const RESUME_ROW_HEIGHT: f64 = 44.0;
const RESUME_VIEWPORT_HEIGHT: f64 = 264.0;

#[component]
pub(super) fn MediaMenu(chat: Chat) -> Element {
    let media = chat.media.current();
    rsx! {
        PromptPopup { on_dismiss: move |()| chat.dismiss_selector(),
            PromptMediaOptions {
                items: chat.media_options(),
                selected: chat.list_selection(),
                loading: media.loading,
                loading_label: translate("agent-loading-files"),
                empty_label: translate("agent-no-matching-files"),
                on_hover: move |index| chat.point_at_list(index),
                on_select: move |index| chat.choose_list(index),
            }
        }
    }
}

#[component]
pub(super) fn CommandMenu(chat: Chat) -> Element {
    rsx! {
        PromptPopup { on_dismiss: move |()| chat.dismiss_selector(),
            for (index , command) in chat.filtered_commands().into_iter().enumerate() {
                {
                    rsx! {
                        ResultRow {
                            key: "sc{index}",
                            index,
                            item: CommandBarResultItem {
                                key: command.command.name().to_string(),
                                leading: "/".to_string(),
                                title: command.command.name().to_string(),
                                subtitle: command.description.clone(),
                                trailing: "\u{21b5}".to_string(),
                                ..Default::default()
                            },
                            selected: index == chat.list_selection(),
                            on_activate: move |()| chat.choose_list(index),
                            on_hover: move |()| chat.point_at_list(index),
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn ResumeMenu(chat: Chat) -> Element {
    let state = chat.resume_state();
    let resume = chat.resume.current();
    let note = match state {
        Some(ResumeMenuState::Loading) => Some(translate("agent-loading-sessions")),
        Some(ResumeMenuState::Empty) => Some(translate("agent-no-resumable-sessions")),
        Some(ResumeMenuState::NoMatch) => Some(translate("agent-no-matching-sessions")),
        _ => None,
    };
    let selected = chat.list_selection();
    let rows = resume.rows;
    let item_count = rows.len();
    let pinned_indices = if selected < item_count {
        vec![selected]
    } else {
        Vec::new()
    };
    rsx! {
        PromptPopup { on_dismiss: move |()| chat.dismiss_selector(),
            if let Some(note) = note {
                div { class: "px-3.5 py-2 text-sm text-muted-foreground", "{note}" }
            } else {
                VirtualList {
                    id: "chat-resume-virtual-list".to_string(),
                    role: "listbox".to_string(),
                    item_role: "option".to_string(),
                    item_count,
                    item_height: RESUME_ROW_HEIGHT,
                    viewport_height: RESUME_VIEWPORT_HEIGHT,
                    overscan: 4,
                    pinned_indices,
                    scroll_to_index: (selected < item_count).then_some(selected),
                    scroll_align: VirtualScrollAlign::Nearest,
                    render_row: move |vrow: VirtualListRow| {
                        let Some(item) = rows.get(vrow.index).cloned() else {
                            return rsx! {};
                        };
                        let index = vrow.index;
                        rsx! {
                            ResultRow {
                                index,
                                item,
                                selected: index == selected,
                                on_activate: move |()| chat.choose_list(index),
                                on_hover: move |()| chat.point_at_list(index),
                            }
                        }
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{ChatListKind, ChatListSelectionState, ChatResumeState};
    use crate::state::ChatUiState;
    use crate::ui::state::use_chat;
    use dioxus::core::VirtualDom;
    use vmux_ui::hooks::use_ui_state;

    #[component]
    fn LargeResumeFixture(count: usize, selected: usize) -> Element {
        let rows: Vec<CommandBarResultItem> = (0..count)
            .map(|index| CommandBarResultItem {
                key: format!("resume-{index}"),
                title: format!("Resumable Session #{index}"),
                ..Default::default()
            })
            .collect();
        let state = ChatUiState {
            resume: ChatResumeState {
                active: true,
                rows,
                total: count as u32,
                ..Default::default()
            },
            list_selection: Some(ChatListSelectionState {
                kind: ChatListKind::Session,
                index: selected as u32,
            }),
            ..Default::default()
        };
        let mut root = use_ui_state::<ChatUiState>().state;
        use_hook(move || {
            root.set(state);
        });
        let chat = use_chat("resume-test".into());
        rsx! { ResumeMenu { chat } }
    }

    #[test]
    fn resume_menu_bounds_dom_for_one_thousand_sessions_and_pins_selection() {
        let mut dom = VirtualDom::new_with_props(
            LargeResumeFixture,
            LargeResumeFixtureProps {
                count: 1_200,
                selected: 500,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);

        let mounted = html.matches("data-vmux-virtual-index=").count();
        assert!(html.contains("data-vmux-virtual-total=\"1200\""), "{html}");
        assert!(
            mounted > 0 && mounted < 30,
            "expected bounded ResumeMenu DOM (< 30 rows) for 1,200 sessions, got {mounted}"
        );
        assert!(html.contains("Resumable Session #500"), "{html}");
    }
}
