use dioxus::prelude::*;
use vmux_api::chat::{
    ChatToolArgument, ChatToolArgumentValue, ChatToolArguments, ChatToolCall, ExploreStep,
};
use vmux_api::command_bar::OpenRequest;
use vmux_api::open_target::{OpenTarget, PaneDirection, PaneOpenMode, PaneTarget};
use vmux_ui::components::code::ShellCode;
use vmux_ui::components::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger,
};
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::navigation::NavigationGesture;

use super::super::FilePlacement;
use super::super::activity::ToolActivityIcon;
use super::subagent::ToolChild;
use super::turn::{BlockIdentity, DisclosureIcon, ROW_SUMMARY};
use crate::activity::ToolPresentation;

#[component]
fn ToolArg(argument: ChatToolArgument) -> Element {
    let key = argument.name;
    let label = argument.label;
    let row_class = "flex min-w-0 items-center gap-3 py-1.5";
    let label_class =
        "shrink-0 text-[10px] font-medium uppercase tracking-[0.1em] text-muted-foreground/80";
    match argument.value {
        ChatToolArgumentValue::Path(text) => rsx! {
            div { class: "{row_class}",
                {rsx! { TypeIcon { path: text.to_string(), is_dir: false, class: "h-4 w-4 shrink-0 opacity-85" } }}
                if !key.is_empty() {
                    span { class: "{label_class}", "{label}" }
                }
                code { class: "min-w-0 flex-1 truncate text-right font-mono text-[11px] text-foreground/80", title: "{text}", "{text}" }
            }
        },
        ChatToolArgumentValue::Code(text) => rsx! {
            div { class: "py-1.5",
                if !key.is_empty() {
                    div { class: "mb-1.5 flex items-center gap-1.5 {label_class}",
                        span { class: "h-1.5 w-1.5 rounded-full bg-success/70" }
                        "{label}"
                    }
                }
                pre { class: "max-h-56 overflow-auto whitespace-pre-wrap break-words rounded-md bg-foreground/[0.035] px-2 py-1.5 font-mono text-[11px] leading-relaxed text-foreground/80", "{text}" }
            }
        },
        ChatToolArgumentValue::Text(text) => rsx! {
            div { class: "{row_class}",
                if !key.is_empty() {
                    span { class: "{label_class}", "{label}" }
                }
                code { class: "min-w-0 flex-1 truncate text-right font-mono text-[11px] text-foreground/80", title: "{text}", "{text}" }
            }
        },
        ChatToolArgumentValue::Bool(value) => {
            let tone = if value {
                "bg-success/10 text-success ring-success/20"
            } else {
                "bg-foreground/[0.04] text-muted-foreground ring-foreground/10"
            };
            rsx! {
                div { class: "{row_class}",
                    if !key.is_empty() {
                        span { class: "{label_class}", "{label}" }
                    }
                    span { class: "rounded-full px-2 py-0.5 text-[10px] font-semibold ring-1 ring-inset {tone}", "{value}" }
                }
            }
        }
        ChatToolArgumentValue::Number(value) => rsx! {
            div { class: "{row_class}",
                if !key.is_empty() {
                    span { class: "{label_class}", "{label}" }
                }
                code { class: "ml-auto font-mono text-[11px] tabular-nums text-cyan-600 dark:text-cyan-300", "{value}" }
            }
        },
        ChatToolArgumentValue::List(values) => rsx! {
            div { class: "py-1",
                if !key.is_empty() {
                    div { class: "mb-1 {label_class}", "{label}" }
                }
                div { class: "flex flex-col rounded-md bg-foreground/[0.025] px-2",
                    for value in values {
                        ToolArg { argument: value }
                    }
                }
            }
        },
        ChatToolArgumentValue::Object(values) => rsx! {
            div { class: "py-1",
                if !key.is_empty() {
                    div { class: "mb-1 {label_class}", "{label}" }
                }
                div { class: "flex flex-col rounded-md bg-foreground/[0.025] px-2",
                    for value in values {
                        ToolArg { argument: value }
                    }
                }
            }
        },
        ChatToolArgumentValue::Null => rsx! {
            div { class: "{row_class}",
                if !key.is_empty() {
                    span { class: "{label_class}", "{label}" }
                }
                span { class: "ml-auto text-[10px] italic text-muted-foreground/70", "None" }
            }
        },
    }
}

