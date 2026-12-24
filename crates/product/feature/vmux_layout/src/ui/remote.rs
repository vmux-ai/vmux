#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::icon::Icon;
use vmux_ui::components::popup::Dismissal;
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::event::{
    LayoutOverlayEvent, RemoteCopyEvent, RemotePairingDismissRequest, RemotePairingShowRequest,
    RemotePhase, RemoteRequest, RemoteRevokeRequest,
};

use qrcode::QrCode;
use qrcode::render::svg;

#[component]
pub(crate) fn RemoteControl(remote: vmux_api::remote::UiRemote) -> Element {
    let mut open = use_signal(|| false);
    Dismissal::use_listener(open(), EventHandler::new(move |()| open.set(false)));
    use_effect(move || {
        let _ = send(&LayoutOverlayEvent {
            id: "remote".to_string(),
            active: open(),
            ..Default::default()
        });
    });
    use_drop(move || {
        let _ = send(&LayoutOverlayEvent {
            id: "remote".to_string(),
            active: false,
            ..Default::default()
        });
    });
    rsx! {
        div { class: "relative ml-1 shrink-0",
            div {
                class: if remote.requested {
                    "group flex h-7 items-center overflow-hidden rounded-full border border-success/25 bg-success/10 text-success transition-colors hover:bg-success/20"
                } else {
                    "group flex h-7 items-center overflow-hidden rounded-full border border-foreground/10 bg-foreground/[0.04] text-muted-foreground transition-colors hover:bg-foreground/[0.09]"
                },
                button {
                    r#type: "button",
                    class: "flex h-full items-center gap-1.5 pl-2 pr-1.5 text-[10px] font-semibold",
                    aria_label: translate("live-title"),
                    onclick: move |_| open.set(!open()),
                    span { class: if remote.requested { "size-1.5 rounded-full bg-success" } else { "size-1.5 rounded-full bg-muted-foreground/50" } }
                    span { class: "hidden sm:inline", {translate("live-title")} }
                }
                button {
                    r#type: "button",
                    class: "relative mx-1 h-4 w-7 shrink-0 rounded-full bg-foreground/15",
                    aria_label: translate("live-toggle"),
                    aria_pressed: remote.requested,
                    onclick: move |_| {
                        if remote.account_required && !remote.requested {
                            open.set(true);
                        } else {
                            let _ = send(&RemoteRequest {
                                enabled: !remote.requested,
                            });
                        }
                    },
                    span {
                        class: if remote.requested {
                            "absolute left-3.5 top-0.5 size-3 rounded-full bg-white shadow-sm transition-all"
                        } else {
                            "absolute left-0.5 top-0.5 size-3 rounded-full bg-foreground/70 shadow-sm transition-all"
                        }
                    }
                }
            }
            if open() {
                button {
                    r#type: "button",
                    class: "pointer-events-auto fixed inset-0 z-[998] m-0 h-screen w-screen cursor-default border-0 bg-transparent p-0 outline-none",
                    aria_label: translate("common-close"),
                    onpointerdown: move |event| {
                        event.prevent_default();
                        open.set(false);
                    },
                    oncontextmenu: move |event| {
                        event.prevent_default();
                        open.set(false);
                    },
                }
                div { class: "glass absolute right-0 top-9 z-[999] w-72 max-w-[calc(100vw-1rem)] overflow-hidden rounded-xl border border-border/80 bg-background/95 shadow-2xl backdrop-blur-xl",
                    RemotePanel { remote: remote.clone() }
                }
            }
        }
    }
}

