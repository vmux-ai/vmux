use crate::event::{ActiveSession, LayoutOverlayEvent};
use dioxus::prelude::*;
use vmux_api::bookmark::BookmarkTextInputRequest;
use vmux_contract::event::space::{
    SpaceAttachRequest, SpaceDeleteRequest, SpaceFormCloseRequest, SpaceFormInputRequest,
    SpaceFormOpenRequest, SpaceFormRegenerateRequest, SpaceFormState, SpaceOfflineModeRequest,
    SpaceOpenPageRequest, SpaceRenameRequest, SpaceRow, SpacesListEvent,
};
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::context_menu::{ContextMenuContent, ContextMenuItem, ContextMenuTrigger};
use vmux_ui::components::dropdown::DropdownPopup;
use vmux_ui::components::input::ActionInput;
use vmux_ui::components::motion::Collapsible;
use vmux_ui::components::sheet::{SHEET_SECTION, SheetHeaderAction, SheetHeaderChevron};
use vmux_ui::hooks::{send, use_versioned_effect_from_current};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::ui::LayoutDropdown;
use crate::ui::active_session::ActiveSessionPanel;
use crate::ui::bookmark::LayoutContextMenu;
use crate::ui::state::LayoutUi;

#[component]
pub(super) fn SideSheetSpaceCard(
    space: SpaceRow,
    spaces: SpacesListEvent,
    form: SpaceFormState,
    active_session: Option<ActiveSession>,
) -> Element {
    let mut expanded = use_signal(|| true);
    let content_class = if expanded() { "overflow-visible" } else { "" };
    rsx! {
        div { class: SHEET_SECTION,
            SideSheetSpaceRow {
                space,
                spaces,
                form,
                expanded: expanded(),
                on_toggle: move |_| expanded.set(!expanded()),
            }
            Collapsible {
                expanded: expanded(),
                content_class: content_class.to_string(),
                if let Some(session) = active_session {
                    ActiveSessionPanel { session }
                }
            }
        }
    }
}

