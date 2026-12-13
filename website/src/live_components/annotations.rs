use std::rc::Rc;

use dioxus::prelude::*;
use vmux_annotation::ui::AnnotationTray;
use vmux_api::BinEvent;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationClearResolvedRequest, AnnotationCreateRequest,
    AnnotationDeleteRequest, AnnotationDiffSide, AnnotationDispatchSessionRequest, AnnotationItem,
    AnnotationModeToggleRequest, AnnotationQuickNoteBodyRequest, AnnotationStatus,
    AnnotationStatusRequest, AnnotationTool, AnnotationTrayToggleRequest, AnnotationUiState,
    VisualRegion,
};
use vmux_ui::hooks::UiStateBinding;
use vmux_ui::transport::event_listener::EventListenerError;
use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

use crate::web_host::WebPageHost;

fn initial_annotation_state() -> AnnotationUiState {
    let items = vec![
        AnnotationItem {
            id: "ann-1".into(),
            number: 1,
            space_id: "pr-review".into(),
            anchor: AnnotationAnchor::BrowserElement {
                url: "http://127.0.0.1:4173/dashboard".into(),
                title: "Dashboard".into(),
                css_selector: "[data-vmux-ref='7']".into(),
                dom_path: "main > section > button".into(),
                role: "button".into(),
                accessible_name: "Deploy now".into(),
                text_excerpt: "Deploy now".into(),
                region: VisualRegion {
                    x_bp: 4200,
                    y_bp: 5400,
                    width_bp: 2400,
                    height_bp: 1100,
                    crop_path: Some("crops/ann-1-crop.png".into()),
                    context_path: Some("crops/ann-1-context.png".into()),
                },
            },
            body: "Increase CTA contrast on Light theme".into(),
            status: AnnotationStatus::Open,
            created_at_secs: 1,
            updated_at_secs: 1,
        },
        AnnotationItem {
            id: "ann-2".into(),
            number: 2,
            space_id: "pr-review".into(),
            anchor: AnnotationAnchor::DiffLine {
                repo_root: "/workspace/pulse-api".into(),
                file_path: "src/router.rs".into(),
                side: AnnotationDiffSide::Right,
                start_line: 42,
                end_line: 42,
                hunk_header: "@@ -38,6 +38,9 @@".into(),
                code_excerpt: "let delay = policy.base_backoff_ms << shift;".into(),
            },
            body: "Cap exponential backoff at policy.max_backoff_ms".into(),
            status: AnnotationStatus::Open,
            created_at_secs: 2,
            updated_at_secs: 2,
        },
    ];
    AnnotationUiState {
        mode_active: false,
        tray_open: true,
        tool: AnnotationTool::Auto,
        space_id: "pr-review".into(),
        open_count: items.len() as u32,
        items,
        drag_origin: None,
        drag_preview: None,
        hover_target: None,
        draft: None,
        quick_note_draft: String::new(),
        last_error: None,
    }
}

fn recount_open(state: &mut AnnotationUiState) {
    state.open_count = state
        .items
        .iter()
        .filter(|item| {
            matches!(
                item.status,
                AnnotationStatus::Open | AnnotationStatus::Dispatched
            )
        })
        .count() as u32;
}

struct AnnotationPreviewHost {
    state: Signal<AnnotationUiState>,
}

