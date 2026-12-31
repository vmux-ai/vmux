use crate::{
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryCursorRequest,
    GalleryDialogRequest, GalleryProgressRequest, GalleryTextRequest, GalleryUiState, Story,
};
use dioxus::prelude::component;
use dioxus::prelude::*;
use std::collections::HashMap;
use vmux_ui::agent_logo::MatchedLogo;
use vmux_ui::back::{BackButton, PageBack};
use vmux_ui::components::avatar::{Avatar, Identicon, IdentityOrb, ProviderThumbnail};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant, IconButton};
use vmux_ui::components::card::{
    Card, CardContent, CardDescription, CardHeader, CardTitle, CardVariant,
};
use vmux_ui::components::checkbox::{Checkbox, CheckboxTone};
use vmux_ui::components::dialog::{DialogContent, DialogDescription, DialogRoot, DialogTitle};
use vmux_ui::components::field::{FieldLayout, FormField, SettingRow};
use vmux_ui::components::input::{ActionInput, Input, InputGroup, InputSize};
use vmux_ui::components::progress::{LoadingIcon, Progress, ProgressIndicator};
use vmux_ui::components::select::{
    Select, SelectField, SelectGroup, SelectItemIndicator, SelectList, SelectOption,
    SelectOptionItem, SelectSize, SelectTrigger, SelectValue,
};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::components::switch::{Switch, SwitchSize};
use vmux_ui::components::textarea::{Textarea, TextareaVariant};
use vmux_ui::components::video_preview::DemoVideoPreview;
use vmux_ui::directory::{DirectoryEntryVisual, DirectoryNavigator};
use vmux_ui::favicon::{Favicon, GlobeIcon};
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::matrix_rain::{MatrixLoader, MatrixRain};
use vmux_ui::prompt_ghost::PromptGhost;

#[component]
pub(crate) fn AuxiliaryPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    use_context_provider(move || {
        PageBack(EventHandler::new(move |_| {
            let _ = send(&GalleryClickRequest {
                revision,
                label: "BackButton".into(),
            });
        }))
    });
    let count = state.examples.files.len().max(1);
    rsx! {
        fieldset { disabled: state.disabled, class: "space-y-6",
            match state.story {
                Story::Favicon => rsx! {
                    div { class: "flex items-center gap-6",
                        Favicon { favicon_url: MatchedLogo::from("claude-acp").0.map(String::from).unwrap_or_default(), url: "", class: "size-8" }
                        Favicon { favicon_url: "", url: "about:blank", class: "size-8", globe_class: "size-8" }
                        GlobeIcon { class: "size-8" }
                    }
                },
                Story::TypeIcon => rsx! {
                    div { class: "flex items-center gap-6",
                        for path in ["example.rs", "Cargo.toml", "src"] {
                            TypeIcon { path, is_dir: path == "src", class: "size-8" }
                        }
                    }
                },
                Story::PromptGhost => rsx! {
                    div { class: "max-w-xl space-y-8 overflow-hidden",
                        PromptGhost { accent_bg: "bg-primary/10", terminal: false }
                        PromptGhost { accent_bg: "bg-primary/10", terminal: true }
                    }
                },
                Story::MatrixRain => rsx! {
                    div { class: "relative h-56 overflow-hidden rounded-lg",
                        MatrixRain { accent_rgb: "var(--primary)", words: vec!["VMUX".into(), "UI".into()], columns: 24 }
                    }
                    MatrixLoader { label: translate("gallery-sample"), class: "h-56 w-full", columns: 24 }
                },
                Story::BackButton => rsx! { BackButton {} },
                Story::DirectoryNavigator => rsx! {
                    div { class: "flex h-80 overflow-auto rounded-lg bg-foreground/[0.025]",
                        DirectoryNavigator {
                            path: if state.text.is_empty() { "/example".into() } else { state.text.clone() },
                            parent_entries: state.examples.files.clone(),
                            entries: state.examples.files.clone(),
                            children: Some(state.examples.files.clone()),
                            selected: state.cursor,
                            thumbs: HashMap::new(),
                            preview: rsx! { {translate("gallery-sample")} },
                            on_select: move |(cursor, entry): (usize, vmux_contract::event::FileDirEntry)| {
                                let _ = send(&GalleryCursorRequest { revision, cursor });
                                let _ = send(&GalleryClickRequest { revision, label: format!("DirectoryNavigator.select:{}", entry.name) });
                            },
                            on_ascend: move |text| { let _ = send(&GalleryTextRequest { revision, text }); },
                            on_descend: move |text| { let _ = send(&GalleryTextRequest { revision, text }); },
                            on_open: move |entry: vmux_contract::event::FileDirEntry| { let _ = send(&GalleryClickRequest { revision, label: format!("DirectoryNavigator.open:{}", entry.name) }); },
                            on_next: move |_| { let _ = send(&GalleryCursorRequest { revision, cursor: (state.cursor + 1) % count }); },
                            on_previous: move |_| { let _ = send(&GalleryCursorRequest { revision, cursor: (state.cursor + count - 1) % count }); },
                            on_activate: move |_| { let _ = send(&GalleryClickRequest { revision, label: "DirectoryNavigator.activate".into() }); },
                            on_parent: move |_| { let _ = send(&GalleryTextRequest { revision, text: "/example".into() }); },
                            on_toggle_hidden: move |_| { let _ = send(&GalleryCheckedRequest { revision, checked: !state.checked }); },
                        }
                    }
                    div { class: "flex gap-4",
                        for entry in state.examples.files.clone() {
                            DirectoryEntryVisual { entry, thumb: None }
                        }
                    }
                },
                _ => rsx! {},
            }
        }
    }
}