#[component]
fn SideSheetSpaceRow(
    space: SpaceRow,
    spaces: SpacesListEvent,
    form: SpaceFormState,
    expanded: bool,
    on_toggle: EventHandler<()>,
) -> Element {
    let mut open = use_signal(|| false);
    let editing = form.open && form.space_id.as_deref() == Some(space.id.as_str());
    let menu_id = space.id.clone();
    let menu_name = space.name.clone();
    let offline_id = space.id.clone();
    let context_offline_id = space.id.clone();
    let offline_only = space.offline_only;
    let deletable = spaces.spaces.len() > 1;

    rsx! {
        LayoutDropdown {
            id: "space-switch".to_string(),
            open: open(),
            on_dismiss: move |_| open.set(false),
            LayoutContextMenu {
                ContextMenuTrigger { div {
                        class: "group relative flex w-full cursor-pointer items-center rounded-md px-2 py-1.5 text-foreground @max-[12rem]:px-1",
                        button {
                            r#type: "button",
                            class: if editing {
                                "pointer-events-none absolute inset-0 z-0 rounded outline-none"
                            } else {
                                "absolute inset-0 z-0 rounded outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60"
                            },
                            title: space.display_name(),
                            aria_label: space.display_name(),
                            disabled: editing,
                            onclick: move |_| on_toggle.call(()),
                        }
                        div { class: "pointer-events-none relative z-10 flex min-w-0 flex-1 items-center gap-2 @max-[12rem]:gap-1",
                            div { class: "pointer-events-auto",
                                SheetHeaderAction {
                                    label: translate("spaces-switch"),
                                    active: open(),
                                    onclick: move |event: MouseEvent| {
                                        event.stop_propagation();
                                        open.set(!open());
                                    },
                                    IdentityOrb {
                                        seed: space.identity_seed().to_string(),
                                        alt: space.display_name(),
                                        class: "size-4 shrink-0".to_string(),
                                    }
                                }
                            }
                            if editing {
                                SpaceRenameInput { form: form.clone() }
                            } else {
                                button {
                                    r#type: "button",
                                    class: "pointer-events-auto h-6 min-w-0 flex-1 truncate px-1.5 py-0 text-left text-ui font-medium text-foreground outline-none hover:text-foreground/80 focus-visible:underline @max-[12rem]:text-ui-xs",
                                    aria_haspopup: "menu",
                                    aria_expanded: open(),
                                    onclick: move |event| {
                                        event.stop_propagation();
                                        open.set(!open());
                                    },
                                    {space.display_name()}
                                }
                            }
                            if offline_only && !editing {
                                button {
                                    r#type: "button",
                                    class: "pointer-events-auto inline-flex h-5 shrink-0 items-center gap-1 rounded-full border border-border/80 bg-foreground/[0.06] px-1.5 text-[10px] font-medium text-foreground transition-colors hover:bg-foreground/[0.11]",
                                    title: translate("space-offline-hint"),
                                    aria_label: translate("space-offline-badge"),
                                    onclick: move |event: MouseEvent| {
                                        event.stop_propagation();
                                        let _ = send(&SpaceOfflineModeRequest {
                                            space_id: offline_id.clone(),
                                            offline_only: false,
                                        });
                                    },
                                    LineIconView { icon: LineIcon::ShieldCheck, class: "size-3 shrink-0".to_string() }
                                    span { class: "@max-[18rem]:hidden", {translate("space-offline-badge")} }
                                }
                            }
                            div { class: "pointer-events-auto",
                                SheetHeaderChevron {
                                    expanded,
                                    label: if expanded {
                                        translate("common-collapse")
                                    } else {
                                        translate("common-expand")
                                    },
                                    onclick: move |event: MouseEvent| {
                                        event.stop_propagation();
                                        on_toggle.call(());
                                    },
                                }
                            }
                        }
                    }
                }
                ContextMenuContent {
                    ContextMenuItem {
                        index: 0usize,
                        on_select: move |_: String| {
                            open.set(false);
                            let _ = send(&SpaceOfflineModeRequest {
                                space_id: context_offline_id.clone(),
                                offline_only: !offline_only,
                            });
                        },
                        if offline_only {
                            {translate("space-offline-disable")}
                        } else {
                            {translate("space-offline-enable")}
                        }
                    }
                    ContextMenuItem {
                        index: 1usize,
                        on_select: move |_: String| {
                            open.set(false);
                            let _ = send(&SpaceFormOpenRequest {
                                space_id: Some(menu_id.clone()),
                                draft: menu_name.clone(),
                            });
                        },
                        {translate("common-rename")}
                    }
                }
            }
            if open() {
                DropdownPopup { match_width: true, horizontal_inset: 8.0, class: "isolate p-1.5 outline-none",
                    for choice in spaces.spaces {
                        SpaceChoice {
                            key: "{choice.id}",
                            space: choice,
                            deletable,
                            onselect: move |_| open.set(false),
                        }
                    }
                    div { class: "my-1 h-px bg-foreground/[0.08]" }
                    button {
                        r#type: "button",
                        class: "flex h-8 w-full items-center gap-2 rounded-md px-2 text-left text-[11px] text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground",
                        onclick: move |_| {
                            open.set(false);
                            let _ = send(&SpaceOpenPageRequest { create: true });
                        },
                        LineIconView { icon: LineIcon::Plus, class: "size-3.5 shrink-0".to_string() }
                        span { {translate("common-add")} }
                    }
                }
            }
        }
    }
}

#[component]
fn SpaceChoice(space: SpaceRow, deletable: bool, onselect: EventHandler<()>) -> Element {
    let select_id = space.id.clone();
    let delete_id = space.id.clone();
    rsx! {
        div {
            class: if space.is_active {
                "group relative flex h-8 w-full items-center rounded-md bg-foreground/[0.07] text-left text-[11px] text-foreground"
            } else {
                "group relative flex h-8 w-full items-center rounded-md text-left text-[11px] text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground"
            },
            button {
                r#type: "button",
                class: "absolute inset-0 z-0 rounded-md outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60",
                aria_label: space.display_name(),
                onclick: move |_| {
                    onselect.call(());
                    let _ = send(&SpaceAttachRequest { space_id: select_id.clone() });
                },
            }
            div { class: "pointer-events-none relative z-10 flex min-w-0 flex-1 items-center gap-2 px-2",
                IdentityOrb {
                    seed: space.identity_seed().to_string(),
                    alt: space.display_name(),
                    class: "size-4 shrink-0".to_string(),
                }
                span { class: "min-w-0 flex-1 truncate", {space.display_name()} }
                if space.offline_only {
                    LineIconView { icon: LineIcon::ShieldCheck, class: "size-3 shrink-0 text-foreground/75".to_string() }
                }
                if deletable {
                    div { class: "pointer-events-auto relative size-6 shrink-0",
                        if space.is_active {
                            LineIconView {
                                icon: LineIcon::Check,
                                class: "absolute inset-1 size-4 transition-opacity group-hover:opacity-0 group-focus-within:opacity-0".to_string(),
                            }
                        }
                        button {
                            r#type: "button",
                            class: "absolute inset-0 flex items-center justify-center rounded-md text-muted-foreground opacity-0 transition-opacity hover:bg-destructive/10 hover:text-destructive group-hover:opacity-100 focus-visible:opacity-100",
                            aria_label: translate("common-delete"),
                            onclick: move |event| {
                                event.prevent_default();
                                event.stop_propagation();
                                let _ = send(&SpaceDeleteRequest { space_id: delete_id.clone() });
                            },
                            LineIconView { icon: LineIcon::Trash, class: "size-3.5".to_string() }
                        }
                    }
                } else if space.is_active {
                    LineIconView { icon: LineIcon::Check, class: "size-3.5 shrink-0".to_string() }
                }
            }
        }
    }
}

