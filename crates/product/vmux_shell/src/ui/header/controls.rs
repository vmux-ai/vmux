#![allow(non_snake_case)]

use std::time::{SystemTime, UNIX_EPOCH};

use dioxus::prelude::*;
use vmux_api::address::PageAddress;
use vmux_contract::event::team::{
    ProfileRow, TeamMemberRow, TeamOpenRequest, TeamProfileCreateRequest, TeamProfileSwitchRequest,
};
use vmux_ui::components::address::AddressTrail;
use vmux_ui::components::avatar::Avatar;
use vmux_ui::components::dropdown::{DropdownAlign, DropdownOption, DropdownPopup};
use vmux_ui::components::page_address::AddressSurface;
use vmux_ui::hooks::{send, use_ui_selector};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::event::{HeaderAddressFocusRequest, LayoutOverlayEvent, LayoutOverlayKind, StackRow};
use crate::ui::LayoutDropdown;
use crate::ui::state::LayoutUi;

#[component]
pub(super) fn NavButton(
    label: String,
    #[props(default)] disabled: bool,
    onclick: EventHandler<MouseEvent>,
    children: Element,
) -> Element {
    let class = if disabled {
        "flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground/40 transition-colors cursor-default"
    } else {
        "cursor-pointer flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-glass-hover hover:text-foreground active:bg-glass-active active:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            aria_label: "{label}",
            title: "{label}",
            disabled,
            class,
            onclick: move |event| {
                if !disabled {
                    onclick.call(event);
                }
            },
            {children}
        }
    }
}

#[component]
pub(super) fn HeaderAddressBar(
    active_row: Option<StackRow>,
    bg_color: Option<String>,
    page_address: Option<PageAddress>,
) -> Element {
    let url = active_row
        .as_ref()
        .map(|row| row.url.clone())
        .or_else(|| page_address.as_ref().map(|address| address.url.clone()))
        .unwrap_or_default();
    let fallback = rsx! { HeaderAddressReadout { active_row, bg_color, page_address } };
    rsx! { AddressSurface {
        url,
        onactivate: move |_| { let _ = send(&HeaderAddressFocusRequest); },
        {fallback}
    } }
}

#[component]
fn HeaderAddressReadout(
    active_row: Option<StackRow>,
    bg_color: Option<String>,
    page_address: Option<PageAddress>,
) -> Element {
    let dismiss_revision = use_ui_selector(use_context::<LayoutUi>().binding, |state| {
        state.overlay_dismiss_revision
    })();
    if let Some(address) = page_address {
        return rsx! {
            div { class: "flex h-8 min-w-0 flex-1 items-center",
                AddressTrail { state: address, dismiss_revision, onpopup: move |active| { let _ = send(&LayoutOverlayEvent { id: "page-address".to_string(), active, kind: LayoutOverlayKind::Popover }); } }
            }
        };
    }
    let has_content = active_row.as_ref().is_some_and(|row| !row.url.is_empty());
    let address = active_row.map(|row| row.address).unwrap_or_default();
    let empty_class = if bg_color.is_some() {
        "opacity-50"
    } else {
        "text-muted-foreground"
    };

    rsx! {
        div {
            class: "flex h-8 min-w-0 flex-1 cursor-pointer items-center gap-2",
            if !has_content {
                span { class: "truncate text-ui {empty_class}", {translate("layout-new-stack")} }
            } else {
                if !address.origin.is_empty() {
                    span {
                        class: "shrink-0 rounded-full bg-foreground/10 px-2 py-0.5 text-ui leading-tight",
                        "{address.origin}"
                    }
                }
                span { class: "truncate-fade min-w-0 flex-1 text-ui", title: "{address.rest}", "{address.rest}" }
            }
        }
    }
}

#[component]
pub(super) fn TeamFacepile(user: Option<TeamMemberRow>, profiles: Vec<ProfileRow>) -> Element {
    let mut open = use_signal(|| false);
    if user.is_none() {
        return rsx! {};
    }
    rsx! {
        div {
            class: "flex shrink-0 items-center pl-1.5 pr-1 sm:pl-3 sm:pr-3",
            if let Some(user) = user {
                LayoutDropdown {
                    id: "profiles",
                    keyboard_navigation: true,
                    open: open(),
                    on_dismiss: move |_| open.set(false),
                    class: "shrink-0",
                button {
                    r#type: "button",
                    "data-vmux-dropdown-trigger": "true",
                    class: "flex items-center gap-1.5 rounded-full border border-border/60 bg-background/75 p-0.5 cursor-pointer transition-colors hover:border-foreground/20 hover:bg-foreground/[0.05] sm:pl-0.5 sm:pr-2.5",
                    title: translate("team-profiles"),
                    onclick: move |_| {
                        open.set(!open());
                    },
                    Avatar {
                        src: None,
                        seed: user.name.clone(),
                        background: user.color.clone(),
                        alt: user.name.clone(),
                        class: "size-5 text-[9px]",
                    }
                    span { class: "hidden whitespace-nowrap text-xs font-medium text-foreground sm:inline", "{user.name}" }
                }
                if open() {
                    DropdownPopup { align: DropdownAlign::End, class: "w-64 max-w-[calc(100vw-1rem)] p-1.5",
                        for profile in profiles {
                            DropdownOption {
                                key: "{profile.id}",
                                label: profile.name.clone(),
                                selected: profile.is_active,
                                onclick: move |_| {
                                    open.set(false);
                                    if !profile.is_active { let _ = send(&TeamProfileSwitchRequest { profile_id: profile.id.clone() }); }
                                },
                                leading: rsx! { Avatar { src: None, seed: profile.name.clone(), background: profile.color, alt: profile.name, class: "size-5 text-[8px]" } },
                            }
                        }
                        DropdownOption {
                            label: translate("team-ephemeral-profile"),
                            selected: false,
                            onclick: move |_| {
                                open.set(false);
                                let stamp = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .map(|d| d.as_secs() % 10000)
                                    .unwrap_or(0);
                                let _ = send(&TeamProfileCreateRequest {
                                    name: format!("Ephemeral {stamp}"),
                                });
                            },
                            leading: rsx! {
                                LineIconView {
                                    icon: LineIcon::ShieldCheck,
                                    class: "size-4 shrink-0 text-muted-foreground".to_string(),
                                }
                            },
                        }
                        DropdownOption { label: translate("team-profiles"), selected: false,
                            onclick: move |_| { open.set(false); let _ = send(&TeamOpenRequest); },
                        }
                    }
                }
                }
            }
        }
    }
}