impl PageHost for AnnotationPreviewHost {
    fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        let mut signal = self.state;
        let Ok(mut state) = signal.try_write() else {
            return Ok(());
        };
        if id == AnnotationTrayToggleRequest::ID {
            if let Ok(req) =
                rkyv::from_bytes::<AnnotationTrayToggleRequest, rkyv::rancor::Error>(bytes)
            {
                state.tray_open = req.open.unwrap_or(!state.tray_open);
            }
        } else if id == AnnotationModeToggleRequest::ID {
            if let Ok(req) =
                rkyv::from_bytes::<AnnotationModeToggleRequest, rkyv::rancor::Error>(bytes)
            {
                if let Some(tool) = req.tool {
                    state.tool = tool;
                }
                let next = req.active.unwrap_or(!state.mode_active);
                state.mode_active = next;
                state.tray_open = !next;
            }
        } else if id == AnnotationQuickNoteBodyRequest::ID {
            if let Ok(req) =
                rkyv::from_bytes::<AnnotationQuickNoteBodyRequest, rkyv::rancor::Error>(bytes)
            {
                state.quick_note_draft = req.body;
            }
        } else if id == AnnotationCreateRequest::ID {
            if let Ok(req) = rkyv::from_bytes::<AnnotationCreateRequest, rkyv::rancor::Error>(bytes)
                && !req.body.trim().is_empty()
            {
                let next_num = state.items.iter().map(|i| i.number).max().unwrap_or(0) + 1;
                let space_id = state.space_id.clone();
                state.items.push(AnnotationItem {
                    id: format!("ann-{next_num}"),
                    number: next_num,
                    space_id,
                    anchor: req.anchor,
                    body: req.body.trim().to_string(),
                    status: AnnotationStatus::Open,
                    created_at_secs: u64::from(next_num),
                    updated_at_secs: u64::from(next_num),
                });
                state.quick_note_draft.clear();
                recount_open(&mut state);
            }
        } else if id == AnnotationStatusRequest::ID {
            if let Ok(req) = rkyv::from_bytes::<AnnotationStatusRequest, rkyv::rancor::Error>(bytes)
            {
                if let Some(item) = state.items.iter_mut().find(|item| item.id == req.id) {
                    item.status = req.status;
                }
                recount_open(&mut state);
            }
        } else if id == AnnotationDeleteRequest::ID {
            if let Ok(req) = rkyv::from_bytes::<AnnotationDeleteRequest, rkyv::rancor::Error>(bytes)
            {
                state.items.retain(|item| item.id != req.id);
                recount_open(&mut state);
            }
        } else if id == AnnotationClearResolvedRequest::ID {
            state
                .items
                .retain(|item| item.status != AnnotationStatus::Resolved);
            recount_open(&mut state);
        } else if id == AnnotationDispatchSessionRequest::ID {
            for item in &mut state.items {
                if item.status == AnnotationStatus::Open {
                    item.status = AnnotationStatus::Dispatched;
                }
            }
            recount_open(&mut state);
        }
        Ok(())
    }

    fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
        WebPageHost.listen(id, on_bytes)
    }

    fn focus_element(&self, element_id: &str) {
        WebPageHost.focus_element(element_id);
    }

    fn show_dropdown_popover(&self, element_id: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(el) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(element_id))
            {
                let _ = el.class_list().remove_1("invisible");
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = element_id;
    }

    fn watch_dropdown_dismiss(
        &self,
        popup_id: &str,
        activation: u64,
    ) -> vmux_ui::transport::DismissAnswer {
        WebPageHost.watch_dropdown_dismiss(popup_id, activation)
    }

    fn scroll_element_into_view(&self, element_id: &str) {
        WebPageHost.scroll_element_into_view(element_id);
    }

    fn scroll_element_into_view_vertical(&self, element_id: &str) {
        WebPageHost.scroll_element_into_view_vertical(element_id);
    }

    fn scroll_element_to(&self, element_id: &str, top: f64) {
        WebPageHost.scroll_element_to(element_id, top);
    }

    fn select_element_text(&self, element_id: &str) {
        WebPageHost.select_element_text(element_id);
    }
}

