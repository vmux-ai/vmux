use std::borrow::Cow;

use dioxus::prelude::*;
pub use vmux_api::media::PromptComposerAttachment;

use crate::cn::cn;
use crate::components::popup::use_dismissal;
use crate::components::prompt_box::{PromptBox, PromptMenuRow, PromptPopup, PromptPopupPlacement};
use crate::focus::{Caret, FocusClaim};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::ime::{ImeComposition, ImeInput, ImeKeyHandled, use_ime_guard};

pub const PROMPT_INPUT_ID: &str = "vmux-prompt-input";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PromptComposerMode {
    #[default]
    Send,
    Stop,
}

#[component]
pub fn PromptComposer(
    value: String,
    #[props(default)] preview: String,
    #[props(default)] overlay: String,
    #[props(default)] completion: String,
    #[props(default)] attachments: Vec<PromptComposerAttachment>,
    #[props(default)] ghost: Option<Element>,
    placeholder: String,
    accent_color: String,
    accent_gradient: String,
    #[props(default)] footer: Option<Element>,
    #[props(default)] action: Option<Element>,
    #[props(default)] shared_transition: bool,
    #[props(default)] disabled: bool,
    #[props(default)] input_disabled: bool,
    #[props(default)] input: Option<Element>,
    #[props(default = true)] show_send_button: bool,
    #[props(default = true)] show_add_button: bool,
    #[props(default = true)] caret_visible: bool,
    #[props(default = PROMPT_INPUT_ID.to_string())] input_id: String,
    #[props(default = translate("composer-attach-files"))] attach_title: String,
    #[props(default = translate("composer-remove-attachment"))] remove_attachment_title: String,
    #[props(default)] mode: PromptComposerMode,
    action_title: String,
    action_enabled: bool,
    on_input: EventHandler<String>,
    on_keydown: EventHandler<KeyboardEvent>,
    on_paste: EventHandler<()>,
    on_attach: EventHandler<()>,
    on_remove_attachment: EventHandler<usize>,
    on_action: EventHandler<()>,
) -> Element {
    let field_disabled = disabled || input_disabled;
    let mut add_menu_open = use_signal(|| false);
    use_dismissal(
        add_menu_open(),
        EventHandler::new(move |()| add_menu_open.set(false)),
    );
    let footer = footer.or_else(|| {
        Some(rsx! {
            div { class: "truncate text-ui-xxs text-muted-foreground/55", {translate("command-send")} }
        })
    });
    let ime = use_ime_guard();
    let has_ghost = ghost.is_some();
    let overlaid = !overlay.is_empty();
    let typed_text_class = if overlaid { "text-transparent" } else { "" };
    let shared_transition_class = if shared_transition {
        "vmux-agent-composer-shared"
    } else {
        ""
    };
    let prompt_box_class = cn([
        "vmux-prompt-composer flex-wrap transition-opacity duration-150",
        shared_transition_class,
        if disabled { "opacity-60" } else { "" },
    ]);
    let caret_class = if caret_visible {
        "caret-[var(--vmux-prompt-accent)]"
    } else {
        "caret-transparent"
    };
    let textarea_class = cn([
        "relative z-10 max-h-40 min-h-11 w-full [field-sizing:content] resize-none overflow-y-auto bg-transparent px-1.5 py-2.5 text-base leading-6 text-foreground outline-none placeholder:overflow-hidden placeholder:text-ellipsis placeholder:whitespace-nowrap placeholder:text-muted-foreground/65 disabled:cursor-not-allowed disabled:text-muted-foreground/60 sm:min-h-10 sm:py-2 sm:text-[15px]",
        typed_text_class,
        caret_class,
    ]);

    rsx! {
        fieldset {
            class: "min-w-0",
            PromptBox {
                class: prompt_box_class,
                style: "--vmux-prompt-accent:{accent_color};",
                if show_add_button {
                button {
                    class: if field_disabled {
                        "relative z-10 ml-0.5 flex h-11 w-11 shrink-0 cursor-not-allowed self-center items-center justify-center rounded-xl text-muted-foreground/35 sm:h-8 sm:w-8 sm:rounded-lg"
                    } else if add_menu_open() {
                        "relative z-10 ml-0.5 flex h-11 w-11 shrink-0 self-center items-center justify-center rounded-xl bg-surface-active text-foreground transition sm:h-8 sm:w-8 sm:rounded-lg"
                    } else {
                        "relative z-10 ml-0.5 flex h-11 w-11 shrink-0 self-center items-center justify-center rounded-xl text-foreground-tertiary transition active:bg-surface-active active:text-foreground hover:bg-surface-active hover:text-foreground sm:h-8 sm:w-8 sm:rounded-lg"
                    },
                    r#type: "button",
                    disabled: field_disabled,
                    title: translate("common-add"),
                    aria_label: translate("common-add"),
                    aria_expanded: add_menu_open() && !field_disabled,
                    onmousedown: move |event| event.prevent_default(),
                    onclick: move |_| {
                        if !field_disabled {
                            add_menu_open.set(!add_menu_open());
                        }
                    },
                    LineIconView { icon: LineIcon::Plus, class: "size-4".to_string() }
                }
                if add_menu_open() && !field_disabled {
                    PromptPopup {
                        placement: PromptPopupPlacement::Upward,
                        on_dismiss: move |_| add_menu_open.set(false),
                        class: "max-w-56",
                        button {
                            r#type: "button",
                            class: String::from(PromptMenuRow { at_cursor: false }),
                            onmousedown: move |event| event.prevent_default(),
                            onclick: move |_| {
                                add_menu_open.set(false);
                                on_attach.call(());
                            },
                            LineIconView { icon: LineIcon::Upload, class: "size-4 text-muted-foreground".to_string() }
                            span { "{attach_title}" }
                        }
                        button {
                            r#type: "button",
                            class: String::from(PromptMenuRow { at_cursor: false }),
                            onmousedown: move |event| event.prevent_default(),
                            onclick: move |_| {
                                add_menu_open.set(false);
                                on_paste.call(());
                            },
                            LineIconView { icon: LineIcon::Copy, class: "size-4 text-muted-foreground".to_string() }
                            span { {translate("editor-paste")} }
                        }
                    }
                }
                }

                if !attachments.is_empty() {
                    div { class: "relative z-10 order-first flex w-full flex-wrap items-start gap-1.5 px-1.5 pt-1.5",
                        for attachment in attachments.iter().cloned() {
                            div {
                                key: "{attachment.key}",
                                class: "group relative shrink-0",
                                title: "{attachment.name}",
                                if attachment.preview_data_url.is_empty() {
                                    div { class: "flex h-7 max-w-56 items-center gap-1.5 rounded-full bg-surface-hover pl-1 pr-2 text-xs text-foreground-secondary ring-1 ring-inset ring-border",
                                        span { class: "flex h-5 min-w-5 items-center justify-center rounded-full bg-surface-hover px-1 font-mono text-[8px] font-semibold text-muted-foreground",
                                            "{attachment.label}"
                                        }
                                        span { class: "min-w-0 max-w-40 truncate", "{attachment.name}" }
                                    }
                                } else {
                                    img {
                                        src: "{attachment.preview_data_url}",
                                        alt: "{attachment.name}",
                                        class: "h-24 w-auto max-w-72 rounded-xl object-cover",
                                    }
                                }
                                if let Some(remove_index) = attachment.remove_index {
                                    button {
                                        disabled,
                                        class: "absolute -right-1 -top-1 flex h-5 w-5 items-center justify-center rounded-full bg-background/90 text-muted-foreground opacity-0 shadow-sm ring-1 ring-inset ring-border-strong transition group-hover:opacity-100 active:bg-surface-active active:text-foreground hover:text-foreground",
                                        r#type: "button",
                                        title: "{remove_attachment_title}",
                                        onmousedown: move |event| event.prevent_default(),
                                        onclick: {
                                            let input_id = input_id.clone();
                                            move |_| {
                                                if disabled {
                                                    return;
                                                }
                                                on_remove_attachment.call(remove_index as usize);
                                                () = <()>::from(FocusClaim::from(PromptFocus(
                                                    input_id.clone().into(),
                                                )));
                                            }
                                        },
                                        LineIconView { icon: LineIcon::X, class: "h-3 w-3".to_string() }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "relative z-10 flex min-w-0 flex-1 flex-wrap items-center gap-1 px-1 sm:px-2",
                    div { class: "relative min-w-32 flex-1 overflow-hidden",
                        if let Some(input) = input {
                            {input}
                        } else {
                        if value.is_empty() {
                            if !preview.is_empty() {
                                div { class: "pointer-events-none absolute inset-0 flex items-center overflow-hidden px-1.5",
                                    div { class: "max-w-full truncate whitespace-nowrap text-base leading-6 text-foreground sm:text-[15px]", "{preview}" }
                                }
                            } else if let Some(ghost) = ghost {
                                div { class: "pointer-events-none absolute inset-0 flex items-center overflow-hidden px-1.5", {ghost} }
                            }
                        }
                        if overlaid {
                            div { class: "pointer-events-none absolute inset-0 flex items-center overflow-hidden px-1.5",
                                div { class: "max-w-full truncate whitespace-nowrap text-base leading-6 text-foreground sm:text-[15px]", "{overlay}" }
                            }
                        } else if !completion.is_empty() {
                            div {
                                class: "pointer-events-none absolute inset-0 overflow-hidden whitespace-pre-wrap break-words px-1.5 py-2.5 text-base leading-6 sm:py-2 sm:text-[15px]",
                                span { class: "text-transparent", "{value}" }
                                span { class: "text-muted-foreground/40", "{completion}" }
                            }
                        }
                        textarea {
                            id: "{input_id}",
                            class: textarea_class,
                            autofocus: !field_disabled,
                            disabled: field_disabled,
                            aria_disabled: field_disabled,
                            rows: "1",
                            spellcheck: "false",
                            autocapitalize: "off",
                            autocomplete: "off",
                            "autocorrect": "off",
                            placeholder: if preview.is_empty() && !has_ghost && !overlaid { placeholder } else { String::new() },
                            value: "{value}",
                            oninput: move |event| {
                                if field_disabled {
                                    return;
                                }
                                if let Some(value) = ImeInput::from((ime, event.value())).0 {
                                    on_input.call(value);
                                }
                            },
                            onpaste: move |event| {
                                if field_disabled {
                                    event.prevent_default();
                                    return;
                                }
                                on_paste.call(());
                            },
                            oncompositionstart: move |_| {
                                let _ = ImeComposition::from((ime, true));
                            },
                            oncompositionend: move |_| {
                                if field_disabled {
                                    return;
                                }
                                if let Some(value) = ImeInput::from(ime).0 {
                                    on_input.call(value);
                                }
                            },
                            onkeydown: move |event| {
                                if field_disabled || ImeKeyHandled::from((ime, &event)).0 {
                                    return;
                                }
                                on_keydown.call(event);
                            },
                        }
                        }
                    }
                }
                if let Some(action) = action { {action} } else if mode == PromptComposerMode::Stop || show_send_button {
                    ComposerButton { mode, action_title, enabled: !disabled && action_enabled, accent_gradient, on_action }
                }
                if let Some(footer) = footer {
                    div { class: "relative z-10 order-last w-full px-2 pb-1", {footer} }
                }
            }
        }
    }
}

#[component]
pub fn ComposerButton(
    #[props(default)] mode: PromptComposerMode,
    action_title: String,
    #[props(default)] label: Option<String>,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default)] icon_class: String,
    #[props(default = true)] enabled: bool,
    #[props(default)] accent_gradient: String,
    on_action: EventHandler<()>,
) -> Element {
    let mode_class = if enabled {
        match mode {
            PromptComposerMode::Send => cn([
                "relative z-10 mr-0.5 flex h-11 w-11 shrink-0 self-center items-center justify-center rounded-xl text-white shadow-lg transition active:scale-95 hover:brightness-110 sm:h-8 sm:w-8 sm:rounded-lg",
                if accent_gradient.is_empty() { "vmux-primary-fill" } else { "bg-gradient-to-br" },
                accent_gradient.as_str(),
            ]),
            PromptComposerMode::Stop => "relative z-10 mr-0.5 flex h-11 w-11 shrink-0 self-center items-center justify-center rounded-xl bg-white/10 text-foreground-secondary shadow-sm ring-1 ring-inset ring-white/10 transition active:scale-95 hover:bg-white/60 hover:text-foreground sm:h-8 sm:w-8 sm:rounded-lg sm:bg-white/40 sm:ring-black/10 dark:sm:bg-white/[0.08] dark:sm:ring-white/10 dark:hover:bg-white/[0.14]".to_string(),
        }
    } else {
        "relative z-10 mr-0.5 flex h-11 w-11 shrink-0 cursor-default self-center items-center justify-center rounded-xl bg-white/[0.055] text-muted-foreground/35 shadow-sm ring-1 ring-inset ring-white/[0.08] sm:h-8 sm:w-8 sm:rounded-lg sm:bg-white/25 sm:ring-black/[0.06] dark:sm:bg-white/[0.055] dark:sm:ring-white/[0.08]".to_string()
    };
    rsx! {
                    button {
                        class: "{mode_class}",
                        style: label.is_some().then_some("width:auto;min-width:2rem;padding:0 .75rem;gap:.375rem;white-space:nowrap;"),
                        r#type: "button",
                        disabled: !enabled,
                        title: "{action_title}",
                        aria_label: "{action_title}",
                        onmousedown: move |event| event.prevent_default(),
                        onkeydown: move |event| {
                            if event.key() == Key::Enter || matches!(event.key(), Key::Character(key) if key == " ") {
                                event.stop_propagation();
                            }
                        },
                        onclick: move |_| {
                            if enabled {
                                on_action.call(());
                            }
                        },
                        if let Some(icon) = icon { LineIconView { icon, class: format!("h-4 w-4 {icon_class}") } } else if mode == PromptComposerMode::Stop {
                            svg {
                                class: "h-4 w-4",
                                view_box: "0 0 24 24",
                                fill: "currentColor",
                                rect { x: "6", y: "6", width: "12", height: "12", rx: "2.5" }
                            }
                        } else {
                            svg {
                                class: "h-4 w-4",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                stroke_linecap: "round",
                                stroke_linejoin: "round",
                                path { d: "M12 19V5" }
                                path { d: "M5 12l7-7 7 7" }
                            }
                        }
                        if let Some(label) = &label { span { class: "text-sm font-medium", "{label}" } }
                    }
    }
}

#[component]
pub fn ShortcutHint(shortcut: String, label: String) -> Element {
    rsx! {
        div { class: "flex items-center gap-2 text-[10px] text-muted-foreground/60",
            kbd { class: "inline-flex h-5 items-center rounded border border-border-strong bg-surface-hover px-1.5 font-mono text-[10px] font-medium text-muted-foreground", "{shortcut}" }
            span { "{label}" }
        }
    }
}

#[component]
pub fn ComposerFrame(
    #[props(default)] notice: Option<Element>,
    #[props(default)] muted: bool,
    #[props(default)] borderless: bool,
    #[props(default)] content_class: String,
    children: Element,
) -> Element {
    let attached = notice.is_some();
    rsx! {
        div {
            "data-slot": "composer-frame",
            class: if attached && borderless && !muted { "rounded-[14px] bg-card text-foreground" } else if attached && borderless { "relative text-foreground-secondary" } else if attached && muted { "rounded-[14px] bg-surface-subtle p-px text-foreground-secondary ring-1 ring-inset ring-border" } else if attached { "rounded-[14px] bg-foreground p-px text-background" } else { "relative" },
            if let Some(notice) = notice {
                {notice}
            }
            div {
                "data-slot": "composer-content",
                class: if attached {
                    format!("rounded-[13px] bg-background text-foreground [&_.vmux-prompt-box]:rounded-[13px] [&_.vmux-prompt-box]:ring-0 {content_class}")
                } else {
                    format!("relative {content_class}")
                },
                {children}
            }
        }
    }
}

#[component]
pub fn ComposerNotice(
    #[props(default)] content: Option<Element>,
    #[props(default)] class: String,
) -> Element {
    let mut retained = use_signal(|| content.clone());
    use_effect(use_reactive!(|content| {
        if content.is_some() {
            retained.set(content.clone());
        }
    }));
    let expanded = content.is_some();
    let shown = if expanded { content } else { retained() };
    rsx! {
        div {
            class: "grid transition-[grid-template-rows,opacity] duration-150 ease-in-out motion-reduce:transition-none {class}",
            style: if expanded { "grid-template-rows:1fr;opacity:1" } else { "grid-template-rows:0fr;opacity:0" },
            aria_hidden: (!expanded).to_string(),
            inert: (!expanded).then_some("true"),
            div { class: "composer-notice-content min-h-0 overflow-hidden", {shown} }
        }
    }
}

pub struct PromptFocus(pub Cow<'static, str>);

impl From<PromptFocus> for FocusClaim {
    fn from(target: PromptFocus) -> Self {
        Self {
            caret: Caret::ToEnd,
            ..Self::from(target.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::composer_bar::{ComposerBar, ComposerChip, ComposerMenuKind};
    use crate::components::notice::Notice;
    use crate::components::progress::TaskSteps;
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[component]
    fn TaskFixture() -> Element {
        rsx! {
            TaskSteps {
                steps: vec!["Choose ACP".to_string(), "Install ACP".to_string(), "Connect ACP".to_string()],
                completed_steps: vec![0],
                pending_step: Some(1),
                on_select: Some(EventHandler::new(move |_| {})),
            }
        }
    }

    #[test]
    fn setup_task_exposes_an_actionable_step_and_ordered_progress() {
        let mut dom = VirtualDom::new(TaskFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert_eq!(html.matches("<button").count(), 1);
        assert!(!html.contains("role=\"checkbox\""));
        let list = html.split("<ol ").nth(1).expect("ordered setup steps");
        let list = list.split("</ol>").next().unwrap();
        assert_eq!(list.matches("<li ").count(), 3);
        assert_eq!(list.matches("aria-current=\"step\"").count(), 1);
        assert_eq!(
            list.matches(&format!("aria-label=\"{}\"", translate("common-done")))
                .count(),
            1
        );
        for (index, row) in list.split("<li ").skip(1).enumerate() {
            let number = row.split("<span ").nth(1).unwrap();
            let (_, content) = number.split_once('>').unwrap();
            let number = content.split('<').next().unwrap();
            assert_eq!(number, format!("{}.", index + 1));
        }
        let action = list.split("<button ").nth(1).expect("explicit step action");
        let attributes = action.split('>').next().unwrap();
        assert!(!attributes.contains(" disabled=") && !attributes.ends_with(" disabled"));
        assert!(action.contains(&translate("common-continue")));
    }

    #[component]
    fn ComposerFixture(disabled: bool, #[props(default)] attached: bool) -> Element {
        let mut opened = use_signal(|| None::<ComposerMenuKind>);
        let notice = attached.then(|| {
            rsx! {
                Notice {
                    attached: true,
                    message: "This session is open elsewhere.".to_string(),
                    actions: rsx! { button { id: "retry-session", "Retry" } },
                }
            }
        });
        rsx! {
            ComposerFrame { notice,
            PromptComposer {
                disabled,
                value: "Unsent draft".to_string(),
                placeholder: "Message".to_string(),
                accent_color: String::new(),
                accent_gradient: String::new(),
                action_title: "Send".to_string(),
                action_enabled: true,
                footer: Some(rsx! {
                    ComposerBar {
                        opened: opened(),
                        agent: Some(ComposerChip {
                            label: "Codex".into(),
                            title: "Codex".into(),
                            ..ComposerChip::default()
                        }),
                        model: Some(ComposerChip {
                            label: "GPT-5".into(),
                            title: "GPT-5".into(),
                            ..ComposerChip::default()
                        }),
                        project: Some(ComposerChip {
                            label: "vmux-cloud".into(),
                            title: "vmux-cloud".into(),
                            on_open: Some(EventHandler::new(move |_| {
                                opened.set(Some(ComposerMenuKind::Project))
                            })),
                            ..ComposerChip::default()
                        }),
                        branch: Some(ComposerChip {
                            label: "main".into(),
                            title: "main".into(),
                            ..ComposerChip::default()
                        }),
                    }
                }),
                on_input: move |_| {},
                on_keydown: move |_| {},
                on_paste: move |_| {},
                on_attach: move |_| {},
                on_remove_attachment: move |_| {},
                on_action: move |_| {},
            }
            }
        }
    }

    #[test]
    fn disabling_composer_retains_draft_and_metadata_and_disables_controls() {
        for disabled in [false, true] {
            let mut dom = VirtualDom::new_with_props(
                ComposerFixture,
                ComposerFixtureProps {
                    disabled,
                    attached: false,
                },
            );
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            ComposerMarkup(&html).navigation_enabled();
            let textarea = html
                .split("<textarea")
                .nth(1)
                .unwrap()
                .split('>')
                .next()
                .unwrap();
            assert_eq!(textarea.contains(" disabled="), disabled);
            assert_eq!(textarea.contains(" autofocus"), !disabled);
            let send = html
                .split("title=\"Send\"")
                .next()
                .unwrap()
                .rsplit("<button")
                .next()
                .unwrap();
            assert_eq!(send.contains(" disabled="), disabled);
            let add = html
                .split(&format!("title=\"{}\"", translate("common-add")))
                .next()
                .unwrap()
                .rsplit("<button")
                .next()
                .unwrap();
            assert_eq!(add.contains(" disabled="), disabled);
            for text in ["Unsent draft", "Codex", "GPT-5", "vmux-cloud", "main"] {
                assert!(html.contains(text), "missing {text}");
            }
        }
    }

    #[test]
    fn attached_notice_remains_outside_the_disabled_composer_and_retains_metadata() {
        let mut dom = VirtualDom::new_with_props(
            ComposerFixture,
            ComposerFixtureProps {
                disabled: true,
                attached: true,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.find("data-slot=\"composer-notice\"").unwrap() < html.find("<fieldset").unwrap()
        );
        let retry = html
            .split("id=\"retry-session\"")
            .next()
            .unwrap()
            .rsplit("<button")
            .next()
            .unwrap();
        assert!(!retry.contains("disabled"));
        for text in ["Unsent draft", "Codex", "GPT-5", "vmux-cloud", "main"] {
            assert!(html.contains(text), "missing {text}");
        }
    }

    struct ComposerMarkup<'a>(&'a str);

    impl ComposerMarkup<'_> {
        fn navigation_enabled(&self) {
            let script = r#"
import sys
from html.parser import HTMLParser
class Node:
    def __init__(self, tag, attrs, parent=None):
        self.tag, self.attrs, self.parent = tag, dict(attrs), parent
        self.children = []
    def contains(self, target):
        while target:
            if target is self: return True
            target = target.parent
        return False
    def disabled(self):
        if 'disabled' in self.attrs: return True
        current = self.parent
        while current:
            if current.tag == 'fieldset' and 'disabled' in current.attrs:
                legend = next((child for child in current.children if child.tag == 'legend'), None)
                if not legend or not legend.contains(self): return True
            current = current.parent
        return False
class Tree(HTMLParser):
    def __init__(self):
        super().__init__()
        self.current = Node('root', [])
        self.nodes = []
    def handle_starttag(self, tag, attrs):
        node = Node(tag, attrs, self.current)
        self.current.children.append(node)
        self.nodes.append(node)
        if tag not in ['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'param', 'source', 'track', 'wbr']:
            self.current = node
    def handle_endtag(self, tag):
        current = self.current
        while current.parent:
            if current.tag == tag:
                self.current = current.parent
                return
            current = current.parent
tree = Tree()
tree.feed(sys.stdin.read())
buttons = [node for node in tree.nodes if node.tag == 'button' and node.attrs.get('title') == 'vmux-cloud']
assert len(buttons) == 1, 'project control must be a button'
assert not buttons[0].disabled(), 'project navigation inherits disabled from an ancestor'
"#;
            let mut child = Command::new("python3")
                .args(["-c", script])
                .stdin(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("Python is required for native form semantics verification");
            child
                .stdin
                .take()
                .unwrap()
                .write_all(self.0.as_bytes())
                .unwrap();
            let result = child.wait_with_output().unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }
}
