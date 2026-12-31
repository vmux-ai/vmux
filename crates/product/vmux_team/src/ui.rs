#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::open_target::{OpenRequest, OpenTarget};
use vmux_api::team::{
    ProfileRow, TeamAccountCancelRequest, TeamAccountConnectRequest, TeamAccountDisconnectRequest,
    TeamAccountError, TeamAccountState, TeamAgentPresentation, TeamAgentSubtitle, TeamMemberRow,
    TeamProfileCreateRequest, TeamProfileError, TeamProfileForm, TeamProfileFormCloseRequest,
    TeamProfileFormInputRequest, TeamProfileFormOpenRequest, TeamProfileImportRequest,
    TeamProfileKeepLocalRequest, TeamProfileSwitchRequest, TeamProfileSyncRequest,
    TeamProfileUpdateRequest, TeamProfileUseRemoteRequest, TeamProfilesRetryRequest, TeamUiState,
};
use vmux_ui::components::avatar::{Avatar, ProviderThumbnail};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::dropdown::{DropdownAlign, DropdownOption, DropdownSelector};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::switch::{Switch, SwitchThumb};

use vmux_ui::favicon::{FaviconUrl, ResolvedFavicon};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, vmux_api::team::TeamUiState]
)]
pub(crate) struct TeamPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let team = use_ui_state::<TeamUiState>().state;

    let TeamUiState {
        profiles,
        active_profile,
        agents,
        profile_form,
        account,
        ..
    } = team();

    rsx! {
        div {
            class: "flex h-full min-h-0 flex-col bg-background text-foreground",
            div { class: "min-h-0 flex-1 overflow-y-auto px-5 py-5",
                div { class: "mx-auto w-full max-w-4xl",
                    if let Some(account) = account {
                        AccountSection { state: account }
                    }
                    ProfileSection { profiles, active: active_profile, form: profile_form }
                    if !agents.is_empty() {
                        section {
                            div { class: "mb-2.5 px-0.5 text-[11px] font-medium uppercase tracking-[0.06em] text-muted-foreground", {translate("team-agent")} }
                            div { class: "overflow-hidden rounded-lg border border-border/60 bg-card/45 divide-y divide-border/50",
                                for agent in agents.iter() {
                                    AgentRow { key: "{agent.member.id}", presentation: agent.clone() }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AccountSection(state: TeamAccountState) -> Element {
    let connect_id = state.account_id.clone();
    let disconnect_id = state.account_id.clone();
    let cancel_id = state.account_id.clone();
    let connection_id = state.connection_id.clone().unwrap_or_default();
    let selection = state.clone();
    let status = if state.connected {
        "team-account-connected"
    } else if state.server_account_id.is_some() {
        "team-account-linked"
    } else {
        "team-account-local"
    };
    rsx! {
        section { class: "mb-6 max-w-xl",
            div { class: "mb-2.5 px-0.5 text-[11px] font-medium uppercase tracking-[0.06em] text-muted-foreground",
                {translate("team-account")}
            }
            div { class: "rounded-lg border border-border/60 bg-card/45 p-3.5",
            div { class: "flex items-center justify-between gap-3",
                span { class: "text-sm text-muted-foreground", {translate(status)} }
                div { class: "flex items-center gap-2",
                    if state.pending {
                        span { class: "h-4 w-20 animate-pulse rounded bg-foreground/10", aria_label: translate("team-account-connecting") }
                        if state.can_cancel {
                            button { r#type: "button", class: "rounded-md px-3 py-1.5 text-xs text-muted-foreground hover:bg-foreground/5",
                                onclick: move |_| { let _ = send(&TeamAccountCancelRequest { account_id: cancel_id.clone(), connection_id: connection_id.clone() }); },
                                {translate("common-cancel")}
                            }
                        }
                    } else {
                        if !state.connected && state.cloud_available {
                            button { id: "connect-account", r#type: "button", class: "rounded-md border border-border/70 bg-card/80 px-3 py-1.5 text-xs font-medium text-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.06]", disabled: state.sync_pending,
                                onclick: move |_| { let _ = send(&TeamAccountConnectRequest { account_id: connect_id.clone() }); },
                                {translate("team-account-connect")}
                            }
                        }
                        if state.server_account_id.is_some() {
                            button { id: "disconnect-account", r#type: "button", class: "rounded-md px-3 py-1.5 text-xs text-muted-foreground hover:bg-foreground/5 hover:text-foreground", disabled: state.sync_pending,
                                onclick: move |_| { let _ = send(&TeamAccountDisconnectRequest { account_id: disconnect_id.clone() }); },
                                {translate("team-account-disconnect")}
                            }
                        }
                    }
                }
            }
            if let (Some(code), Some(uri)) = (state.user_code, state.verification_uri) {
                div { class: "mt-3 flex items-center gap-3 rounded-md border border-border/60 bg-background/70 px-3 py-2",
                    code { class: "font-mono text-base tracking-widest", "{code}" }
                    button { id: "verify-account", r#type: "button", class: "text-xs font-medium text-foreground underline underline-offset-2",
                        onclick: move |_| {
                            let _ = send(&OpenRequest {
                                value: uri.clone(),
                                open: Some(OpenTarget::InNewStack),
                            });
                        },
                        {translate("team-account-verify")}
                    }
                }
            }
            if state.server_account_id.is_some() && state.profile_id.is_some() {
                label { class: "mt-3 flex items-center gap-2 px-0.5 text-sm",
                    Switch { id: "profile-sync-enabled", checked: Some(state.sync_enabled), disabled: state.pending || state.sync_pending || (state.remote_deleted && !state.sync_enabled),
                        on_checked_change: move |enabled| {
                            if let Some(profile_id) = &selection.profile_id {
                                let _ = send(&TeamProfileSyncRequest { account_id: selection.account_id.clone(), binding_revision: selection.binding_revision, profile_id: profile_id.clone(), enabled });
                            }
                        },
                        SwitchThumb {}
                    }
                    {translate("team-account-sync-profile")}
                }
                p { class: "mt-1 px-0.5 text-xs text-muted-foreground", if state.transfer_available { {translate("profile-sync-note")} } else { {translate("team-account-sync-note")} } }
            }
            if state.sync_enabled {
                p { class: "mt-2 text-xs text-muted-foreground",
                    if state.transfer_conflicted { {translate("profile-sync-conflict")} }
                    else if state.transfer_active { {translate("profile-sync-active")} }
                    else if state.transfer_pending { {translate("profile-sync-pending")} }
                    else if state.remote_revision > 0 { {translate("profile-sync-current")} }
                }
            }
            if state.transfer_conflicted {
                if let Some(profile_id) = state.profile_id.clone() {
                    div { class: "mt-2 flex gap-2",
                        button { r#type: "button", class: "text-xs text-primary hover:underline",
                            disabled: !state.transfer_available || !state.sync_enabled || state.remote_deleted,
                            onclick: { let account_id = state.account_id.clone(); let profile_id = profile_id.clone(); let binding_revision = state.binding_revision; let local_revision = state.local_revision; let remote_revision = state.remote_revision; let conflict_id = state.conflict_id.clone().unwrap_or_default(); move |_| { let _ = send(&TeamProfileKeepLocalRequest { account_id: account_id.clone(), profile_id: profile_id.clone(), binding_revision, local_revision, remote_revision, conflict_id: conflict_id.clone() }); } },
                            {translate("profile-sync-keep-local")}
                        }
                        button { r#type: "button", class: "text-xs text-primary hover:underline",
                            disabled: !state.transfer_available || !state.sync_enabled || (!state.remote_deleted && state.remote_name.is_none()),
                            onclick: { let account_id = state.account_id.clone(); let binding_revision = state.binding_revision; let local_revision = state.local_revision; let remote_revision = state.remote_revision; let conflict_id = state.conflict_id.clone().unwrap_or_default(); move |_| { let _ = send(&TeamProfileUseRemoteRequest { account_id: account_id.clone(), profile_id: profile_id.clone(), binding_revision, local_revision, remote_revision, conflict_id: conflict_id.clone() }); } },
                            {translate("profile-sync-use-remote")}
                        }
                    }
                }
            }
            if !state.remote_profiles.is_empty() {
                div { class: "mt-3 space-y-1",
                    div { class: "text-xs font-medium", {translate("profile-sync-remote-profiles")} }
                    for profile in &state.remote_profiles {
                        div { class: "flex items-center justify-between text-xs",
                            span { "{profile.name}" }
                            if !profile.deleted {
                                button { r#type: "button", class: "text-primary hover:underline",
                                    disabled: !state.transfer_available,
                                    onclick: { let account_id = state.account_id.clone(); let profile_id = profile.id.clone(); let binding_revision = state.binding_revision; let remote_revision = profile.revision; move |_| { let _ = send(&TeamProfileImportRequest { account_id: account_id.clone(), profile_id: profile_id.clone(), binding_revision, remote_revision }); } },
                                    {translate("profile-sync-import")}
                                }
                            } else { span { {translate("profile-sync-deleted")} } }
                        }
                    }
                }
            }
            if let Some(error) = state.error {
                AccountError { error }
            }
            }
        }
    }
}

#[component]
fn AccountError(error: TeamAccountError) -> Element {
    let message = match error {
        TeamAccountError::Unavailable => "team-account-unavailable",
        TeamAccountError::SaveFailed => "team-account-save-failed",
        TeamAccountError::AccountMismatch => "team-account-mismatch",
        TeamAccountError::AccessDenied => "team-account-denied",
        TeamAccountError::Expired => "team-account-expired",
        TeamAccountError::NotLinked => "team-account-not-linked",
    };
    rsx! { p { class: "mt-2 px-0.5 text-xs text-destructive", role: "alert", {translate(message)} } }
}

#[component]
fn ProfileSection(
    profiles: Vec<ProfileRow>,
    active: Option<ProfileRow>,
    form: Option<TeamProfileForm>,
) -> Element {
    let profile_count = profiles.len();
    let active_id = active
        .as_ref()
        .map(|profile| profile.id.clone())
        .unwrap_or_default();
    let switch_active_id = active_id.clone();
    let edit_active_id = active_id.clone();
    let mut profile_open = use_signal(|| false);

    rsx! {
        section { class: "mb-6",
            div { class: "mb-2.5 flex items-center justify-between px-0.5",
                div { class: "text-[11px] font-medium uppercase tracking-[0.06em] text-muted-foreground", {translate("team-you")} }
            }
            div { class: "flex max-w-xl flex-col gap-2",
                if let Some(form) = form.as_ref().filter(|form| form.profile_id.is_some()) {
                    div { class: "flex h-12 items-center rounded-lg border border-border/70 bg-card/60 px-2",
                        ProfileFormView {
                            form: form.clone(),
                            color: active.as_ref().map(|profile| profile.color.clone()).unwrap_or_default(),
                        }
                    }
                } else if let Some(active) = active.clone() {
                    div { class: "flex items-stretch rounded-lg border border-border/60 bg-card/45 p-1",
                        div { class: "min-w-0 flex-1",
                            DropdownSelector {
                                label: active.name.clone(),
                                title: active.id.clone(),
                                open: profile_open(),
                                active: true,
                                align: DropdownAlign::Start,
                                class: "w-full min-w-0".to_string(),
                                trigger_class: "h-10 w-full justify-start bg-transparent px-2 hover:bg-foreground/[0.055]".to_string(),
                                popup_class: "max-h-80 min-w-64 overflow-y-auto p-1".to_string(),
                                on_open_change: move |next| profile_open.set(next),
                                on_dismiss: move |_| profile_open.set(false),
                                leading: rsx! {
                                    Avatar {
                                        src: None,
                                        seed: active.id.clone(),
                                        background: active.color.clone(),
                                        alt: active.name.clone(),
                                        class: "size-7",
                                    }
                                },
                                for profile in profiles.iter().cloned() {
                                    {
                                        let selected = profile.id == active_id;
                                        let profile_id = profile.id.clone();
                                        let selected_profile_id = profile_id.clone();
                                        let active_profile_id = switch_active_id.clone();
                                        rsx! {
                                            DropdownOption {
                                                key: "profile-{profile.id}",
                                                label: profile.name.clone(),
                                                secondary: profile.id.clone(),
                                                selected,
                                                onclick: move |_| {
                                                    profile_open.set(false);
                                                    if selected_profile_id != active_profile_id {
                                                        let _ = send(&TeamProfileSwitchRequest {
                                                            profile_id: selected_profile_id.clone(),
                                                        });
                                                    }
                                                },
                                                leading: rsx! {
                                                Avatar {
                                                    src: None,
                                                    seed: profile_id,
                                                    background: profile.color.clone(),
                                                    alt: profile.name.clone(),
                                                    class: "size-7",
                                                }
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        button {
                            id: "edit-active-profile",
                            r#type: "button",
                            class: "flex size-9 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.075] hover:text-foreground",
                            title: translate("team-edit-profile"),
                            onclick: move |_| {
                                let _ = send(&TeamProfileFormOpenRequest {
                                    profile_id: Some(edit_active_id.clone()),
                                    draft: active.name.clone(),
                                });
                            },
                            LineIconView { icon: LineIcon::Pencil, class: "size-4" }
                        }
                    }
                }
                if let Some(form) = form.as_ref().filter(|form| form.profile_id.is_none()) {
                    div { key: "create-{profile_count}", class: "flex h-12 items-center rounded-lg border border-border/70 bg-card/60 px-2",
                        ProfileFormView { form: form.clone(), color: String::new() }
                    }
                } else {
                    button {
                        id: "new-profile",
                        r#type: "button",
                        class: "flex h-10 items-center justify-center gap-2 rounded-lg border border-border/60 bg-card/45 text-xs font-medium text-muted-foreground transition-colors hover:border-foreground/25 hover:bg-card hover:text-foreground",
                        onclick: move |_| {
                            let _ = send(&TeamProfileFormOpenRequest {
                                profile_id: None,
                                draft: String::new(),
                            });
                        },
                        LineIconView { icon: LineIcon::Plus, class: "size-4".to_string() }
                        {translate("team-new-profile")}
                    }
                }
            }
            if let Some(error) = form.as_ref().and_then(|form| form.error.clone()) {
                ProfileError { error }
            }
        }
    }
}

#[component]
fn ProfileFormView(form: TeamProfileForm, color: String) -> Element {
    let enter = form.clone();
    let click = form.clone();
    let submit = |form: &TeamProfileForm| {
        let name = form.draft.trim().to_string();
        if name.is_empty() {
            return;
        }
        match &form.profile_id {
            Some(profile_id) => {
                let _ = send(&TeamProfileUpdateRequest {
                    profile_id: profile_id.clone(),
                    name,
                });
            }
            None => {
                let _ = send(&TeamProfileCreateRequest { name });
            }
        }
    };
    let seed = if form.draft.trim().is_empty() {
        "profile".to_string()
    } else {
        form.draft.clone()
    };
    let ime = use_ime_guard();
    let pending = form.pending;
    let disabled = pending || form.draft.trim().is_empty();
    rsx! {
        Avatar {
            src: None,
            seed,
            background: color,
            alt: form.draft.clone(),
            class: "size-8 shrink-0 text-[9px]".to_string(),
        }
        Input {
            size: InputSize::Sm,
            r#type: "text",
            class: "min-w-0 flex-1",
            placeholder: translate("team-profile-name"),
            aria_label: translate("team-profile-name"),
            value: form.draft,
            autofocus: true,
            autocomplete: "off",
            oninput: move |event: FormEvent| {
                let _ = send(&TeamProfileFormInputRequest { draft: event.value() });
            },
            oncompositionstart: move |_| {
                let _ = ImeComposition::from((ime, true));
            },
            oncompositionend: move |_| {
                let _ = ImeComposition::from((ime, false));
            },
            onkeydown: move |event: KeyboardEvent| {
                if ImeKeyHandled::from((ime, &event)).0 {
                    return;
                }
                match event.key() {
                    Key::Enter if !pending => {
                        event.prevent_default();
                        submit(&enter);
                    }
                    Key::Escape => {
                        event.prevent_default();
                        let _ = send(&TeamProfileFormCloseRequest);
                    }
                    _ => {}
                }
            },
        }
        button {
            r#type: "button",
            class: "flex size-8 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.075] hover:text-foreground disabled:pointer-events-none disabled:opacity-30",
            title: translate("common-save"),
            aria_label: translate("common-save"),
            disabled,
            onclick: move |_| {
                if !pending { submit(&click); }
            },
            LineIconView { icon: LineIcon::Check, class: "size-4" }
        }
    }
}

#[component]
fn AgentRow(presentation: TeamAgentPresentation) -> Element {
    let subtitle = match presentation.subtitle {
        TeamAgentSubtitle::None => None,
        TeamAgentSubtitle::Role => Some(translate("team-agent")),
        TeamAgentSubtitle::Title(title) => Some(title),
    };
    let member = presentation.member;

    rsx! {
        div {
            class: "flex items-start gap-3 px-3 py-2.5 transition-colors hover:bg-foreground/[0.03]",
            AgentAvatar { member: member.clone() }
            div { class: "flex min-w-0 flex-1 flex-col gap-0.5 pt-0.5",
                div { class: "flex min-w-0 items-center gap-2",
                    span { class: "truncate text-sm font-semibold text-foreground", "{member.name}" }
                    if member.is_running {
                        Badge { class: "gap-1.5 rounded-full bg-success/15 px-2 py-0.5 text-[11px] font-medium text-success",
                            span { class: "size-1.5 rounded-full bg-success animate-pulse" }
                            {translate("common-running")}
                        }
                    } else if member.is_done_unseen {
                        Badge { class: "gap-1.5 rounded-full bg-warning/15 px-2 py-0.5 text-[11px] font-medium text-warning",
                            span { class: "size-1.5 rounded-full bg-warning animate-pulse" }
                            {translate("common-done")}
                        }
                    }
                }
                if let Some(subtitle) = subtitle {
                    span { class: "truncate text-xs text-muted-foreground", "{subtitle}" }
                }
                if !member.sid.is_empty() {
                    span { class: "truncate font-mono text-[11px] text-muted-foreground/50", "{member.sid}" }
                }
            }
        }
    }
}

#[component]
fn AgentAvatar(member: TeamMemberRow) -> Element {
    let src = ResolvedFavicon::from((FaviconUrl(&member.url), member.icon.as_str(), "vmux")).0;

    rsx! {
        div { class: "relative shrink-0",
            ProviderThumbnail {
                src,
                seed: member.name.clone(),
                background: member.color.clone(),
                alt: member.name.clone(),
                class: "size-8 text-sm",
            }
            if member.is_running {
                span { class: "absolute -bottom-0.5 -right-0.5 size-3 rounded-full bg-success ring-2 ring-background animate-pulse" }
            } else if member.is_done_unseen {
                span { class: "absolute -bottom-0.5 -right-0.5 size-3 rounded-full bg-warning ring-2 ring-background animate-pulse" }
            }
        }
    }
}

#[component]
fn ProfileError(error: TeamProfileError) -> Element {
    let message = match error {
        TeamProfileError::InvalidName => "team-profile-invalid-name",
        TeamProfileError::Unavailable => "team-profiles-unavailable",
        TeamProfileError::Conflict => "team-profile-conflict",
        TeamProfileError::SaveFailed => "team-profile-save-failed",
    };
    rsx! {
        div { class: "mt-2 flex items-center gap-2 px-0.5 text-xs text-destructive", role: "alert",
            span { {translate(message)} }
            if matches!(error, TeamProfileError::Unavailable) {
                button { r#type: "button", class: "shrink-0 underline underline-offset-2",
                    onclick: move |_| { let _ = send(&TeamProfilesRetryRequest); },
                    {translate("common-retry")}
                }
            }
        }
    }
}
