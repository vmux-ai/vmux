use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_api::input::{KeyContextRequest, KeyStroke};
use vmux_session::StageSummary;
#[cfg(test)]
use vmux_session::{SessionSummary, SessionSummaryProjection};
use vmux_ui::components::dialog::ConfirmDialog;
use vmux_ui::components::empty_state::EmptyState;
use vmux_ui::components::error_boundary::PaneErrorBoundary;
use vmux_ui::components::manager::{ManagerPage, ManagerView, WorkspaceLayout};
use vmux_ui::components::page_address::{
    PageBreadcrumbs, PageToolbar, ToolbarControl, ToolbarViewControls,
};
use vmux_ui::dom::DocumentSelection;
use vmux_ui::hooks::{
    ClaimedCommand, KeyClaimed, Unclaimed, send, use_key_claim, use_theme, use_ui_selector,
    use_ui_state,
};
use vmux_ui::i18n::{translate, translate_humanized};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::navigation::PageNavigation;

use crate::event::{ManagerSelectionCleared, SessionRepositories};
use crate::state::ManagerUiState;
#[cfg(all(test, feature = "app"))]
use crate::state::SessionCatalogUiState;

use compare::CompareSessionsDialog;
use filters::{SessionCategories, SessionSearch, SessionsSkeleton};
use groups::SessionGroups;
pub(super) use meta::SessionMetaPanel;

use super::manager_controller::*;
use super::manager_model::*;

mod actions;
mod compare;
mod filters;
mod groups;
mod items;
mod meta;
mod plan;
mod virtual_plan;

#[component]
pub fn SessionsManager() -> Element {
    use_theme();
    let ui = use_ui_state::<ManagerUiState>();
    let controls = use_session_controls(ui.state);
    let filter_picker = use_filter_picker();
    let optimistic_archived = use_signal(HashMap::<String, bool>::new);
    let optimistic_leaving = use_signal(HashSet::<String>::new);
    let presentation = use_ui_selector(ui, |state| state.clone());
    let mut state = presentation();
    let stage_catalog = use_memo(move || presentation.read().snapshot.stages.clone());
    let mutations = use_session_mutations(
        Some(ui.state),
        Some(optimistic_archived),
        Some(optimistic_leaving),
    );
    use_effect(move || {
        let () = ReconcileMutations {
            mutations,
            snapshot: &presentation.read(),
        }
        .into();
    });
    let () = OptimisticPresentation {
        mutations,
        presentation: &mut state,
    }
    .into();
    let delete_confirm_open = use_signal(|| false);
    let compare_open = use_signal(|| false);
    let dialog_open = use_memo(move || delete_confirm_open() || compare_open());
    let keys = use_key_claim(Unclaimed::Forwards, move || {
        if dialog_open() {
            Vec::new()
        } else {
            vec!["page == sessions".to_string()]
        }
    });
    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });
    let selection = SessionSelection(ui.state);
    use_context_provider(|| mutations);
    use_context_provider(|| selection);
    use_context_provider(|| stage_catalog);
    let presentation = Rc::new(state);
    rsx! {
        div {
            class: "h-full min-h-0 outline-none",
            tabindex: "-1",
            onkeydown: move |event: KeyboardEvent| {
                let claimed = ClaimedCommand::from((&keys, &event)).0.is_some();
                let _ = KeyClaimed::from((&keys, &event, |stroke: KeyStroke| {
                    if dialog_open() || stroke.repeat {
                        return true;
                    }
                    if stroke.mods.ctrl
                        && !stroke.mods.alt
                        && !stroke.mods.super_key
                        && stroke.code == "KeyC"
                        && bool::from(DocumentSelection)
                    {
                        return true;
                    }
                    (stroke.mods.super_key || stroke.mods.alt) && !claimed
                }));
            },
            ManagerPage {
                PaneErrorBoundary {
                    title: translate("sessions-title"),
                    class: "flex-1".to_string(),
                    SessionsManagerContent {
                        controls,
                        filter_picker,
                        presentation,
                        delete_confirm_open,
                        compare_open,
                    }
                }
            }
        }
    }
}