#[component]
fn RemotePanel(remote: vmux_api::remote::UiRemote) -> Element {
    let mut copied = use_signal(|| false);
    let active = remote.phase == RemotePhase::Enabled;
    let transitioning = matches!(remote.phase, RemotePhase::Starting | RemotePhase::Stopping);
    let status = match remote.phase {
        RemotePhase::Disabled | RemotePhase::Enabled => None,
        RemotePhase::Starting if remote.requested => Some(translate("live-starting")),
        RemotePhase::Starting => Some(translate("live-stopping")),
        RemotePhase::Stopping => Some(translate("live-stopping")),
        RemotePhase::Error => Some(translate("live-attention")),
        RemotePhase::Unentitled => Some(translate("live-subscription-required")),
    };
    let qr = if active && remote.pairing_visible && !remote.pairing_deep_link.is_empty() {
        PairingCode::try_from(remote.pairing_deep_link.as_str())
            .ok()
            .map(|code| code.0)
    } else {
        None
    };
    rsx! {
        div { class: "p-3",
            div { class: "flex items-center gap-2",
                div {
                    class: if remote.requested {
                        "flex size-7 shrink-0 items-center justify-center rounded-md bg-success/15 text-success"
                    } else {
                        "flex size-7 shrink-0 items-center justify-center rounded-md bg-foreground/5 text-muted-foreground"
                    },
                    Icon { class: "size-4",
                        path { d: "M12 2a10 10 0 1 0 10 10" }
                        path { d: "M12 12 22 2" }
                        path { d: "M15 2h7v7" }
                    }
                }
                div { class: "min-w-0 flex-1",
                    div { class: "text-ui font-semibold", {translate("live-title")} }
                    if let Some(status) = status {
                        div {
                            class: if matches!(remote.phase, RemotePhase::Error | RemotePhase::Unentitled) {
                                "mt-0.5 truncate text-[10px] text-destructive"
                            } else {
                                "mt-0.5 text-[10px] text-muted-foreground"
                            },
                            "{status}"
                        }
                    }
                }
                button {
                    r#type: "button",
                    disabled: remote.account_required && !remote.requested,
                    class: if remote.requested {
                        "relative h-5 w-9 shrink-0 rounded-full bg-success transition-colors"
                    } else if remote.account_required {
                        "relative h-5 w-9 shrink-0 cursor-not-allowed rounded-full bg-foreground/10 opacity-50 transition-colors"
                    } else {
                        "relative h-5 w-9 shrink-0 rounded-full bg-foreground/15 transition-colors"
                    },
                    aria_label: translate("live-toggle"),
                    aria_pressed: remote.requested,
                    onclick: move |_| {
                        let _ = send(&RemoteRequest {
                            enabled: !remote.requested,
                        });
                    },
                    span {
                        class: if remote.requested {
                            "absolute left-[18px] top-0.5 size-4 rounded-full bg-white shadow-sm transition-all"
                        } else {
                            "absolute left-0.5 top-0.5 size-4 rounded-full bg-white shadow-sm transition-all"
                        }
                    }
                }
            }
            if remote.account_required {
                div { class: "mt-2 rounded-md border border-border/70 bg-foreground/[0.03] p-2 text-[10px] leading-4 text-muted-foreground",
                    {translate("live-account-required")}
                }
            } else if remote.phase == RemotePhase::Unentitled {
                div { class: "mt-2 rounded-md border border-destructive/20 bg-destructive/5 p-2 text-[10px] leading-4 text-destructive",
                    {translate("live-subscription-lapsed")}
                }
            } else if remote.phase == RemotePhase::Error {
                div { class: "mt-2 rounded-md border border-destructive/20 bg-destructive/5 p-2",
                    div { class: "break-words text-[10px] leading-4 text-destructive", "{remote.error}" }
                    button {
                        r#type: "button",
                        class: "mt-1.5 text-[10px] font-semibold text-foreground hover:opacity-70",
                        onclick: move |_| {
                            let _ = send(&RemoteRequest {
                                enabled: remote.requested,
                            });
                        },
                        {translate("common-retry")}
                    }
                }
            } else if transitioning {
                div { class: "mt-3 flex flex-col gap-2",
                    Skeleton { class: "h-1.5 w-full rounded-full bg-success/25" }
                    div { class: "flex items-center gap-2",
                        Skeleton { class: "h-2 w-24" }
                        Skeleton { class: "ml-auto h-2 w-10" }
                    }
                }
            } else if active {
                if let Some(svg) = qr {
                    div { class: "mt-2 flex items-center justify-between gap-2",
                        div { class: "text-[10px] font-semibold text-foreground", {translate("live-connect-device")} }
                        button {
                            r#type: "button",
                            class: "rounded px-1.5 py-1 text-[9px] font-semibold text-muted-foreground hover:bg-foreground/10 hover:text-foreground",
                            onclick: move |_| {
                                let _ = send(&RemotePairingDismissRequest);
                            },
                            {translate("common-close")}
                        }
                    }
                    div { class: "mt-2 flex flex-col items-center rounded-lg bg-white p-2.5 text-zinc-950",
                        div {
                            class: "w-full rounded-sm [&>svg]:block [&>svg]:aspect-square [&>svg]:h-auto [&>svg]:w-full",
                            dangerous_inner_html: "{svg}",
                        }
                        div { class: "mt-1.5 text-center text-[10px] font-semibold", {translate("live-scan-phone")} }
                        div { class: "mt-0.5 text-center text-[9px] text-zinc-500", {translate("live-auto-pair")} }
                    }
                    div { class: "mt-2 flex items-center gap-1.5 rounded-md bg-foreground/5 py-1 pl-2 pr-1",
                        div {
                            class: "min-w-0 flex-1 truncate font-mono text-[9px] text-muted-foreground",
                            title: "{remote.pairing_url}",
                            "{remote.pairing_url}"
                        }
                        button {
                            r#type: "button",
                            class: "shrink-0 rounded px-1.5 py-1 text-[9px] font-semibold text-foreground hover:bg-foreground/10",
                            onclick: move |_| {
                                let _ = send(&RemoteCopyEvent);
                                copied.set(true);
                            },
                            if copied() { {translate("live-copied")} } else { {translate("common-copy")} }
                        }
                    }
                    div { class: "mt-1.5 text-[9px] leading-4 text-muted-foreground",
                        {translate("live-pairing-expiry")}
                    }
                } else {
                    div { class: "mt-2 flex items-center gap-2",
                        div { class: if remote.paired { "flex min-w-0 flex-1 items-center gap-1.5 text-[10px] text-success" } else { "flex min-w-0 flex-1 items-center gap-1.5 text-[10px] text-muted-foreground" },
                            span { class: if remote.paired { "size-1.5 rounded-full bg-success" } else { "size-1.5 rounded-full bg-foreground/25" } }
                            if remote.paired { {translate("live-phone-paired")} } else { {translate("live-no-phone")} }
                        }
                        button {
                            r#type: "button",
                            class: "text-[10px] font-semibold text-foreground hover:opacity-70",
                            onclick: move |_| {
                                copied.set(false);
                                let _ = send(&RemotePairingShowRequest);
                            },
                            if remote.paired { {translate("live-show-qr")} } else { {translate("live-connect-device")} }
                        }
                    }
                }
                if !remote.devices.is_empty() {
                    div { class: "mt-2 space-y-1",
                        for device in remote.devices.iter() {
                            div { class: "flex items-center gap-2 rounded-md bg-foreground/5 px-2 py-1.5",
                                div { class: "min-w-0 flex-1 truncate font-mono text-[9px] text-muted-foreground", "{device.id}" }
                                button {
                                    r#type: "button",
                                    class: "shrink-0 rounded px-1.5 py-1 text-[9px] font-semibold text-destructive hover:bg-destructive/10",
                                    onclick: {
                                        let client_id = device.id.clone();
                                        move |_| {
                                            let _ = send(&RemoteRevokeRequest {
                                                client_id: client_id.clone(),
                                            });
                                        }
                                    },
                                    {translate("common-remove")}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

struct PairingCode(String);

impl TryFrom<&str> for PairingCode {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let code = QrCode::new(value).map_err(|_| ())?;
        Ok(Self(
            code.render::<svg::Color>()
                .min_dimensions(148, 148)
                .dark_color(svg::Color("#09090b"))
                .light_color(svg::Color("#ffffff"))
                .build(),
        ))
    }
}
