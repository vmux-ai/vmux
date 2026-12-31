#![allow(non_snake_case)]

use crate::event::{
    SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest, SpaceFormCloseRequest,
    SpaceFormInputRequest, SpaceFormOpenRequest, SpaceFormRegenerateRequest, SpaceFormState,
    SpaceOfflineModeRequest, SpaceRenameRequest, SpaceRow, SpacesUiState,
};
use dioxus::prelude::*;
use vmux_api::input::KeyContextRequest;
use vmux_contract::event::team::TeamProfileSwitchRequest;
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::dropdown::{ActionMenu, DropdownAlign, MenuItem};
use vmux_ui::components::input::ActionInput;
use vmux_ui::components::manager::{ManagerSelect, ManagerSelectItem};
use vmux_ui::hooks::{KeyClaimed, Unclaimed, send, use_key_claim, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_ui::theme::ThemeUiState, vmux_api::space::SpacesUiState, vmux_api::input::KeyClaimsUiState]
)]
pub(crate) struct SpacesPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<SpacesUiState>().state;
    let keys = use_key_claim(Unclaimed::Types, move || {
        if state().form.open {
            Vec::new()
        } else {
            vec!["spaces".to_string()]
        }
    });
    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });

    let current = state();
    let spaces = current.snapshot.spaces;
    let count = spaces.len();
    let selected = current.snapshot.selected as usize;
    let profiles = current.team.profiles;
    let form = current.form;
    let creating = form.open && form.space_id.is_none();
    let active_profile = profiles
        .iter()
        .find(|profile| profile.is_active)
        .map(|profile| profile.id.clone());
    let profile_items = profiles
        .iter()
        .map(|profile| ManagerSelectItem {
            value: profile.id.clone(),
            label: profile.name.clone(),
        })
        .collect::<Vec<_>>();

    rsx! {
        div {
            id: "spaces-root",
            tabindex: "0",
            class: "flex h-full min-h-0 flex-col bg-background text-foreground outline-none",
            onmounted: move |event| async move {
                if let Err(error) = event.set_focus(true).await {
                    tracing::warn!("focusing the space page failed: {error:?}");
                }
            },
            onkeydown: move |event| {
                let _ = KeyClaimed::from((&keys, &event, |_| form.open));
            },
            header { class: "flex min-h-13 flex-wrap items-center gap-2 border-b border-border/50 bg-background px-4 py-2",
                h1 { class: "text-sm font-semibold tracking-tight", {translate("spaces-title")} }
                span { class: "rounded-full border border-border/60 bg-card/70 px-2 py-0.5 text-[10px] tabular-nums text-muted-foreground",
                    {translate_with(
                        "common-items",
                        &[("count", TranslationValue::Number(count as i64))],
                    )}
                }
                div { class: "min-w-0 flex-1" }
                if !profile_items.is_empty() {
                    div { class: "w-36 max-w-full shrink-0",
                        ManagerSelect {
                            items: profile_items,
                            value: active_profile,
                            placeholder: translate("team-profile-name"),
                            onselect: move |profile_id| {
                                let _ = send(&TeamProfileSwitchRequest { profile_id });
                            },
                        }
                    }
                }
            }
            div { class: "min-h-0 flex-1 overflow-y-auto px-3 py-3 sm:px-4 sm:py-4",
                div { class: "mx-auto w-full max-w-5xl overflow-hidden rounded-lg border border-border/60 bg-card/45 divide-y divide-border/50",
                    if spaces.is_empty() && !creating {
                        div { class: "flex min-h-56 items-center justify-center text-sm text-muted-foreground", {translate("spaces-empty")} }
                    } else {
                        for (index, space) in spaces.iter().enumerate() {
                            SpaceRowView {
                                key: "{space.id}",
                                space: space.clone(),
                                selected: index == selected,
                                deletable: count > 1,
                                form: form.clone(),
                            }
                        }
                    }
                    if creating {
                        NewSpaceRow { form: form.clone() }
                    } else {
                        button {
                            r#type: "button",
                            class: "flex h-11 w-full items-center gap-2 px-3 text-left text-xs font-medium text-muted-foreground transition-colors hover:bg-foreground/[0.03] hover:text-foreground",
                            onclick: move |_| {
                                let _ = send(&SpaceFormOpenRequest {
                                    space_id: None,
                                    draft: String::new(),
                                });
                            },
                            LineIconView { icon: LineIcon::Plus, class: "size-3.5".to_string() }
                            span { {translate("common-add")} }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SpaceRowView(space: SpaceRow, selected: bool, deletable: bool, form: SpaceFormState) -> Element {
    let editing = form.open && form.space_id.as_deref() == Some(space.id.as_str());
    let active = space.is_active;
    let nav_id = space.id.clone();
    let rename_id = space.id.clone();
    let rename_name = space.to_string();
    let offline_id = space.id.clone();
    let offline_only = space.offline_only;
    let action_id = space.id.clone();
    let action_name = space.to_string();
    let profile = space.profile.clone();
    let row_class = if active {
        "group relative flex min-h-13 items-center bg-foreground/[0.045] px-3 shadow-[inset_2px_0_0_var(--foreground)]"
    } else if selected {
        "group relative flex min-h-13 items-center bg-foreground/[0.03] px-3"
    } else {
        "group relative flex min-h-13 items-center px-3 transition-colors hover:bg-foreground/[0.03]"
    };
    let tab_label = translate_with(
        "spaces-tabs",
        &[("count", TranslationValue::Number(space.tab_count as i64))],
    );

    rsx! {
        div { class: "{row_class}",
            button {
                r#type: "button",
                class: if editing {
                    "pointer-events-none absolute inset-0 z-0 rounded-md outline-none"
                } else {
                    "absolute inset-0 z-0 rounded-md outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/50"
                },
                title: space.to_string(),
                aria_label: space.to_string(),
                disabled: editing,
                onclick: move |_| {
                    let _ = send(&SpaceAttachRequest { space_id: nav_id.clone() });
                },
            }
            div { class: "pointer-events-none relative z-10 flex min-w-0 flex-1 items-center gap-2 sm:gap-3",
                IdentityOrb {
                    seed: space.id.clone(),
                    alt: space.to_string(),
                    class: "size-5 shrink-0".to_string(),
                }
                div { class: "flex min-w-0 flex-1 items-center gap-2",
                    if editing {
                        SpaceFormView { form: form.clone() }
                    } else {
                        button {
                            r#type: "button",
                            class: "pointer-events-auto min-w-0 cursor-text truncate rounded px-1 py-0.5 text-left text-sm font-medium text-foreground hover:bg-foreground/[0.06]",
                            title: translate("common-rename"),
                            onclick: move |event| {
                                event.stop_propagation();
                                let _ = send(&SpaceFormOpenRequest {
                                    space_id: Some(rename_id.clone()),
                                    draft: rename_name.clone(),
                                });
                            },
                            {space.to_string()}
                        }
                    }
                    if active {
                        span { class: "inline-flex shrink-0 items-center gap-1 rounded-full border border-border/70 bg-foreground/[0.05] px-2 py-0.5 text-[9px] font-medium text-foreground/85",
                            span { class: "size-1.5 rounded-full bg-foreground" }
                            {translate("common-active")}
                        }
                    }
                    if offline_only {
                        button {
                            r#type: "button",
                            class: "pointer-events-auto inline-flex shrink-0 items-center gap-1 rounded-full border border-border/80 bg-foreground/[0.06] px-2 py-0.5 text-[9px] font-medium text-foreground transition-colors hover:bg-foreground/[0.10]",
                            title: translate("space-offline-hint"),
                            onclick: move |event| {
                                event.stop_propagation();
                                let _ = send(&SpaceOfflineModeRequest {
                                    space_id: offline_id.clone(),
                                    offline_only: false,
                                });
                            },
                            LineIconView { icon: LineIcon::ShieldCheck, class: "size-3 shrink-0".to_string() }
                            {translate("space-offline-badge")}
                        }
                    }
                }
                span { class: "hidden shrink-0 rounded-full bg-foreground/[0.045] px-2 py-0.5 text-[10px] text-muted-foreground sm:inline-flex", "{profile}" }
                span { class: "shrink-0 text-right text-[10px] tabular-nums text-muted-foreground sm:w-14", "{tab_label}" }
                div { class: "pointer-events-auto",
                    SpaceActions {
                        space_id: action_id,
                        name: action_name,
                        offline_only,
                        deletable,
                    }
                }
            }
        }
    }
}

#[component]
fn SpaceActions(space_id: String, name: String, offline_only: bool, deletable: bool) -> Element {
    let mut open = use_signal(|| false);
    let rename_id = space_id.clone();
    let offline_id = space_id.clone();
    let delete_id = space_id;
    let offline_label = if offline_only {
        translate("space-offline-disable")
    } else {
        translate("space-offline-enable")
    };
    rsx! {
        ActionMenu {
            open: open(),
            label: translate("common-open"),
            align: DropdownAlign::End,
            subtle: true,
            popup_class: "w-44 p-1".to_string(),
            on_open_change: move |next| open.set(next),
            MenuItem {
                icon: Some(LineIcon::ShieldCheck),
                label: offline_label,
                onclick: move |_| {
                    open.set(false);
                    let _ = send(&SpaceOfflineModeRequest {
                        space_id: offline_id.clone(),
                        offline_only: !offline_only,
                    });
                },
            }
            MenuItem {
                icon: Some(LineIcon::Pencil),
                label: translate("common-rename"),
                onclick: move |_| {
                    open.set(false);
                    let _ = send(&SpaceFormOpenRequest {
                        space_id: Some(rename_id.clone()),
                        draft: name.clone(),
                    });
                },
            }
            if deletable {
                MenuItem {
                    icon: Some(LineIcon::Trash),
                    label: translate("common-delete"),
                    destructive: true,
                    onclick: move |_| {
                        open.set(false);
                        let _ = send(&SpaceDeleteRequest { space_id: delete_id.clone() });
                    },
                }
            }
        }
    }
}

#[component]
fn NewSpaceRow(form: SpaceFormState) -> Element {
    rsx! {
        div { class: "flex min-h-14 items-center gap-3 bg-foreground/[0.035] px-3 py-2.5 shadow-[inset_2px_0_0_var(--foreground)]",
            LineIconView { icon: LineIcon::Planet, class: "size-4 shrink-0 text-foreground/80".to_string() }
            SpaceFormView { form }
        }
    }
}

#[component]
fn SpaceFormView(form: SpaceFormState) -> Element {
    let mut finished = use_signal(|| false);
    let submit_form = form.clone();
    let placeholder = if form.suggestion.is_empty() {
        translate("spaces-new-placeholder")
    } else {
        SpaceRow {
            name: form.suggestion.clone(),
            ..Default::default()
        }
        .to_string()
    };
    rsx! {
        ActionInput {
            value: form.draft,
            placeholder,
            aria_label: translate("spaces-new-placeholder"),
            action_label: translate("common-refresh"),
            class: "pointer-events-auto h-8 flex-1 rounded-md bg-background/70 ring-1 ring-inset ring-foreground/[0.10] focus-within:ring-primary/35".to_string(),
            input_class: "px-2.5 text-sm text-foreground".to_string(),
            autofocus: true,
            select_all: true,
            selection_key: form.suggestion,
            onclick: move |event: MouseEvent| event.stop_propagation(),
            oninput: move |event: FormEvent| {
                let _ = send(&SpaceFormInputRequest { draft: event.value() });
            },
            onkeydown: move |event: KeyboardEvent| {
                event.stop_propagation();
                match event.key() {
                    Key::Enter if !finished() => {
                        event.prevent_default();
                        finished.set(true);
                        let mut name = submit_form.draft.trim().to_string();
                        if name.is_empty() && submit_form.space_id.is_none() {
                            name.clone_from(&submit_form.suggestion);
                        }
                        match &submit_form.space_id {
                            Some(space_id) if !name.is_empty() => {
                                let _ = send(&SpaceRenameRequest {
                                    space_id: space_id.clone(),
                                    name,
                                });
                            }
                            Some(_) => {}
                            None => {
                                let _ = send(&SpaceCreateRequest { name });
                            }
                        }
                        let _ = send(&SpaceFormCloseRequest);
                    }
                    Key::Escape if !finished() => {
                        event.prevent_default();
                        finished.set(true);
                        let _ = send(&SpaceFormCloseRequest);
                    }
                    _ => {}
                }
            },
            onblur: move |_| {
                if !finished() {
                    finished.set(true);
                    let _ = send(&SpaceFormCloseRequest);
                }
            },
            onaction: move |_| {
                let _ = send(&SpaceFormRegenerateRequest);
            },
            LineIconView { icon: LineIcon::RefreshCw, class: "size-3.5".to_string() }
        }
    }
}