#[component]
pub fn SessionCollection(
    groups: Vec<StageGroup>,
    stages: Vec<StageSummary>,
    view: ManagerView,
    #[props(default)] preview: Option<usize>,
) -> Element {
    let reactive_stages = stages.clone();
    let stage_catalog = use_memo(use_reactive!(|(reactive_stages,)| reactive_stages.clone()));
    let mutations = use_session_mutations(None, None, None);
    use_context_provider(|| mutations);
    use_context_provider(|| stage_catalog);
    let repositories = SessionRepositories {
        ready: true,
        ..Default::default()
    };
    rsx! { SessionGroups { groups, repositories, view, preview } }
}

#[component]
fn SessionsManagerActions(
    controls: SessionControls,
    location: PageAddress,
    presentation: Rc<ManagerPresentation>,
    mut delete_confirm_open: Signal<bool>,
    mut compare_open: Signal<bool>,
) -> Element {
    let selection = use_context::<SessionSelection>();
    let selected_sessions = Vec::from(VisibleSelection {
        selection,
        presentation: presentation.as_ref(),
    });
    let selected_count = selected_sessions.len();
    let selected_targets: Vec<ArchiveTarget> =
        selected_sessions.iter().map(ArchiveTarget::from).collect();
    let selected_archived =
        !selected_targets.is_empty() && selected_targets.iter().all(|target| target.archived);
    let selected_deletable: Vec<DeleteTarget> =
        selected_sessions.iter().map(DeleteTarget::from).collect();
    let mutations = use_context::<SessionMutations>();
    let deleted_provider_count = usize::from(mutations);
    let mut toolbar = Vec::new();
    toolbar.push(ToolbarControl {
        icon: Some(LineIcon::Plus),
        ..ToolbarControl::from((translate("onboarding-setup"), move |_| {
            let () = PageNavigation::from("vmux://start/onboarding/agent").into();
        }))
    });
    toolbar.push(ToolbarControl {
        icon: Some(LineIcon::Columns3),
        ..ToolbarControl::from((translate("sessions-compare-action"), move |_| {
            compare_open.set(true);
        }))
    });
    if deleted_provider_count > 0 {
        toolbar.push(ToolbarControl {
            icon: Some(LineIcon::RotateCcw),
            ..ToolbarControl::from((translate("sessions-restore-deleted"), move |_| {
                mutations.restore_deleted.call(())
            }))
        });
    }
    if selected_count > 0 {
        toolbar.push(ToolbarControl::from(selected_count.to_string()));
        toolbar.push(ToolbarControl {
            icon: Some(if selected_archived {
                LineIcon::RotateCcw
            } else {
                LineIcon::Archive
            }),
            ..ToolbarControl::from((
                translate(if selected_archived {
                    "common-restore"
                } else {
                    "common-archive"
                }),
                move |_| {
                    if selected_archived {
                        mutations.restore.call(selected_targets.clone());
                    } else {
                        mutations.archive.call(selected_targets.clone());
                    }
                    let _ = send(&ManagerSelectionCleared);
                },
            ))
        });
        if !selected_deletable.is_empty() {
            toolbar.push(ToolbarControl {
                icon: Some(LineIcon::Trash),
                ..ToolbarControl::from((translate("sessions-delete"), move |_| {
                    delete_confirm_open.set(true)
                }))
            });
        }
        toolbar.push(ToolbarControl {
            icon: Some(LineIcon::X),
            ..ToolbarControl::from((translate("common-cancel"), move |_| {
                let _ = send(&ManagerSelectionCleared);
            }))
        });
    }
    for (index, filter) in presentation.filters.iter().enumerate() {
        let filter =
            crate::manager::SessionFilterPresentation::from(crate::manager::SessionFilterOps {
                filter,
                stages: &presentation.snapshot.stages,
            });
        toolbar.push(ToolbarControl {
            icon: Some(LineIcon::X),
            show_label: true,
            ..ToolbarControl::from((filter.label.clone(), move |_| {
                controls.remove_filter.call(index)
            }))
        });
    }
    let mut view_controls = ToolbarViewControls::from((
        ManagerView::from(controls),
        translate("sessions-view-list"),
        translate("sessions-view-board"),
        move |view| controls.set_view.call(view),
    ))
    .0;
    if let Some(mut board) = view_controls.pop() {
        board.icon = Some(LineIcon::Columns3);
        view_controls.push(board);
    }
    toolbar.extend(view_controls);
    toolbar.push(ToolbarControl {
        icon: Some(LineIcon::Plus),
        primary: true,
        ..ToolbarControl::from((translate("common-add"), move |_| {
            let () = PageNavigation::from("vmux://start/").into();
        }))
    });
    rsx! {
        PageBreadcrumbs { state: location,
            onintent: move |intent| {
                let AddressIntent::SessionLocation { value } = intent else { return; };
                if value == SessionLocationBreadcrumb::ARCHIVED { controls.archived.call(()); }
                else if value == SessionLocationBreadcrumb::INBOX { controls.select_stage.call(None); }
                else { controls.select_stage.call(Some(value)); }
                controls.set_query.call(String::new());
            },
        }
        PageToolbar { controls: toolbar }
        DeleteSessionsDialog { delete_confirm_open, selected_deletable }
        CompareSessionsDialog { open: compare_open }
    }
}