#[component]
pub(super) fn AnnotationsPreview(active_step: usize) -> Element {
    let state = use_signal(initial_annotation_state);
    let error = use_signal(|| None::<String>);
    use_context_provider(move || HostBinding(Rc::new(AnnotationPreviewHost { state })));
    use_context_provider(move || UiStateBinding { state, error });
    let (header_label, active_url, active_title, page_kind) = match active_step {
        1 => ("vmux://git/ · pulse-api", "vmux://git/", "pulse-api", "git"),
        2 => (
            "vmux://session/ · /address-annotations",
            "vmux://session/",
            "Batch dispatch",
            "session",
        ),
        _ => (
            "http://127.0.0.1:4173/dashboard · Browser",
            "http://127.0.0.1:4173/dashboard",
            "Dashboard",
            "browser",
        ),
    };

    rsx! {
        div {
            "data-vmux-annotations-preview": "true",
            "data-active-step": "{active_step}",
            class: "rounded-2xl border border-border bg-surface/60 px-6 py-8",
            div { class: "mx-auto flex min-h-[22rem] max-w-xl flex-col items-end",
                div { class: "flex w-full items-center justify-between rounded-xl border border-border/70 bg-card/80 px-3.5 py-2",
                    span { class: "font-mono text-xs text-muted-foreground",
                        "{header_label}"
                    }
                    AnnotationTray {
                        active_url: active_url.to_string(),
                        active_title: active_title.to_string(),
                        page_kind: page_kind.to_string(),
                        on_overlay_active: move |_| {},
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use dioxus::core::{AttributeValue, Event, Mutation};
    use dioxus_html::{
        EventData, SerializedFormData, SerializedHtmlEventConverter, SerializedMouseData,
    };

    use super::*;

    #[test]
    fn annotations_preview_roundtrips_real_tray_actions_and_toggles_popover() {
        vmux_ui::i18n::Locale::from("en-US").make_current();
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new_with_props(
            AnnotationsPreview,
            AnnotationsPreviewProps { active_step: 0 },
        );
        let initial = dom.rebuild_to_vec();
        let html0 = dioxus_ssr::render(&dom);
        assert!(html0.contains("data-vmux-dropdown-popup"));
        assert!(html0.contains("Increase CTA contrast on Light theme"));

        let input_id = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "input" => Some(*id),
                _ => None,
            })
            .expect("quick note input must exist");
        let form = EventData::Form(SerializedFormData::new(
            "Tighten sidebar blur".to_string(),
            Default::default(),
        ));
        dom.runtime()
            .handle_event("input", Event::new(form.into_any(), true), input_id);
        dom.render_immediate_to_vec();

        let add_btn = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "disabled",
                    id,
                    ..
                } => Some(*id),
                _ => None,
            })
            .expect("quick note Add button must exist");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            add_btn,
        );
        dom.render_immediate_to_vec();
        let after_add = dioxus_ssr::render(&dom);
        assert!(
            after_add.contains("Tighten sidebar blur"),
            "submitting quick note must append to AnnotationTray: {after_add}"
        );

        let resolve_label = vmux_ui::i18n::translate("annotate-resolve");
        let resolve_btn = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-label",
                    value: AttributeValue::Text(v),
                    id,
                    ..
                } if *v == resolve_label => Some(*id),
                _ => None,
            })
            .expect("Resolve action button must exist");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            resolve_btn,
        );
        dom.render_immediate_to_vec();
        let after_resolve = dioxus_ssr::render(&dom);
        assert!(after_resolve.contains("line-through"));

        let tray_label = vmux_ui::i18n::translate("annotate-title");
        let trigger_id = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-label",
                    value: AttributeValue::Text(v),
                    id,
                    ..
                } if *v == tray_label => Some(*id),
                _ => None,
            })
            .expect("AnnotationTray dropdown trigger must exist");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            trigger_id,
        );
        dom.render_immediate_to_vec();
        let after_activate = dioxus_ssr::render(&dom);
        assert!(
            !after_activate.contains("data-vmux-dropdown-popup"),
            "dropdown popup should close when annotation mode activates: {after_activate}"
        );
        assert!(
            after_activate.contains("aria-pressed"),
            "trigger should reflect active annotation mode: {after_activate}"
        );

        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            trigger_id,
        );
        dom.render_immediate_to_vec();
        let after_deactivate = dioxus_ssr::render(&dom);
        assert!(
            after_deactivate.contains("data-vmux-dropdown-popup"),
            "dropdown popup should reopen when annotation mode deactivates: {after_deactivate}"
        );
    }
}