#[component]
fn SpaceRenameInput(form: SpaceFormState) -> Element {
    let mut finished = use_signal(|| false);
    let submission = SpaceRenameSubmission(form.clone());
    let enter = submission.clone();
    let blur = submission.clone();
    let dismiss_revision = LayoutUi::current().use_selector(|state| state.overlay_dismiss_revision);
    use_versioned_effect_from_current(
        *dismiss_revision.peek(),
        move || Some((dismiss_revision(), ())),
        move |()| {
            if !finished() {
                finished.set(true);
                let _ = send(&BookmarkTextInputRequest { active: false });
                let _ = send(&SpaceFormCloseRequest);
            }
        },
    );
    use_effect(move || {
        let _ = send(&LayoutOverlayEvent {
            id: "space-name-input".to_string(),
            active: true,
            ..Default::default()
        });
    });
    use_drop(move || {
        let _ = send(&BookmarkTextInputRequest { active: false });
        let _ = send(&LayoutOverlayEvent {
            id: "space-name-input".to_string(),
            active: false,
            ..Default::default()
        });
    });
    rsx! {
        ActionInput {
            value: form.draft,
            placeholder: String::new(),
            aria_label: translate("spaces-new-placeholder"),
            action_label: translate("common-refresh"),
            class: "pointer-events-auto h-6 min-w-0 flex-1 rounded bg-background/70 ring-1 ring-inset ring-primary/40".to_string(),
            input_class: "px-1.5 text-ui font-medium text-foreground".to_string(),
            autofocus: true,
            select_all: true,
            selection_key: form.suggestion,
            onfocus: move |_| {
                let _ = send(&BookmarkTextInputRequest { active: true });
            },
            onclick: move |event: MouseEvent| event.stop_propagation(),
            oninput: move |event: FormEvent| {
                let _ = send(&SpaceFormInputRequest { draft: event.value() });
            },
            onkeydown: move |event: KeyboardEvent| match event.key() {
                Key::Enter if !finished() => {
                    event.prevent_default();
                    finished.set(true);
                    let _ = send(&BookmarkTextInputRequest { active: false });
                    enter.submit();
                }
                Key::Escape if !finished() => {
                    event.prevent_default();
                    finished.set(true);
                    let _ = send(&BookmarkTextInputRequest { active: false });
                    let _ = send(&SpaceFormCloseRequest);
                }
                _ => {}
            },
            onblur: move |_| {
                let _ = send(&BookmarkTextInputRequest { active: false });
                if !finished() {
                    finished.set(true);
                    blur.submit();
                }
            },
            onaction: move |_| {
                let _ = send(&SpaceFormRegenerateRequest);
            },
            LineIconView { icon: LineIcon::RefreshCw, class: "size-3.5".to_string() }
        }
    }
}

#[derive(Clone)]
struct SpaceRenameSubmission(SpaceFormState);

impl SpaceRenameSubmission {
    fn submit(&self) {
        let name = self.0.draft.trim().to_string();
        if let Some(space_id) = self.0.space_id.as_ref()
            && !name.is_empty()
        {
            let _ = send(&SpaceRenameRequest {
                space_id: space_id.clone(),
                name,
            });
        }
        let _ = send(&SpaceFormCloseRequest);
    }
}