#[component]
pub(super) fn ToolArguments(arguments: ChatToolArguments) -> Element {
    match arguments {
        ChatToolArguments::None => rsx! {},
        ChatToolArguments::Fields(fields) => rsx! {
            div { class: "mt-2 flex flex-col rounded-lg bg-foreground/[0.035] px-3 py-1", aria_label: "Tool arguments",
                for argument in fields {
                    ToolArg { argument }
                }
            }
        },
        ChatToolArguments::Value(value) => rsx! {
            div { class: "mt-2 rounded-lg bg-foreground/[0.035] px-3 py-1",
                ToolArg { argument: ChatToolArgument { name: String::new(), label: String::new(), value } }
            }
        },
        ChatToolArguments::Raw(raw) => rsx! {
            pre { class: "agent-code-panel mt-1.5 max-h-56 overflow-auto whitespace-pre-wrap rounded-lg p-2.5 font-mono text-[11px] leading-relaxed text-muted-foreground", "{raw}" }
        },
    }
}

#[component]
pub(super) fn FinishedToolCalls(
    calls: Vec<ChatToolCall>,
    open: bool,
    #[props(default)] active: bool,
    #[props(default)] identity: String,
) -> Element {
    let disclosure = if !identity.is_empty()
        && calls
            .first()
            .is_some_and(|call| BlockIdentity::source(call.index).is_some())
    {
        format!("{identity}:finished")
    } else {
        String::new()
    };
    let count = calls.len() as i64;
    let mut paths = Vec::new();
    for call in &calls {
        for path in call.file_paths() {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    let shimmer = if active { "chat-active-shimmer " } else { "" };
    rsx! {
        details { class: "disclosure", open, "data-vmux-disclosure-key": disclosure,
            summary { class: "flex min-h-5 cursor-pointer select-none items-center gap-1.5 rounded px-1 py-0 text-[11px] text-muted-foreground/65 list-none transition-colors hover:bg-foreground/[0.025] hover:text-muted-foreground [&::-webkit-details-marker]:hidden",
                DisclosureIcon {}
                span { class: "{shimmer}shrink-0 font-medium",
                    {translate_with("agent-tool-calls", &[("count", TranslationValue::Number(count))])}
                }
                ToolFiles { paths }
            }
            div { class: "mt-0.5 flex flex-col gap-0.5 pl-3",
                for call in calls {
                    ToolCall { key: "{BlockIdentity::key(call.index)}", call }
                }
            }
        }
    }
}

#[component]
pub(super) fn ToolFiles(paths: Vec<String>) -> Element {
    rsx! {
        span { class: "flex min-w-0 flex-1 flex-nowrap items-center gap-x-1.5 overflow-hidden",
            for path in paths {
                span { key: "{path}", class: "min-w-0 shrink truncate", ToolFileLink { path } }
            }
        }
    }
}

#[component]
pub(super) fn ToolFileLink(path: String, #[props(default)] read: bool) -> Element {
    let placement = try_consume_context::<FilePlacement>();
    let menu = try_consume_context::<FileMenu>();
    let binding =
        try_consume_context::<vmux_ui::hooks::UiStateBinding<crate::state::ChatUiState>>();
    let cwd = binding
        .map(|binding| binding.state.read().composer.cwd.clone())
        .unwrap_or_default();
    let file = FileReference::new(&path, &cwd);
    let label = if read {
        translate_with(
            "agent-tool-explore-read",
            &[("path", TranslationValue::String(&file.label))],
        )
    } else {
        file.label.clone()
    };
    let Some(url) = file.url else {
        return rsx! { span { class: "truncate font-mono text-[11px]", title: file.path, "{label}" } };
    };
    let clicked_url = url.clone();
    let link = rsx! {
        a {
                    href: url.clone(),
                    title: file.path,
                    class: "inline-block max-w-full truncate align-middle font-mono text-[11px] text-foreground/65 underline-offset-2 transition-colors hover:text-primary hover:underline",
                    onclick: move |event: MouseEvent| {
                        event.prevent_default();
                        event.stop_propagation();
                        let width = placement.map(|placement| *placement.0.peek()).unwrap_or(0.0);
                        let target = NavigationGesture::from_mouse(&event).open_target();
                        let open = (target != OpenTarget::InPlace).then_some(target);
                        let _ = vmux_ui::hooks::send(&crate::event::ChatToolFileOpen { url: clicked_url.clone(), width, open });
                    },
                    oncontextmenu: move |_| {
                        if let Some(menu) = menu {
                            menu.select(url.clone());
                        }
                    },
                    "{label}"
        }
    };
    if menu.is_some() {
        rsx! { ContextMenuTrigger { {link} } }
    } else {
        link
    }
}

#[component]
pub(in super::super) fn ToolFileMenu(children: Element) -> Element {
    let menu = FileMenu(use_signal(String::new));
    use_context_provider(|| menu);
    let url = (menu.0)();
    rsx! {
        ContextMenu { {children}
            ContextMenuContent { if !url.is_empty() {
                ToolFileOpenItem {
                    index: 0usize, url: url.clone(),
                    target: OpenTarget::InPane { direction: PaneDirection::Right, target: PaneTarget::NewSplit, mode: PaneOpenMode::NewStack },
                    label: "agent-tool-open-in-pane-right",
                }
                ToolFileOpenItem { index: 1usize, url: url.clone(), target: OpenTarget::InNewStack, label: "agent-tool-open-in-stack" }
                ToolFileOpenItem { index: 2usize, url: url.clone(), target: OpenTarget::InNewTab, label: "agent-tool-open-in-tab" }
                ContextMenuItem {
                    index: 3usize,
                    value: "copy-url".to_string(),
                    on_select: move |_: String| {
                        vmux_ui::clipboard::Clipboard::write(&url);
                    },
                    {translate("common-copy-url")}
                }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct FileMenu(Signal<String>);

impl FileMenu {
    pub(super) fn select(mut self, url: String) {
        self.0.set(url);
    }
}

#[component]
fn ToolFileOpenItem(index: usize, url: String, target: OpenTarget, label: &'static str) -> Element {
    rsx! {
        ContextMenuItem {
            index,
            value: label.to_string(),
            on_select: move |_: String| {
                let _ = vmux_ui::hooks::send(&OpenRequest { value: url.clone(), open: Some(target) });
            },
            {translate(label)}
        }
    }
}

pub(super) struct FileReference {
    pub(super) path: String,
    pub(super) label: String,
    pub(super) url: Option<String>,
}

impl FileReference {
    pub(super) fn new(path: &str, cwd: &str) -> Self {
        let existing = url::Url::parse(path).ok();
        let path = if let Some(url) = &existing {
            let Ok(path) = url.to_file_path() else {
                return Self {
                    path: path.to_string(),
                    label: path.to_string(),
                    url: None,
                };
            };
            path
        } else {
            let path = std::path::PathBuf::from(path);
            if path.is_absolute() || cwd.is_empty() {
                path
            } else {
                std::path::Path::new(cwd).join(path)
            }
        };
        let displayed = if !cwd.is_empty() {
            path.strip_prefix(cwd).unwrap_or(&path)
        } else {
            &path
        };
        let label = if displayed.components().count() > 2 {
            let name = displayed.file_name().unwrap_or_default();
            match displayed.parent().and_then(std::path::Path::file_name) {
                Some(parent) => std::path::Path::new(parent)
                    .join(name)
                    .to_string_lossy()
                    .into_owned(),
                None => name.to_string_lossy().into_owned(),
            }
        } else {
            displayed.to_string_lossy().into_owned()
        };
        let url = match existing {
            Some(url) => Some(url.to_string()),
            None => url::Url::from_file_path(&path)
                .ok()
                .map(|url| url.to_string()),
        };
        Self {
            path: path.to_string_lossy().into_owned(),
            label,
            url,
        }
    }
}

#[component]
pub(super) fn ToolExploration(steps: Vec<ExploreStep>) -> Element {
    rsx! {
        div { class: "mt-1 flex min-w-0 flex-col gap-0.5 text-[11px] text-muted-foreground",
            for (index, step) in steps.into_iter().enumerate() {
                {
                    match step {
                        ExploreStep::Read { path } => rsx! { ToolFileLink { key: "{index}-{path}", path, read: true } },
                        ExploreStep::Search { query, path } => {
                            let message = translate_with("agent-tool-explore-search", &[("query", TranslationValue::String(&query)), ("path", TranslationValue::String(&path))]);
                            rsx! { div { key: "{index}", class: "truncate", title: message.clone(), "{message}" } }
                        }
                        ExploreStep::List { path } => {
                            let message = translate_with("agent-tool-explore-list", &[("path", TranslationValue::String(&path))]);
                            rsx! { div { key: "{index}", class: "truncate", title: message.clone(), "{message}" } }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn ToolCall(call: ChatToolCall, #[props(default)] active: bool) -> Element {
    let key = BlockIdentity::key(call.index);
    let anchor = BlockIdentity::anchor(call.index, "tool");
    let disclosure = BlockIdentity::disclosure(call.index, "tool");
    let paths = call.file_paths();
    let edits = call.edited_paths();
    let command = if edits.is_empty() {
        call.command()
    } else {
        None
    };
    let exploration = command.as_ref().and_then(|command| command.exploration());
    let label = if !edits.is_empty() {
        ToolPresentation::for_call(
            vmux_api::chat::ChatToolKind::WriteFile,
            &call.fallback_label,
        )
        .label
    } else if let Some(steps) = &exploration {
        ToolPresentation::for_exploration(steps).label
    } else {
        ToolPresentation::for_call(call.kind, &call.fallback_label).label
    };
    let children = call.children.clone();
    let icon_kind = if !edits.is_empty() {
        vmux_api::chat::ChatToolKind::WriteFile
    } else if let Some(steps) = &exploration {
        if steps
            .iter()
            .all(|step| matches!(step, ExploreStep::Read { .. }))
        {
            vmux_api::chat::ChatToolKind::ReadFile
        } else {
            vmux_api::chat::ChatToolKind::Search
        }
    } else {
        call.kind
    };
    let icon_path = paths.first().cloned();
    let shell = command.as_ref().and_then(|command| command.shell_icon());
    let shimmer = if active || call.live {
        "chat-active-shimmer "
    } else {
        ""
    };
    rsx! {
        div { key: "{key}", id: anchor, "data-vmux-scroll-anchor": "", class: "flex items-start gap-1.5 rounded-lg px-1.5 py-0.5 transition-colors hover:bg-foreground/[0.025]",
            ToolActivityIcon {
                name: call.name.clone(),
                file_path: icon_path,
                kind: icon_kind,
                shell,
                activity: if !edits.is_empty() { vmux_api::chat::ChatActivityKind::WriteFile } else if exploration.is_some() { vmux_api::chat::ChatActivityKind::Search } else { call.activity },
            }
            div { class: "min-w-0 flex-1",
                details { open: false, class: "disclosure text-xs text-muted-foreground", "data-vmux-disclosure-key": disclosure,
                    summary { class: ROW_SUMMARY,
                        DisclosureIcon {}
                        span { class: "{shimmer}shrink-0 font-medium", "{label}" }
                        ToolFiles { paths }
                        if exploration.is_none() && let Some(command) = &command {
                            div { class: "min-w-0 flex-1 overflow-hidden",
                                ShellCode {
                                    source: command.preview.clone(),
                                    inline: true,
                                    class: "block truncate".to_string(),
                                }
                            }
                        }
                    }
                    if let Some(command) = command {
                        div { class: "mt-1.5 max-h-56 overflow-auto rounded-lg bg-foreground/[0.035] px-2.5 py-2",
                            ShellCode { source: command.source }
                        }
                        ToolArguments { arguments: command.metadata }
                    } else {
                        div { class: "mt-1 text-[11px] font-medium text-foreground/45", "{call.name}" }
                        ToolArguments { arguments: call.arguments.clone() }
                    }
                    if let Some(steps) = exploration { ToolExploration { steps } }
                }
                if !children.is_empty() {
                    div { class: "mt-1.5 flex flex-col gap-1",
                        for child in children {
                            ToolChild { key: "{BlockIdentity::key(child.index())}", child }
                        }
                    }
                }
            }
        }
    }
}
