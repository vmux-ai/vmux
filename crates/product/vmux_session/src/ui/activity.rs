use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_api::chat::{ChatActivityKind, ChatToolKind};
use vmux_ui::file_icon::{FileIcon, FilePath, TypeIcon};
use vmux_ui::icon::{BuiltinIconView, LineIcon, LineIconView};

use crate::activity::ActivityIcon;

#[component]
pub(super) fn ActivityIconView(kind: ActivityIcon) -> Element {
    if let ActivityIcon::Language(path) = &kind {
        return rsx! { FileActivityIcon { path: path.clone(), write: false } };
    }
    let tone = if kind == ActivityIcon::Error {
        "text-red-500/80"
    } else {
        "text-muted-foreground/65"
    };
    rsx! {
        span { class: "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center {tone}", aria_hidden: "true",
            if let Ok(icon) = LineIcon::try_from(&kind) {
                LineIconView { icon, class: "h-3.5 w-3.5" }
            }
        }
    }
}

#[component]
pub(super) fn FileActivityIcon(path: String, write: bool) -> Element {
    let _ = write;
    rsx! {
        span { class: "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center opacity-70", aria_hidden: "true",
            TypeIcon { path, is_dir: false, class: "h-3.5 w-3.5" }
        }
    }
}

#[component]
pub(super) fn ToolActivityIcon(
    name: String,
    file_path: Option<String>,
    activity: ChatActivityKind,
    kind: ChatToolKind,
    shell: Option<BuiltinIcon>,
) -> Element {
    if name
        .rsplit(['.', ':', '_', ' '])
        .next()
        .is_some_and(|part| part.eq_ignore_ascii_case("sleep"))
    {
        return rsx! { ActivityIconView { kind: ActivityIcon::Awaiting } };
    }
    if kind == ChatToolKind::Command {
        if let Some(shell) = shell {
            return rsx! {
                span { class: "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center opacity-70", aria_hidden: "true",
                    BuiltinIconView { icon: shell, class: "h-3.5 w-3.5" }
                }
            };
        }
        return rsx! { ActivityIconView { kind: ActivityIcon::Command } };
    }
    if matches!(kind, ChatToolKind::ReadFile | ChatToolKind::WriteFile)
        && let Some(path) = file_path
    {
        let write = kind == ChatToolKind::WriteFile;
        return rsx! { FileActivityIcon { path, write } };
    }
    if kind == ChatToolKind::Search {
        return rsx! { ActivityIconView { kind: ActivityIcon::Search } };
    }
    if matches!(FileIcon::from((FilePath(&name), false)), FileIcon::Logo(_)) {
        return rsx! { FileActivityIcon { path: name, write: false } };
    }
    rsx! { ActivityIconView { kind: ActivityIcon::from(activity) } }
}
