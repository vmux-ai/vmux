use dioxus::prelude::*;
use vmux_project::contract::{
    ProjectFolderPickRequest, ProjectFormCloseRequest, ProjectFormNameRequest,
    ProjectFormRepositoryRequest, ProjectFormSourceRequest, ProjectFormUiState, ProjectSaveRequest,
    ProjectSource, ProjectSourceKind,
};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::{DialogContent, DialogRoot, DialogTitle};
use vmux_ui::components::field::{FieldLayout, FormField};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};

#[component]
pub(super) fn ProjectEditor() -> Element {
    let form = use_ui_state::<ProjectFormUiState>().state;
    let editing = form.read().editing.is_some();
    rsx! {
        DialogRoot {
            open: true,
            on_open_change: move |open: bool| {
                if !open {
                    let _ = send(&ProjectFormCloseRequest);
                }
            },
            DialogContent { class: "max-w-[min(460px,calc(100vw-2rem))] p-4",
                DialogTitle { {translate(if editing { "project-edit" } else { "project-new" })} }
                ProjectForm {}
            }
        }
    }
}

#[component]
fn ProjectForm() -> Element {
    let ime = use_ime_guard();
    let form = use_ui_state::<ProjectFormUiState>().state;
    let state = form.read().clone();
    let pending = state.pending;
    let editing = state.editing.is_some();
    let ready = !state.name.trim().is_empty()
        && match state.source {
            ProjectSourceKind::New => true,
            ProjectSourceKind::Local => !state.directory.is_empty(),
            ProjectSourceKind::Github => !state.repository.trim().is_empty(),
        };
    let submit_state = state.clone();
    let pick_request_id = state.request_id.clone();
    let pick_directory = state.directory.clone();
    rsx! {
        form {
            class: "flex flex-col gap-4",
            onkeydown: move |event: KeyboardEvent| {
                if event.key() != Key::Escape {
                    event.stop_propagation();
                }
            },
            onsubmit: move |event: FormEvent| {
                event.prevent_default();
                if !ready || pending {
                    return;
                }
                let selected = match submit_state.source {
                    ProjectSourceKind::New => ProjectSource::New,
                    ProjectSourceKind::Local => ProjectSource::Local(submit_state.directory.clone()),
                    ProjectSourceKind::Github => ProjectSource::Github(submit_state.repository.clone()),
                };
                let _ = send(&ProjectSaveRequest {
                    request_id: submit_state.request_id.clone(),
                    project: submit_state.editing.clone(),
                    revision: submit_state.revision,
                    name: submit_state.name.clone(),
                    source: selected,
                });
            },
            FormField {
                label: translate("project-name-placeholder"),
                html_for: "vmux-project-name".to_string(),
                layout: FieldLayout::Stacked,
                Input {
                    id: "vmux-project-name",
                    size: InputSize::Md,
                    autofocus: true,
                    value: state.name.clone(),
                    disabled: pending,
                    oncompositionstart: move |_| {
                        let _ = ImeComposition::from((ime, true));
                    },
                    oncompositionend: move |_| {
                        let _ = ImeComposition::from((ime, false));
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        if ImeKeyHandled::from((ime, &event)).0 {
                            event.prevent_default();
                            event.stop_propagation();
                        }
                    },
                    oninput: move |event: FormEvent| {
                        let _ = send(&ProjectFormNameRequest { name: event.value() });
                    },
                }
            }
            div { class: "flex flex-col gap-2",
                span { class: "text-xs text-muted-foreground", {translate("project-source")} }
                div { class: "flex flex-wrap gap-2",
                    if !editing {
                        SourceChoice { value: ProjectSourceKind::New, current: state.source, disabled: pending }
                    }
                    SourceChoice { value: ProjectSourceKind::Local, current: state.source, disabled: pending }
                    SourceChoice { value: ProjectSourceKind::Github, current: state.source, disabled: pending }
                }
            }
            if state.source == ProjectSourceKind::Local {
                div { class: "flex min-w-0 flex-wrap items-center gap-2 sm:flex-nowrap",
                    span { class: "min-w-0 flex-1 truncate rounded-md bg-foreground/[0.045] px-3 py-2 text-xs text-muted-foreground", title: state.directory.clone(), "{state.directory}" }
                    Button {
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Ghost,
                        disabled: pending,
                        onclick: move |_| {
                            if pending {
                                return;
                            }
                            let _ = send(&ProjectFolderPickRequest {
                                request_id: pick_request_id.clone(),
                                directory: pick_directory.clone(),
                            });
                        },
                        {translate("agent-project-choose")}
                    }
                }
            } else if state.source == ProjectSourceKind::Github {
                FormField {
                    label: translate("project-github-repository"),
                    html_for: "vmux-project-repository".to_string(),
                    description: Some(translate("project-clone-description")),
                    layout: FieldLayout::Stacked,
                    Input {
                        id: "vmux-project-repository",
                        size: InputSize::Md,
                        placeholder: translate("project-repository-placeholder"),
                        value: state.repository.clone(),
                        disabled: pending,
                        oninput: move |event: FormEvent| {
                            let _ = send(&ProjectFormRepositoryRequest { repository: event.value() });
                        },
                    }
                }
            }
            if let Some(error) = state.error {
                p { role: "alert", class: "text-xs text-destructive", "{error}" }
            }
            div { class: "flex justify-end gap-2",
                Button {
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    onclick: move |_| {
                        let _ = send(&ProjectFormCloseRequest);
                    },
                    {translate(if pending { "common-close" } else { "common-cancel" })}
                }
                button {
                    r#type: "submit",
                    class: "rounded-md bg-primary px-4 py-2 text-xs font-medium text-primary-foreground disabled:opacity-50",
                    disabled: !ready || pending,
                    {translate(if editing { "common-save" } else { "project-create" })}
                }
            }
        }
    }
}