#[component]
fn DeleteSessionsDialog(
    mut delete_confirm_open: Signal<bool>,
    selected_deletable: Vec<DeleteTarget>,
) -> Element {
    let mutations = use_context::<SessionMutations>();
    rsx! {
        ConfirmDialog {
            open: delete_confirm_open(),
            title: translate("sessions-delete-selected-title"),
            description: translate("sessions-delete-selected-detail"),
            confirm_label: translate("sessions-delete"),
            on_confirm: move |_| {
                delete_confirm_open.set(false);
                mutations.cleanup_many.call(selected_deletable.clone());
                let _ = send(&ManagerSelectionCleared);
            },
            on_cancel: move |_| delete_confirm_open.set(false),
        }
    }
}

#[component]
fn SessionsManagerContent(
    controls: SessionControls,
    filter_picker: SessionFilterPicker,
    presentation: Rc<ManagerPresentation>,
    delete_confirm_open: Signal<bool>,
    compare_open: Signal<bool>,
) -> Element {
    let location = SessionLocationBreadcrumb::from(presentation.as_ref());
    let view = ManagerView::from(controls);
    rsx! {
        WorkspaceLayout {
            search: rsx! { SessionSearch { controls, filter_picker, presentation: Rc::clone(&presentation) } },
            toolbar: rsx! {
                SessionsManagerActions {
                    controls,
                    location: PageAddress::from(location),
                    presentation: Rc::clone(&presentation),
                    delete_confirm_open,
                    compare_open,
                }
            },
            sidebar: rsx! {
                SessionCategories {
                    groups: presentation.category_groups.clone(),
                    selected: presentation.selected_stage.clone(),
                    archived: presentation.selected_archived,
                    archived_count: presentation.archived_count,
                    onselect: move |stage| {
                        controls.select_stage.call(stage);
                        controls.set_query.call(String::new());
                    },
                    onarchived: move |_| {
                        controls.archived.call(());
                        controls.set_query.call(String::new());
                    },
                }
            },
            div {
                id: "sessions-scroll",
                class: if view == ManagerView::List && !presentation.loading && presentation.visible_sessions {
                    "flex min-h-0 flex-1 flex-col overflow-hidden"
                } else {
                    "flex min-h-0 flex-1 flex-col overflow-auto [scrollbar-gutter:stable]"
                },
            if presentation.loading {
                SessionsSkeleton {}
            } else if presentation.snapshot.sessions.is_empty() || !presentation.visible_sessions {
                EmptyState {
                    icon: Some(LineIcon::MessagesRound),
                    title: translate("sessions-inbox-empty"),
                    description: translate("sessions-inbox-empty-detail"),
                    action: rsx! { StartSessionButton {} },
                    class: "min-h-0 flex-1".to_string(),
                }
            } else {
                SessionGroups {
                    groups: presentation.groups.clone(),
                    repositories: presentation.repositories.clone(),
                    view,
                    scrollable: view == ManagerView::List,
                }
            }
            }
        }
    }
}

