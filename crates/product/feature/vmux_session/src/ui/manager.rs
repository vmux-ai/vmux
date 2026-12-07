use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_session::StageSummary;
#[cfg(test)]
use vmux_session::{SessionSummary, SessionSummaryProjection};
use vmux_ui::components::alert_dialog::{
    AlertDialogAction, AlertDialogActions, AlertDialogCancel, AlertDialogContent,
    AlertDialogDescription, AlertDialogRoot, AlertDialogTitle,
};
use vmux_ui::components::manager::{ManagerEmpty, ManagerPage, ManagerView, WorkspaceLayout};
use vmux_ui::components::page_address::{PageBreadcrumbs, PageToolbar, ToolbarControl};
use vmux_ui::hooks::{use_theme, use_ui_state};
use vmux_ui::i18n::{translate, translate_humanized};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::navigation::PageNavigation;

use crate::event::SessionRepositories;
use crate::state::ManagerUiState;
#[cfg(test)]
use crate::state::SessionCatalogUiState;

use filters::{SessionCategories, SessionSearch, SessionsSkeleton};
use groups::SessionGroups;
pub(super) use meta::SessionMetaPanel;

use super::manager_controller::*;
use super::manager_model::*;

mod actions;
mod filters;
mod groups;
mod meta;
mod plan;

