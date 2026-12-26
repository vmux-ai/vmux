use crate::cn::cn;
use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

pub use crate::components::toast::ToastTone as NoticeTone;

#[component]
pub fn NoticeBanner(
    #[props(default)] tone: NoticeTone,
    title: String,
    #[props(default)] detail: Option<String>,
    #[props(default)] body: Option<String>,
    #[props(default)] action_label: Option<String>,
    #[props(default)] on_action: Option<EventHandler<()>>,
    #[props(default)] on_dismiss: Option<EventHandler<()>>,
    #[props(default)] compact: bool,
    #[props(default)] class: String,
    #[props(default = rsx! {})] children: Element,
) -> Element {
    let (surface, icon_class, icon, tone_attr) = match tone {
        NoticeTone::Info => (
            "border-info-border bg-info-subtle text-foreground",
            "text-info",
            LineIcon::AlertCircle,
            "info",
        ),
        NoticeTone::Success => (
            "border-success-border bg-success-subtle text-foreground",
            "text-success",
            LineIcon::Check,
            "success",
        ),
        NoticeTone::Warning => (
            "border-warning-border bg-warning-subtle text-foreground",
            "text-warning",
            LineIcon::AlertCircle,
            "warning",
        ),
        NoticeTone::Error => (
            "border-destructive-border bg-destructive-subtle text-foreground",
            "text-destructive",
            LineIcon::AlertCircle,
            "error",
        ),
    };
    let is_error = tone == NoticeTone::Error;
    let role = if is_error { "alert" } else { "status" };
    let aria_live = if is_error { "assertive" } else { "polite" };
    let padding = if compact {
        "px-2.5 py-1.5 text-ui-xs"
    } else {
        "px-3.5 py-2.5 text-ui-sm"
    };
    let description = detail.or(body);
    let dismiss_label = translate("toast-dismiss");

    rsx! {
        div {
            role,
            aria_live,
            "data-vmux-notice-banner": "",
            "data-tone": tone_attr,
            class: cn([
                "flex w-full items-start gap-2.5 rounded-lg border transition-colors duration-150 motion-reduce:transition-none",
                surface,
                padding,
                class.as_str(),
            ]),
            span {
                aria_hidden: "true",
                class: cn(["mt-0.5 inline-flex shrink-0 items-center", icon_class]),
                LineIconView {
                    icon,
                    class: "size-4".to_string(),
                }
            }
            div { class: "min-w-0 flex-1 space-y-0.5",
                p { class: "m-0 font-medium leading-snug text-foreground", "{title}" }
                if let Some(text) = description.filter(|value| !value.is_empty()) {
                    p { class: "m-0 text-ui-xs leading-relaxed text-muted-foreground", "{text}" }
                }
                {children}
            }
            if action_label.is_some() || on_dismiss.is_some() {
                div { class: "flex shrink-0 items-center gap-1",
                    if let (Some(label), Some(handler)) = (action_label, on_action) {
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Xs,
                            "data-vmux-notice-action": "",
                            onclick: move |_| handler.call(()),
                            "{label}"
                        }
                    }
                    if let Some(dismiss) = on_dismiss {
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Icon,
                            aria_label: "{dismiss_label}",
                            title: "{dismiss_label}",
                            "data-vmux-notice-dismiss": "",
                            onclick: move |_| dismiss.call(()),
                            LineIconView {
                                icon: LineIcon::X,
                                class: "size-3.5".to_string(),
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[component]
    fn BannerFixture(tone: NoticeTone) -> Element {
        let mut actions = use_signal(|| 0usize);
        let mut dismissals = use_signal(|| 0usize);
        rsx! {
            NoticeBanner {
                tone,
                title: "Formatter unavailable".to_string(),
                detail: Some("Install rustfmt to enable format-on-save.".to_string()),
                action_label: Some("Retry".to_string()),
                on_action: move |_| actions.set(actions() + 1),
                on_dismiss: move |_| dismissals.set(dismissals() + 1),
            }
            div { "actions={actions} dismissals={dismissals}" }
        }
    }

    #[test]
    fn notice_banner_uses_alert_for_error_and_status_for_other_tones() {
        for (tone, expected_role, expected_attr) in [
            (NoticeTone::Info, "role=\"status\"", "data-tone=\"info\""),
            (
                NoticeTone::Success,
                "role=\"status\"",
                "data-tone=\"success\"",
            ),
            (
                NoticeTone::Warning,
                "role=\"status\"",
                "data-tone=\"warning\"",
            ),
            (NoticeTone::Error, "role=\"alert\"", "data-tone=\"error\""),
        ] {
            let mut dom = VirtualDom::new_with_props(BannerFixture, BannerFixtureProps { tone });
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            assert!(html.contains("data-vmux-notice-banner"), "{html}");
            assert!(html.contains(expected_role), "{html}");
            assert!(html.contains(expected_attr), "{html}");
            assert!(html.contains("Formatter unavailable"), "{html}");
            assert!(
                html.contains("Install rustfmt to enable format-on-save."),
                "{html}"
            );
        }
    }

    #[test]
    fn notice_banner_fires_action_and_dismiss_callbacks() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new_with_props(
            BannerFixture,
            BannerFixtureProps {
                tone: NoticeTone::Warning,
            },
        );
        let rendered = dom.rebuild_to_vec();
        let find_btn = |attr_name: &str| {
            rendered.edits.iter().find_map(|edit| match edit {
                Mutation::SetAttribute { name, id, .. } if *name == attr_name => Some(*id),
                _ => None,
            })
        };
        let action_btn = find_btn("data-vmux-notice-action").expect("action button");
        let dismiss_btn = find_btn("data-vmux-notice-dismiss").expect("dismiss button");
        let click = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        dom.runtime().handle_event("click", click(), action_btn);
        dom.runtime().handle_event("click", click(), dismiss_btn);
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("actions=1 dismissals=1"), "{html}");
    }
}
