use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dioxus::prelude::*;
use vmux_ui::components::avatar::ProviderThumbnail;
use vmux_ui::components::button::{Button, ButtonSize};
use vmux_ui::components::composer::{PromptComposer, PromptComposerMode, ShortcutHint};
use vmux_ui::components::progress::{LoadingIcon, Progress, ProgressIndicator};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

const SETUP_GUIDE_ID: &str = "vmux-setup-guide";
pub(super) const SETUP_GUIDE_COLOR: &str = "#6366f1";

#[component]
pub(super) fn SetupTurn(children: Element) -> Element {
    let svg = include_str!("../../assets/setup-guide.svg");
    let avatar = format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg));
    let name = translate("onboarding-guide");
    rsx! {
        div { class: "chat-message-enter chat-assistant-turn group flex w-full gap-3 px-1 py-1 [contain-intrinsic-size:auto_160px] [contain:layout_paint_style] [content-visibility:auto]", "data-vmux-scroll-layout": "",
            ProviderThumbnail {
                src: Some(avatar), seed: SETUP_GUIDE_ID.to_string(),
                background: SETUP_GUIDE_COLOR.to_string(), alt: name.clone(),
                class: "mt-0.5 h-6 w-6 text-[8px]".to_string(),
            }
            div { class: "relative min-w-0 flex-1",
                div { class: "mb-1 text-xs font-medium text-muted-foreground", "{name}" }
                div { class: "flex min-w-0 flex-col gap-2.5", {children} }
                div { class: "mt-1 h-6" }
            }
        }
    }
}

#[component]
pub(super) fn SetupConnect(
    #[props(default)] pending: bool,
    #[props(default = true)] available: bool,
    #[props(default = rsx! {})] secondary: Element,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    rsx! {
        div { "data-slot": "composer-notice", class: "flex flex-wrap items-center gap-2 px-3 py-3",
            Button {
                size: ButtonSize::Sm, aria_label: translate("onboarding-connect"),
                disabled: pending || !available, onclick,
                {translate("onboarding-connect")}
            }
            {secondary}
        }
    }
}

#[component]
pub(super) fn SetupComposer(
    accent: String,
    #[props(default)] busy: bool,
    #[props(default)] cancel_hint: bool,
    #[props(default)] value: String,
    on_stop: EventHandler<()>,
) -> Element {
    rsx! {
        PromptComposer {
            value, input_disabled: true,
            placeholder: translate("onboarding-composer-wait"), accent_color: accent,
            accent_gradient: "from-indigo-500 to-violet-600".to_string(),
            footer: Some(rsx! { if cancel_hint { ShortcutHint { shortcut: "Esc", label: translate("common-cancel") } } }),
            show_add_button: false, show_send_button: false,
            mode: if busy { PromptComposerMode::Stop } else { PromptComposerMode::Send },
            action_title: translate("common-stop"), action_enabled: busy,
            on_input: move |_| {}, on_keydown: move |_| {}, on_paste: move |_| {}, on_attach: move |_| {},
            on_remove_attachment: move |_| {}, on_action: on_stop,
        }
    }
}

#[component]
pub(super) fn SetupProgress(
    label: String,
    icon: LineIcon,
    #[props(default)] detail: String,
    #[props(default)] installation: bool,
    #[props(default)] percent: Option<u8>,
) -> Element {
    let detail = detail.trim();
    let show_detail =
        !detail.is_empty() && detail != label && detail != translate("agent-preparing");
    rsx! {
        div { role: "status", aria_live: "polite", class: "flex items-center gap-2 text-sm",
            LineIconView { icon, class: "size-4 shrink-0 text-muted-foreground" }
            span { "{label}" }
            LoadingIcon { class: "size-3.5 text-muted-foreground".to_string() }
        }
        if show_detail { p { class: "text-xs text-muted-foreground", "{detail}" } }
        if installation {
            div { class: "w-full max-w-xs",
                Progress { value: percent.map(|value| f64::from(value.min(100))), max: 100.0, aria_label: translate("setup-installing"),
                    ProgressIndicator {}
                }
            }
        }
    }
}