struct SessionLocationBreadcrumb {
    label: String,
    value: String,
    options: Vec<AddressOption>,
    icon: vmux_api::BuiltinIcon,
}

impl SessionLocationBreadcrumb {
    const INBOX: &str = "inbox";
    const ARCHIVED: &str = "archived";
}

impl From<SessionLocationBreadcrumb> for PageAddress {
    fn from(location: SessionLocationBreadcrumb) -> Self {
        Self {
            fixed: vec![AddressCrumb {
                entry: AddressOption {
                    label: location.label,
                    intent: Some(AddressIntent::SessionLocation {
                        value: location.value,
                    }),
                    icon: Some(location.icon),
                    ..Default::default()
                },
                options: location.options,
                active: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

impl From<&ManagerPresentation> for SessionLocationBreadcrumb {
    fn from(presentation: &ManagerPresentation) -> Self {
        let option = |label: String, value: &str, icon: vmux_api::BuiltinIcon| AddressOption {
            label,
            intent: Some(AddressIntent::SessionLocation {
                value: value.to_string(),
            }),
            icon: Some(icon),
            ..Default::default()
        };
        let stage_icon = |stage: &StageSummary| {
            if stage.terminal {
                vmux_api::BuiltinIcon::CheckCircle
            } else if stage.id == "stale" {
                vmux_api::BuiltinIcon::Clock
            } else {
                vmux_api::BuiltinIcon::Activity
            }
        };
        let mut options = vec![option(
            translate("sessions-inbox"),
            Self::INBOX,
            vmux_api::BuiltinIcon::MessagesRound,
        )];
        for group in &presentation.category_groups {
            if group.sessions.is_empty() {
                continue;
            }
            options.push(option(
                translate_humanized(&group.stage.name),
                &group.stage.id,
                stage_icon(&group.stage),
            ));
        }
        if presentation.archived_count > 0 {
            options.push(option(
                translate("common-archived"),
                Self::ARCHIVED,
                vmux_api::BuiltinIcon::Archive,
            ));
        }
        if presentation.selected_archived {
            return Self {
                label: translate("common-archived"),
                value: Self::ARCHIVED.to_string(),
                options,
                icon: vmux_api::BuiltinIcon::Archive,
            };
        }
        if let Some(selected) = presentation.selected_stage.as_deref()
            && let Some(group) = presentation
                .category_groups
                .iter()
                .find(|group| group.stage.id == selected)
        {
            return Self {
                label: translate_humanized(&group.stage.name),
                value: selected.to_string(),
                options,
                icon: stage_icon(&group.stage),
            };
        }
        Self {
            label: translate("sessions-inbox"),
            value: Self::INBOX.to_string(),
            options,
            icon: vmux_api::BuiltinIcon::MessagesRound,
        }
    }
}

#[component]
fn StartSessionButton() -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "vmux-primary-action mt-2 inline-flex h-8 items-center gap-1.5 rounded-md px-3 text-[11px] font-medium",
            onclick: move |event| {
                let () = PageNavigation::from(("vmux://start/onboarding/agent", &event)).into();
            },
            LineIconView { icon: LineIcon::Plus, class: "size-3.5".to_string() }
            span { {translate("sessions-start")} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "app")]
    use crate::host::manager_fixture::ManagerFixture as HostManagerFixture;
    #[cfg(feature = "app")]
    use bevy_ecs::prelude::{Entity, With};
    #[cfg(feature = "app")]
    use dioxus::core::{AttributeValue, ElementId, Mutation};
    #[cfg(feature = "app")]
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedHtmlEventConverter, SerializedKeyboardData,
        SerializedMouseData,
    };
    #[cfg(feature = "app")]
    use rkyv::rancor;
    #[cfg(feature = "app")]
    use std::cell::RefCell;
    #[cfg(feature = "app")]
    use vmux_api::BinEvent;
    #[cfg(feature = "app")]
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    #[cfg(feature = "app")]
    struct ManagerHost {
        fixture: RefCell<HostManagerFixture>,
        listeners: RefCell<Vec<BytesListener>>,
        archived: RefCell<Vec<String>>,
    }

    #[cfg(feature = "app")]
    impl ManagerHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let listen_host = Rc::clone(self);
            HostBinding::from(PageHost {
                send: Box::new(move |id, bytes| {
                    if id == crate::event::SessionsArchive::id() {
                        let request =
                            rkyv::from_bytes::<crate::event::SessionsArchive, rancor::Error>(bytes)
                                .unwrap();
                        *send_host.archived.borrow_mut() = request.ids.clone();
                        let mut fixture = send_host.fixture.borrow_mut();
                        fixture.input(request);
                        fixture.update();
                    }
                    Ok(())
                }),
                listen: Box::new(move |id, listener| {
                    if id == ManagerUiState::id() {
                        listen_host.listeners.borrow_mut().push(listener);
                    }
                    Ok(())
                }),
                ..PageHost::default()
            })
        }
        fn new() -> Self {
            Self {
                fixture: RefCell::new(HostManagerFixture::new()),
                listeners: RefCell::new(Vec::new()),
                archived: RefCell::new(Vec::new()),
            }
        }

        fn load(&self) {
            let mut fixture = self.fixture.borrow_mut();
            if fixture
                .app
                .world_mut()
                .query_filtered::<Entity, With<crate::Session>>()
                .iter(fixture.app.world())
                .next()
                .is_none()
            {
                for index in 0..90 {
                    fixture.session(
                        &format!("session-{index}"),
                        &format!("Task {index}"),
                        vmux_ecs::UnixMillis::now().0 - 4 * 24 * 60 * 60 * 1000,
                    );
                }
            }
            let state = fixture.update();
            drop(fixture);
            let frame = vmux_api::UiStateFrame::<ManagerUiState, ManagerUiState>::Snapshot(state);
            let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
            for listener in self.listeners.borrow_mut().iter_mut() {
                listener(&bytes);
            }
        }
    }

