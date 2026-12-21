use dioxus::prelude::*;
use vmux_api::mcp::{McpAuthorization, McpLinkOpenRequest};
use vmux_ui::clipboard::Clipboard;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

#[component]
pub(super) fn ConnectorAuthorization(authorization: McpAuthorization, service: String) -> Element {
    rsx! {
        div { class: "mt-2 flex flex-col gap-2 text-xs",
            if let Some(code) = authorization.code {
                p { class: "text-muted-foreground",
                    {translate_with("connectors-verification-code-help", &[("service", TranslationValue::String(&service))])}
                }
                div { class: "flex items-center gap-2",
                    code { dir: "ltr", class: "select-all rounded-md bg-muted px-2 py-1 font-mono text-sm tracking-wide", "{code}" }
                    Button { size: ButtonSize::Xs, variant: ButtonVariant::Ghost,
                        onclick: move |_| Clipboard::write(&code),
                        {translate("common-copy")}
                    }
                }
            }
            ConnectorLink { url: authorization.url, label: translate("connectors-open-sign-in"), class: "text-primary" }
        }
    }
}

#[component]
pub(super) fn ConnectorLink(
    url: String,
    label: String,
    #[props(default)] class: String,
) -> Element {
    let in_app = url.clone();
    let external = url.clone();
    let menu_in_app = url.clone();
    let value = use_signal(String::new);
    rsx! {
        ContextMenu {
            attributes: vec![Attribute::new("class", "inline-flex", None, false)],
            ContextMenuTrigger { attributes: vec![],
                a {
                    href: url,
                    class,
                    onclick: move |event| {
                        event.prevent_default();
                        let _ = send(&McpLinkOpenRequest { url: in_app.clone(), external: false });
                    },
                    "{label}"
                }
            }
            ContextMenuContent { attributes: vec![],
                ContextMenuItem {
                    attributes: vec![], index: 0usize,
                    value: Into::<ReadSignal<String>>::into(value),
                    on_select: move |_: String| { let _ = send(&McpLinkOpenRequest { url: menu_in_app.clone(), external: false }); },
                    {translate("connectors-open-in-app")}
                }
                ContextMenuItem {
                    attributes: vec![], index: 1usize,
                    value: Into::<ReadSignal<String>>::into(value),
                    on_select: move |_: String| { let _ = send(&McpLinkOpenRequest { url: external.clone(), external: true }); },
                    {translate("connectors-open-external")}
                }
            }
        }
    }
}