#[component]
pub(crate) fn BasicPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    match state.story {
        Story::Button => rsx! { Buttons { state } },
        Story::Input => rsx! {
                div { class: "mx-auto w-full max-w-xl space-y-6",
                Input {
                    class: "w-full max-w-sm",
                    value: state.text.clone(),
                    disabled: state.disabled,
                    placeholder: translate("gallery-sample"),
                    aria_label: "Input",
                    oninput: move |event: FormEvent| { let _ = send(&GalleryTextRequest { revision, text: event.value() }); },
        }
                fieldset { disabled: state.disabled, class: "contents",
                ActionInput {
                    value: state.text.clone(), placeholder: translate("gallery-sample"),
                    aria_label: "ActionInput", action_label: translate("gallery-sample"),
                    class: "relative flex w-full items-center", input_class: "w-full rounded-md bg-background p-2",
                    oninput: move |event: FormEvent| { let _ = send(&GalleryTextRequest { revision, text: event.value() }); },
                    onkeydown: move |event: KeyboardEvent| { if event.key() == Key::Enter { let _ = send(&GalleryClickRequest { revision, label: "ActionInput.enter".into() }); } },
                    onblur: move |_| { let _ = send(&GalleryClickRequest { revision, label: "ActionInput.blur".into() }); },
                    onaction: move |_| { let _ = send(&GalleryClickRequest { revision, label: "ActionInput.action".into() }); },
                    "+"
                }
                }
                }
            },
        Story::Textarea => rsx! { Textareas { state } },
        Story::Checkbox => rsx! {
            div { class: "flex flex-col gap-4",
                for tone in [CheckboxTone::Primary, CheckboxTone::Neutral] {
                    label { class: "flex items-center gap-3 text-sm",
                        Checkbox {
                            tone,
                            checked: state.checked,
                            disabled: state.disabled,
                            on_checked_change: move |checked| { let _ = send(&GalleryCheckedRequest { revision, checked }); },
                        }
                        {translate("gallery-sample")}
                    }
                }
            }
        },
        Story::Field => rsx! {
            div { class: "mx-auto w-full max-w-xl divide-y divide-border rounded-xl border border-border/70 bg-card/65 px-4 py-2",
                FormField {
                    label: translate("gallery-sample"),
                    html_for: "gallery-field-inline".to_string(),
                    description: Some(translate("gallery-sample")),
                    layout: FieldLayout::Inline,
                    dirty: !state.text.is_empty(),
                    on_reset: move |_| {
                        let _ = send(&GalleryTextRequest { revision, text: String::new() });
                    },
                    InputGroup {
                        size: InputSize::Sm,
                        disabled: state.disabled,
                        class: "w-32".to_string(),
                        trailing: rsx! { span { class: "pr-2 text-xs text-muted-foreground", "px" } },
                        Input {
                            id: "gallery-field-inline",
                            size: InputSize::Sm,
                            value: state.text.clone(),
                            disabled: state.disabled,
                            placeholder: "14",
                            oninput: move |event: FormEvent| { let _ = send(&GalleryTextRequest { revision, text: event.value() }); },
                        }
                    }
                }
                SettingRow {
                    label: translate("gallery-sample"),
                    html_for: "gallery-field-select".to_string(),
                    layout: FieldLayout::Inline,
                    SelectField {
                        id: "gallery-field-select".to_string(),
                        size: SelectSize::Sm,
                        disabled: state.disabled,
                        value: state.choice.clone(),
                        items: vec![
                            SelectOptionItem::from(("one", translate("gallery-option-one"))),
                            SelectOptionItem::from(("two", translate("gallery-option-two"))),
                        ],
                        onselect: move |choice| { let _ = send(&GalleryChoiceRequest { revision, choice }); },
                    }
                }
            }
        },
        Story::VideoPreview => rsx! {
            DemoVideoPreview {
                video_url: "https://pub-0da304c6d0ce4c7eab8b222e091dfa09.r2.dev/demos/layout.mp4".to_string(),
                poster_url: "https://pub-0da304c6d0ce4c7eab8b222e091dfa09.r2.dev/demos/layout.jpg".to_string(),
                title: translate("gallery-sample"),
                caption: translate("gallery-description"),
                class: "mx-auto max-w-xl".to_string(),
            }
        },
        Story::Switch => rsx! {
            div { class: "flex items-center gap-6",
                label { class: "flex items-center gap-3 text-sm",
                    Switch {
                        size: SwitchSize::Sm,
                        checked: Some(state.checked),
                        disabled: state.disabled,
                        on_checked_change: move |checked| { let _ = send(&GalleryCheckedRequest { revision, checked }); },
                    }
                    "Sm"
                }
                label { class: "flex items-center gap-3 text-sm",
                    Switch {
                        size: SwitchSize::Md,
                        checked: Some(state.checked),
                        disabled: state.disabled,
                        on_checked_change: move |checked| { let _ = send(&GalleryCheckedRequest { revision, checked }); },
                    }
                    {translate("gallery-sample")}
                }
            }
        },
        Story::Select => rsx! {
            Select::<String> {
                value: Some(state.choice),
                disabled: state.disabled,
                on_value_change: move |choice: Option<String>| {
                    if let Some(choice) = choice { let _ = send(&GalleryChoiceRequest { revision, choice }); }
                },
                SelectTrigger { aria_label: "Select", SelectValue {} }
                SelectList { SelectGroup {
                    for (index, choice) in ["one", "two", "three"].into_iter().enumerate() {
                        SelectOption::<String> {
                            value: choice.to_string(),
                            index,
                            text_value: translate(&format!("gallery-option-{choice}")),
                            {translate(&format!("gallery-option-{choice}"))}
                            SelectItemIndicator {}
                        }
                    }
                } }
            }
        },
        Story::Dialog => rsx! { DialogPreview { state } },
        Story::Card => rsx! {
            div { class: "flex flex-wrap gap-6",
                for variant in [CardVariant::Default, CardVariant::Panel] {
                    Card { variant, class: "w-full max-w-sm",
                        CardHeader {
                            CardTitle { {translate("gallery-sample")} }
                            CardDescription { {translate("gallery-description")} }
                        }
                        CardContent {
                            Button { disabled: state.disabled, size: ButtonSize::Sm,
                                onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "Card".into() }); },
                                {translate("gallery-sample")}
                            }
                        }
                    }
                }
            }
        },
        Story::Avatar => rsx! {
            div { class: "flex flex-col gap-6",
                Input {
                    value: state.text.clone(),
                    disabled: state.disabled,
                    aria_label: translate("gallery-sample"),
                    placeholder: translate("gallery-sample"),
                    oninput: move |event: FormEvent| { let _ = send(&GalleryTextRequest { revision, text: event.value() }); },
                }
                div { class: "flex items-center gap-4",
                    for class in ["size-6", "size-10", "size-16"] {
                        Avatar { seed: state.text.clone(), background: "", alt: translate("gallery-sample"), class }
                    }
                }
                div { class: "flex items-center gap-4",
                    ProviderThumbnail { seed: state.text.clone(), background: "", alt: "ProviderThumbnail", class: "size-10" }
                    Identicon { seed: state.text.clone(), alt: "Identicon", class: "size-10" }
                    IdentityOrb { seed: state.text.clone(), alt: "IdentityOrb", class: "size-10" }
                }
            }
        },
        Story::Progress => rsx! {
            div { class: "flex w-full max-w-sm flex-col gap-6",
                Progress { value: state.progress, max: 100.0, aria_label: "Progress", ProgressIndicator {} }
                input {
                    r#type: "range", min: "0", max: "100", value: "{state.progress}",
                    disabled: state.disabled,
                    aria_label: "Progress",
                    oninput: move |event| {
                        if let Ok(value) = event.value().parse() { let _ = send(&GalleryProgressRequest { revision, value }); }
                    },
                }
                Progress { value: None, aria_label: "Progress", ProgressIndicator {} }
                LoadingIcon {}
            }
        },
        Story::Skeleton => rsx! {
            div { class: "flex w-full max-w-sm items-center gap-4",
                Skeleton { class: "size-12 rounded-full" }
                div { class: "flex flex-1 flex-col gap-3",
                    Skeleton { class: "h-4 w-full" }
                    Skeleton { class: "h-4 w-2/3" }
                }
            }
        },
        _ => rsx! {},
    }
}