    #[cfg(feature = "app")]
    struct ManagerFixture {
        dom: VirtualDom,
        host: Rc<ManagerHost>,
        collapse: ElementId,
        context: ElementId,
    }

    #[cfg(feature = "app")]
    #[component]
    fn ManagerPage() -> Element {
        use_ui_state::<SessionCatalogUiState>();
        rsx! { SessionsManager {} }
    }

    #[cfg(feature = "app")]
    impl ManagerFixture {
        fn loaded() -> Self {
            dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
            let host = Rc::new(ManagerHost::new());
            let mut dom = VirtualDom::new(ManagerPage);
            dom.provide_root_context(host.binding());
            dom.rebuild_in_place();
            dom.render_immediate_to_vec();
            assert!(dioxus_ssr::render(&dom).contains("aria-busy"));
            host.load();
            let mounted = dom.render_immediate_to_vec();
            dom.render_immediate_to_vec();
            let collapse_label = translate("common-collapse");
            let collapse = mounted
                .edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name: "aria-label",
                        value: AttributeValue::Text(value),
                        id,
                        ..
                    } if value == &collapse_label => Some(*id),
                    _ => None,
                })
                .expect("the loaded group header must be collapsible");
            let section_label = translate_humanized("Stale");
            let context = mounted
                .edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name: "aria-label",
                        value: AttributeValue::Text(value),
                        id,
                        ..
                    } if value == &section_label && mounted.edits.iter().any(|edit| {
                        matches!(edit, Mutation::NewEventListener { name, id: listener } if name == "contextmenu" && listener == id)
                    }) => Some(*id),
                    _ => None,
                })
                .expect("the group header must have a context menu");
            Self {
                dom,
                host,
                collapse,
                context,
            }
        }
    }

    #[cfg(feature = "app")]
    #[test]
    fn closing_a_loaded_group_during_refresh_does_not_reintroduce_loading_placeholders() {
        let mut fixture = ManagerFixture::loaded();
        assert!(!dioxus_ssr::render(&fixture.dom).contains("aria-busy"));
        fixture.dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            fixture.collapse,
        );
        fixture.dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&fixture.dom);
        assert!(!html.contains("aria-busy"));
        assert!(html.contains(&translate("common-expand")));
    }

    #[cfg(feature = "app")]
    #[test]
    fn a_group_header_context_menu_archives_the_entire_group_beyond_the_visible_page() {
        let mut fixture = ManagerFixture::loaded();
        fixture.dom.runtime().handle_event(
            "contextmenu",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            fixture.context,
        );
        let opened = fixture.dom.render_immediate_to_vec();
        let archive_label = translate("sessions-archive-all");
        let archive = opened
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-label",
                    value: AttributeValue::Text(value),
                    id,
                    ..
                } if value == &archive_label => Some(*id),
                _ => None,
            })
            .expect("right clicking the section must offer bulk archive");
        let keyboard = SerializedKeyboardData::new(
            Key::Enter,
            Code::Enter,
            Location::Standard,
            false,
            Modifiers::empty(),
            false,
        );
        fixture.dom.runtime().handle_event(
            "keydown",
            Event::new(EventData::Keyboard(keyboard).into_any(), true),
            archive,
        );
        let archived = fixture.host.archived.borrow();
        assert_eq!(archived.len(), 90);
        for index in 0..90 {
            assert!(archived.contains(&format!("session-{index}")));
        }
        drop(archived);
        fixture.dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&fixture.dom);
        assert!(!html.contains("aria-busy"));
        assert!(!html.contains("Task 0"));
        assert!(html.contains(&translate("sessions-inbox-empty")));
    }

    #[test]
    fn session_identity_preserves_both_ends() {
        let id = SessionIdentity("01a0fc43-68f9-7121-a388-59e1891fdc41");

        assert_eq!(String::from(id), "01a0fc…dc41");
    }

    #[test]
    fn stale_requires_three_days_without_active_work() {
        let now = 10 * SessionSummaryProjection::STALE_AFTER as i64 * 1_000;
        let stages = vec![StageSummary {
            id: "active".into(),
            terminal: false,
            ..Default::default()
        }];
        let mut session = SessionSummary {
            stage: "active".into(),
            runtime: "idle".into(),
            last_activated_at: now - (SessionSummaryProjection::STALE_AFTER as i64 * 1_000),
            ..Default::default()
        };

        assert!(SessionSummaryProjection::from((&session, stages.as_slice(), now)).stale);
        session.last_activated_at += 1_000;
        assert!(!SessionSummaryProjection::from((&session, stages.as_slice(), now)).stale);
        session.last_activated_at -= 1_000;
        session.runtime = "streaming".into();
        assert!(!SessionSummaryProjection::from((&session, stages.as_slice(), now)).stale);
        session.runtime = "idle".into();
        let terminal = vec![StageSummary {
            id: "active".into(),
            terminal: true,
            ..Default::default()
        }];
        assert!(!SessionSummaryProjection::from((&session, terminal.as_slice(), now)).stale);
    }
}