#[component]
pub fn SessionsManager() -> Element {
    use_theme();
    let ui = use_ui_state::<ManagerUiState>();
    let controls = SessionControls(ui.state);
    let filter_picker = SessionFilterPicker::use_state();
    let optimistic_archived = use_signal(HashMap::<String, bool>::new);
    let optimistic_leaving = use_signal(HashSet::<String>::new);
    let presentation = ui.use_selector(|state| state.clone());
    let mut state = presentation();
    let stage_catalog = use_memo(move || presentation.read().snapshot.stages.clone());
    let mutations = SessionMutations::new(ui.state, optimistic_archived, optimistic_leaving);
    use_effect(move || {
        mutations.reconcile(&presentation.read());
    });
    mutations.apply_optimistic(&mut state);
    let selection = SessionSelection(ui.state);
    use_context_provider(|| mutations);
    use_context_provider(|| selection);
    use_context_provider(|| stage_catalog);
    let presentation = Rc::new(state);
    rsx! {
        ManagerPage {
            SessionsManagerContent { controls, filter_picker, presentation }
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
    let mutations = SessionMutations::collection();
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
) -> Element {
    let mut delete_confirm_open = use_signal(|| false);
    let selection = use_context::<SessionSelection>();
    let selected_ids = selection.ids();
    let selected_sessions = presentation
        .snapshot
        .sessions
        .iter()
        .filter(|session| {
            selected_ids.contains(&session.id) && presentation.visible_ids.contains(&session.id)
        })
        .cloned()
        .collect::<Vec<_>>();
    let selected_count = selected_sessions.len();
    let selected_archived = selected_count > 0
        && selected_sessions
            .iter()
            .all(|session| session.archived_at > 0);
    let selected_targets = selected_sessions
        .iter()
        .map(ArchiveTarget::from_session)
        .collect::<Vec<_>>();
    let selected_deletable = selected_sessions
        .iter()
        .map(DeleteTarget::from_session)
        .collect::<Vec<_>>();
    let mutations = use_context::<SessionMutations>();
    let deleted_provider_count = mutations.deleted_provider_count();
    let delete_confirm = use_memo(move || Some(delete_confirm_open()));
    let mut toolbar = Vec::new();
    if deleted_provider_count > 0 {
        toolbar.push(
            ToolbarControl::button(translate("sessions-restore-deleted"), move |_| {
                mutations.restore_deleted()
            })
            .icon(LineIcon::RotateCcw),
        );
    }
    if selected_count > 0 {
        toolbar.push(ToolbarControl::badge(selected_count.to_string()));
        toolbar.push(
            ToolbarControl::button(
                translate(if selected_archived {
                    "common-restore"
                } else {
                    "common-archive"
                }),
                move |_| {
                    if selected_archived {
                        mutations.restore(selected_targets.clone());
                    } else {
                        mutations.archive(selected_targets.clone());
                    }
                    selection.clear();
                },
            )
            .icon(if selected_archived {
                LineIcon::RotateCcw
            } else {
                LineIcon::Archive
            }),
        );
        if !selected_deletable.is_empty() {
            toolbar.push(
                ToolbarControl::button(translate("sessions-delete"), move |_| {
                    delete_confirm_open.set(true)
                })
                .icon(LineIcon::Trash),
            );
        }
        toolbar.push(
            ToolbarControl::button(translate("common-cancel"), move |_| selection.clear())
                .icon(LineIcon::X),
        );
    }
    for (index, filter) in presentation.filters.iter().enumerate() {
        let filter = filter.presentation(&presentation.snapshot.stages);
        toolbar.push(
            ToolbarControl::button(filter.label.clone(), move |_| controls.remove_filter(index))
                .icon(LineIcon::X)
                .text(),
        );
    }
    toolbar.extend(ToolbarControl::board(
        controls.view(),
        translate("sessions-view-list"),
        translate("sessions-view-board"),
        move |view| controls.set_view(view),
    ));
    toolbar.push(
        ToolbarControl::button(translate("common-add"), move |_| StartPage::open())
            .icon(LineIcon::Plus)
            .primary(),
    );
    rsx! {
        PageBreadcrumbs { state: location,
            onintent: move |intent| {
                let AddressIntent::SessionLocation { value } = intent else { return; };
                if value == SessionLocationBreadcrumb::ARCHIVED { controls.archived(); }
                else if value == SessionLocationBreadcrumb::INBOX { controls.select_stage(None); }
                else { controls.select_stage(Some(value)); }
                controls.set_query(String::new());
            },
        }
        PageToolbar { controls: toolbar }
        AlertDialogRoot {
            open: Into::<ReadSignal<Option<bool>>>::into(delete_confirm),
            on_open_change: Callback::new(move |next| delete_confirm_open.set(next)),
            default_open: false,
            attributes: vec![],
            AlertDialogContent { attributes: vec![],
                AlertDialogTitle { attributes: vec![], {translate("sessions-delete-selected-title")} }
                AlertDialogDescription { attributes: vec![],
                    {translate("sessions-delete-selected-detail")}
                }
                AlertDialogActions { attributes: vec![],
                    AlertDialogCancel {
                        attributes: vec![],
                        on_click: Some(EventHandler::new(move |event: MouseEvent| {
                            event.stop_propagation();
                            delete_confirm_open.set(false);
                        })),
                        {translate("common-cancel")}
                    }
                    AlertDialogAction {
                        attributes: vec![],
                        on_click: Some(EventHandler::new(move |event: MouseEvent| {
                            event.stop_propagation();
                            delete_confirm_open.set(false);
                            mutations.cleanup_many(selected_deletable.clone());
                            selection.clear();
                        })),
                        {translate("sessions-delete")}
                    }
                }
            }
        }
    }
}

#[component]
fn SessionsManagerContent(
    controls: SessionControls,
    filter_picker: SessionFilterPicker,
    presentation: Rc<ManagerPresentation>,
) -> Element {
    let location = SessionLocationBreadcrumb::new(&presentation);
    rsx! {
        WorkspaceLayout {
            search: rsx! { SessionSearch { controls, filter_picker, presentation: Rc::clone(&presentation) } },
            toolbar: rsx! {
                SessionsManagerActions { controls, location: location.address(), presentation: Rc::clone(&presentation) }
            },
            sidebar: rsx! {
                SessionCategories {
                    groups: presentation.category_groups.clone(),
                    selected: presentation.selected_stage.clone(),
                    archived: presentation.selected_archived,
                    archived_count: presentation.archived_count,
                    onselect: move |stage| {
                        controls.select_stage(stage);
                        controls.set_query(String::new());
                    },
                    onarchived: move |_| {
                        controls.archived();
                        controls.set_query(String::new());
                    },
                }
            },
            div { id: "sessions-scroll", class: "flex min-h-0 flex-1 flex-col overflow-auto [scrollbar-gutter:stable]",
            if presentation.loading {
                SessionsSkeleton {}
            } else if presentation.snapshot.sessions.is_empty() {
                ManagerEmpty {
                    title: translate("sessions-empty"),
                    detail: translate("sessions-empty-detail"),
                    actions: rsx! { StartSessionButton {} },
                }
            } else if !presentation.visible_sessions {
                ManagerEmpty {
                    title: translate("sessions-inbox-empty"),
                    detail: translate("sessions-inbox-empty-detail"),
                    actions: rsx! { StartSessionButton {} },
                }
            } else {
                SessionGroups {
                    groups: presentation.groups.clone(),
                    repositories: presentation.repositories.clone(),
                    view: controls.view(),
                    scrollable: false,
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

    fn address(&self) -> PageAddress {
        PageAddress {
            fixed: vec![AddressCrumb {
                entry: Self::option(self.label.clone(), &self.value, self.icon),
                options: self.options.clone(),
                active: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn new(presentation: &ManagerPresentation) -> Self {
        let mut options = vec![Self::option(
            translate("sessions-inbox"),
            Self::INBOX,
            vmux_api::BuiltinIcon::MessagesRound,
        )];
        for group in &presentation.category_groups {
            if group.sessions.is_empty() {
                continue;
            }
            options.push(Self::option(
                translate_humanized(&group.stage.name),
                &group.stage.id,
                Self::stage_icon(&group.stage),
            ));
        }
        if presentation.archived_count > 0 {
            options.push(Self::option(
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
                icon: Self::stage_icon(&group.stage),
            };
        }
        Self {
            label: translate("sessions-inbox"),
            value: Self::INBOX.to_string(),
            options,
            icon: vmux_api::BuiltinIcon::MessagesRound,
        }
    }

    fn option(label: String, value: &str, icon: vmux_api::BuiltinIcon) -> AddressOption {
        AddressOption {
            label,
            intent: Some(AddressIntent::SessionLocation {
                value: value.to_string(),
            }),
            icon: Some(icon),
            ..Default::default()
        }
    }

    fn stage_icon(stage: &StageSummary) -> vmux_api::BuiltinIcon {
        if stage.terminal {
            return vmux_api::BuiltinIcon::CheckCircle;
        }
        if stage.id == "stale" {
            return vmux_api::BuiltinIcon::Clock;
        }
        vmux_api::BuiltinIcon::Activity
    }
}

struct StartPage;

impl StartPage {
    fn open() {
        PageNavigation::replace("vmux://start/");
    }
}

#[component]
fn StartSessionButton() -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "vmux-primary-action mt-2 inline-flex h-8 items-center gap-1.5 rounded-md px-3 text-[11px] font-medium",
            onclick: move |_| StartPage::open(),
            LineIconView { icon: LineIcon::Plus, class: "size-3.5".to_string() }
            span { {translate("sessions-start")} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, ElementId, Mutation};
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedHtmlEventConverter, SerializedKeyboardData,
        SerializedMouseData,
    };
    use std::cell::RefCell;
    use vmux_api::BinEvent;
    use vmux_ui::hooks::EventListenerError;
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    struct ManagerHost {
        fixture: RefCell<crate::host::manager_fixture::ManagerFixture>,
        listeners: RefCell<Vec<BytesListener>>,
        archived: RefCell<Vec<String>>,
    }

    impl PageHost for ManagerHost {
        fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
            if id == crate::event::SessionsArchive::id() {
                let request =
                    rkyv::from_bytes::<crate::event::SessionsArchive, rkyv::rancor::Error>(bytes)
                        .unwrap();
                *self.archived.borrow_mut() = request.ids.clone();
                let mut fixture = self.fixture.borrow_mut();
                fixture.input(request);
                fixture.update();
            }
            Ok(())
        }

        fn listen(&self, id: &str, listener: BytesListener) -> Result<(), EventListenerError> {
            if id == ManagerUiState::id() {
                self.listeners.borrow_mut().push(listener);
            }
            Ok(())
        }
    }

    impl ManagerHost {
        fn new() -> Self {
            Self {
                fixture: RefCell::new(crate::host::manager_fixture::ManagerFixture::new()),
                listeners: RefCell::new(Vec::new()),
                archived: RefCell::new(Vec::new()),
            }
        }

        fn load(&self) {
            let mut fixture = self.fixture.borrow_mut();
            if fixture.app.world_mut().query_filtered::<bevy_ecs::prelude::Entity, bevy_ecs::prelude::With<crate::Session>>().iter(fixture.app.world()).next().is_none() {
                for index in 0..90 { fixture.session(&format!("session-{index}"), &format!("Task {index}"), vmux_ecs::UnixMillis::now().0-4*24*60*60*1000); }
            }
            let state = fixture.update();
            drop(fixture);
            let frame = vmux_api::UiStateFrame::<ManagerUiState, ManagerUiState>::Snapshot(state);
            let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
            for listener in self.listeners.borrow_mut().iter_mut() {
                listener(&bytes);
            }
        }
    }

    struct ManagerFixture {
        dom: VirtualDom,
        host: Rc<ManagerHost>,
        collapse: ElementId,
        context: ElementId,
    }

    #[component]
    fn ManagerPage() -> Element {
        vmux_ui::hooks::use_ui_state::<SessionCatalogUiState>();
        rsx! { SessionsManager {} }
    }

    impl ManagerFixture {
        fn loaded() -> Self {
            dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
            let host = Rc::new(ManagerHost::new());
            let mut dom = VirtualDom::new(ManagerPage);
            dom.provide_root_context(HostBinding(host.clone()));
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
        let id = SessionIdentity::new("01a0fc43-68f9-7121-a388-59e1891fdc41");

        assert_eq!(id.compact(), "01a0fc…dc41");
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

        assert!(SessionSummaryProjection::new(&session, &stages, now).stale);
        session.last_activated_at += 1_000;
        assert!(!SessionSummaryProjection::new(&session, &stages, now).stale);
        session.last_activated_at -= 1_000;
        session.runtime = "streaming".into();
        assert!(!SessionSummaryProjection::new(&session, &stages, now).stale);
        session.runtime = "idle".into();
        let terminal = vec![StageSummary {
            id: "active".into(),
            terminal: true,
            ..Default::default()
        }];
        assert!(!SessionSummaryProjection::new(&session, &terminal, now).stale);
    }
}