#[component]
fn SourceChoice(value: ProjectSourceKind, current: ProjectSourceKind, disabled: bool) -> Element {
    let label = match value {
        ProjectSourceKind::New => "project-new-repository",
        ProjectSourceKind::Local => "project-local-folder",
        ProjectSourceKind::Github => "project-github-repository",
    };
    let icon = match value {
        ProjectSourceKind::New => LineIcon::Plus,
        ProjectSourceKind::Local => LineIcon::FileOutput,
        ProjectSourceKind::Github => LineIcon::GitFork,
    };
    rsx! {
        button {
            r#type: "button",
            class: if value == current { "flex items-center gap-1.5 rounded-md bg-foreground/10 px-3 py-2 text-xs text-foreground" } else { "flex items-center gap-1.5 rounded-md bg-foreground/[0.025] px-3 py-2 text-xs text-muted-foreground hover:bg-foreground/5" },
            aria_pressed: value == current,
            aria_label: translate(label),
            disabled,
            onclick: move |_| {
                let _ = send(&ProjectFormSourceRequest { source: value });
            },
            LineIconView { icon, class: "size-3.5" }
            {translate(label)}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::pin;
    use std::rc::Rc;
    use std::task::{Context, Waker};

    use super::*;
    use dioxus::core::{AttributeValue, Mutation};
    use dioxus_html::SerializedHtmlEventConverter;
    use dioxus_html::{EventData, SerializedMouseData};
    use rkyv::rancor;
    use vmux_api::{BinEvent, UiState, UiStateFrame};
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    #[component]
    fn FormPreview() -> Element {
        rsx! { ProjectForm {} }
    }

    #[test]
    fn github_and_local_choices_switch_the_creation_form_inputs() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let listeners: Rc<RefCell<Vec<BytesListener>>> = Rc::new(RefCell::new(Vec::new()));
        let current = Rc::new(RefCell::new(ProjectFormUiState::default()));
        let listen_ref = Rc::clone(&listeners);
        let emit_listeners = Rc::clone(&listeners);
        let emit_state = Rc::clone(&current);
        let binding = HostBinding::from(PageHost {
            listen: Box::new(move |id, listener| {
                if id == ProjectFormUiState::id() {
                    listen_ref.borrow_mut().push(listener);
                }
                Ok(())
            }),
            send: Box::new(move |id, payload| {
                if id == ProjectFormSourceRequest::id() {
                    let request =
                        rkyv::from_bytes::<ProjectFormSourceRequest, rancor::Error>(payload)
                            .unwrap();
                    let mut state = emit_state.borrow_mut();
                    state.source = request.source;
                    let frame = UiStateFrame::<
                        ProjectFormUiState,
                        <ProjectFormUiState as UiState>::Update,
                    >::Snapshot(state.clone());
                    let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
                    for listener in emit_listeners.borrow_mut().iter_mut() {
                        listener(&bytes);
                    }
                }
                Ok(())
            }),
            ..PageHost::default()
        });
        let mut dom = VirtualDom::new(FormPreview);
        dom.provide_root_context(binding);
        let rendered = dom.rebuild_to_vec();
        for _ in 0..4 {
            let mut context = Context::from_waker(Waker::noop());
            let _ = pin!(dom.wait_for_work()).poll(&mut context);
            dom.render_immediate_to_vec();
        }
        let mut github = None;
        let mut local = None;
        for edit in &rendered.edits {
            if let Mutation::SetAttribute {
                name: "aria-label",
                value: AttributeValue::Text(value),
                id,
                ..
            } = edit
            {
                if value == &translate("project-github-repository") {
                    github = Some(*id);
                }
                if value == &translate("project-local-folder") {
                    local = Some(*id);
                }
            }
        }
        assert!(!dioxus_ssr::render(&dom).contains(&translate("project-repository-placeholder")));
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            github.expect("GitHub source choice"),
        );
        dom.render_immediate_to_vec();
        assert!(dioxus_ssr::render(&dom).contains(&translate("project-repository-placeholder")));
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            local.expect("local source choice"),
        );
        dom.render_immediate_to_vec();
        let local = dioxus_ssr::render(&dom);
        assert!(!local.contains(&translate("project-repository-placeholder")));
        assert!(local.contains(&translate("agent-project-choose")));
    }
}