#[component]
fn Buttons(state: GalleryUiState) -> Element {
    let disabled = state.disabled;
    let revision = state.revision;
    if state.button_variant != "all" || state.button_size != "all" {
        return rsx! {
            div { class: "flex w-full flex-col gap-5",
                for (variant, name) in [
                    (ButtonVariant::Primary, "primary"),
                    (ButtonVariant::Secondary, "secondary"),
                    (ButtonVariant::Destructive, "destructive"),
                    (ButtonVariant::Outline, "outline"),
                    (ButtonVariant::Ghost, "ghost"),
                ] {
                    if state.button_variant == "all" || state.button_variant == name {
                        div { class: "flex flex-wrap items-center gap-3",
                            span { class: "w-20 font-mono text-xs text-muted-foreground", "{name}" }
                            for (size, label) in [
                                (ButtonSize::Xs, "xs"),
                                (ButtonSize::Sm, "sm"),
                                (ButtonSize::Md, "md"),
                                (ButtonSize::Icon, "icon"),
                                (ButtonSize::Block, "block"),
                            ] {
                                if state.button_size == "all" || state.button_size == label {
                                    Button { variant, size, disabled,
                                        onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: format!("{name}/{label}") }); },
                                        if state.text.is_empty() { "{label}" } else { "{state.text}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        };
    }
    rsx! {
        div { class: "flex w-full flex-col gap-5",
            div { class: "flex flex-wrap items-center gap-3",
                IconButton { label: "IconButton", icon: LineIcon::Plus, disabled,
                    onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "IconButton".into() }); },
                }
                Button { size: ButtonSize::Icon, disabled,
                    LineIconView { icon: LineIcon::Check, class: "size-3.5".to_string() }
                }
                Button { size: ButtonSize::Block, disabled,
                    onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: "Button/Block".into() }); },
                    "Block"
                }
            }
            for (variant, name) in [
                (ButtonVariant::Primary, "Primary"),
                (ButtonVariant::Secondary, "Secondary"),
                (ButtonVariant::Destructive, "Destructive"),
                (ButtonVariant::Outline, "Outline"),
                (ButtonVariant::Ghost, "Ghost"),
            ] {
                if state.button_variant == "all" || state.button_variant == name.to_ascii_lowercase() {
                div { class: "flex flex-wrap items-center gap-3",
                    span { class: "w-20 font-mono text-xs text-muted-foreground", "{name}" }
                    for (size, label) in [(ButtonSize::Xs, "Xs"), (ButtonSize::Sm, "Sm"), (ButtonSize::Md, "Md")] {
                        if state.button_size == "all" || state.button_size == label.to_ascii_lowercase() {
                        Button {
                            variant, size, disabled,
                            onclick: move |_| { let _ = send(&GalleryClickRequest { revision, label: format!("{name}/{label}") }); },
                            if state.text.is_empty() { "{label}" } else { "{state.text}" }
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
fn Textareas(state: GalleryUiState) -> Element {
    let revision = state.revision;
    rsx! {
        div { class: "flex w-full max-w-md flex-col gap-4",
            for variant in [TextareaVariant::Default, TextareaVariant::Fade, TextareaVariant::Outline, TextareaVariant::Ghost] {
                label { class: "flex flex-col gap-2",
                    span { class: "font-mono text-xs text-muted-foreground", "{<&str>::from(variant)}" }
                    Textarea {
                        variant,
                        value: state.text.clone(),
                        disabled: state.disabled,
                        placeholder: translate("gallery-sample"),
                        oninput: move |event: FormEvent| { let _ = send(&GalleryTextRequest { revision, text: event.value() }); },
                    }
                }
            }
        }
    }
}

#[component]
fn DialogPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    rsx! {
        Button {
            disabled: state.disabled,
            onclick: move |_| { let _ = send(&GalleryDialogRequest { revision, open: true }); },
            {translate("gallery-open-dialog")}
        }
        DialogRoot {
            open: Some(state.dialog_open),
            on_open_change: move |open| { let _ = send(&GalleryDialogRequest { revision, open }); },
            DialogContent {
                DialogTitle { {translate("gallery-sample")} }
                DialogDescription { {translate("gallery-description")} }
                Button {
                    variant: ButtonVariant::Secondary,
                    onclick: move |_| { let _ = send(&GalleryDialogRequest { revision, open: false }); },
                    {translate("gallery-close")}
                }
            }
        }
    }
}
