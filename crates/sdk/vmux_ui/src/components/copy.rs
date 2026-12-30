use dioxus::core::Task;
use dioxus::prelude::*;

use crate::clipboard::Clipboard;
use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::platform::Platform;
use crate::transport::HostEffect;

#[component]
pub fn CopyButton(
    text: String,
    #[props(default)] label: String,
    #[props(default)] title: String,
    #[props(default)] class: String,
    #[props(default = "h-3.5 w-3.5".to_string())] icon_class: String,
    #[props(default = 1500)] feedback_ms: u32,
    #[props(default = true)] stop_propagation: bool,
    #[props(default)] on_copied: Option<EventHandler<()>>,
    #[props(default)] children: Option<Element>,
) -> Element {
    let mut copied = use_signal(|| false);
    let mut reset_task = use_signal(|| None::<Task>);
    use_drop(move || {
        if let Some(task) = reset_task.write().take() {
            task.cancel();
        }
    });
    let resolved_label = if label.is_empty() {
        translate("common-copy")
    } else {
        label
    };
    let resolved_title = if title.is_empty() {
        resolved_label.clone()
    } else {
        title
    };
    let button_class = if children.is_some() {
        class
    } else {
        cn([
            "flex h-6 w-6 items-center justify-center rounded-md text-muted-foreground/60 transition hover:bg-surface-hover hover:text-foreground",
            class.as_str(),
        ])
    };
    rsx! {
        button {
            r#type: "button",
            class: button_class,
            title: "{resolved_title}",
            aria_label: "{resolved_label}",
            "data-copied": if copied() { "true" } else { "false" },
            onclick: move |event: MouseEvent| {
                if stop_propagation {
                    event.stop_propagation();
                }
                let _ = bool::from(HostEffect::from(Clipboard(&text)));
                if let Some(handler) = on_copied {
                    handler.call(());
                }
                if feedback_ms > 0 {
                    copied.set(true);
                    if let Some(task) = reset_task.write().take() {
                        task.cancel();
                    }
                    reset_task.set(Some(spawn(async move {
                        Platform::sleep(feedback_ms).await;
                        copied.set(false);
                    })));
                }
            },
            if let Some(content) = children {
                {content}
            } else if copied() {
                LineIconView { icon: LineIcon::Check, class: cn([icon_class.as_str(), "text-success"]) }
            } else {
                LineIconView { icon: LineIcon::Copy, class: icon_class }
            }
        }
    }
}
