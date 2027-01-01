use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize};
use vmux_ui::components::manager::WorkspaceLayout;
use vmux_ui::components::motion::ContentTransition;
use vmux_ui::components::page::PageShell;
use vmux_ui::components::progress::LoadingIcon;
use vmux_ui::hooks::use_theme;
use vmux_ui::i18n::translate;

use crate::Snapshot;

pub use self::callbacks::{Callbacks, Routes};
pub use self::explorer::{HttpExplorerView, SqlExplorerView};
pub use self::navigation::{Level, Location, LocationUrl};

use self::controls::{Controls, Intent};
use self::details::{Details, Empty, ErrorText, Overview};
use self::dialogs::{DeleteDialog, Preferences};
use self::header::Header;
use self::sidebar::ContainerSheet;

mod callbacks;
mod controls;
mod details;
mod dialogs;
mod explorer;
mod header;
mod navigation;
mod sidebar;

#[component]
pub fn Page(
    state: ReadSignal<Snapshot>,
    route_url: ReadSignal<Option<String>>,
    log_filter: ReadSignal<String>,
    routes: Routes,
    callbacks: Callbacks,
) -> Element {
    use_theme();
    let mut controls = Controls {
        state,
        pending: use_signal(|| None),
        error: use_signal(String::new),
        callbacks,
    };
    use_context_provider(|| controls);
    use_effect(move || {
        let snapshot = (controls.state)();
        let done = controls.pending.peek().as_ref().is_some_and(|pending| {
            if snapshot.control_revision == pending.revision {
                return false;
            }
            if !snapshot.control_error.is_empty() || !snapshot.inventory_error.is_empty() {
                return true;
            }
            match &pending.intent {
                Intent::Start => snapshot.ready,
                Intent::Stop => !snapshot.running,
                Intent::Containers { .. } => {
                    !bool::from(&snapshot)
                        || (snapshot.inventory_ready
                            && snapshot.inventory_error.is_empty()
                            && snapshot.inventory_revision == snapshot.engine_revision)
                }
            }
        });
        if done {
            controls.pending.set(None);
        }
    });
    let mut selected = use_signal(String::new);
    let mut settings_open = use_signal(|| false);
    let mut deleting = use_signal(Vec::<String>::new);
    let mut panel = use_signal(|| "info".to_string());
    let mut inspected = use_signal(|| None::<(String, bool)>);
    let mut observed_route = use_signal(String::new);
    let mut requested_level = use_signal(|| None::<Level>);
    use_effect(move || {
        let Some(current) = route_url() else {
            return;
        };
        if *observed_route.peek() == current {
            return;
        }
        let Ok(location) = Location::try_from((current.as_str(), routes)) else {
            return;
        };
        observed_route.set(current);
        requested_level.set(None);
        selected.set(location.selection);
        panel.set(location.panel);
    });
    let onselect = EventHandler::new(move |id: String| {
        requested_level.set(Some(Level::Containers));
        selected.set(id.clone());
        let location = Location::from((id, panel(), state().containers.as_slice()));
        callbacks
            .on_navigate
            .call(LocationUrl::from((&location, routes)).0);
    });
    use_effect(move || {
        let snapshot = state();
        let current_selected = selected();
        let explicit = if let Some(project) = current_selected.strip_prefix("project:") {
            if snapshot
                .containers
                .iter()
                .any(|entry| entry.project == project)
            {
                current_selected
            } else {
                String::new()
            }
        } else if snapshot
            .containers
            .iter()
            .any(|entry| entry.id == current_selected)
        {
            current_selected
        } else {
            String::new()
        };
        let level =
            requested_level().unwrap_or_else(|| Level::from((route_url.read().as_deref(), routes)));
        let selection = if explicit.is_empty() && level == Level::Containers {
            snapshot
                .containers
                .iter()
                .find(|entry| entry.state == "running")
                .map(|entry| entry.id.clone())
                .unwrap_or_default()
        } else {
            explicit
        };
        let id = if selection.starts_with("project:") {
            String::new()
        } else {
            selection
        };
        let request = (id, panel() == "logs");
        if inspected.peek().as_ref() == Some(&request) {
            return;
        }
        inspected.set(Some(request.clone()));
        callbacks.on_inspect.call(request);
    });
    let snapshot = Snapshot::from(controls);
    let current_selected = selected();
    let explicit = if let Some(project) = current_selected.strip_prefix("project:") {
        if snapshot
            .containers
            .iter()
            .any(|entry| entry.project == project)
        {
            current_selected
        } else {
            String::new()
        }
    } else if snapshot
        .containers
        .iter()
        .any(|entry| entry.id == current_selected)
    {
        current_selected
    } else {
        String::new()
    };
    let level = if let Some(level) = requested_level() {
        level
    } else if explicit.is_empty() {
        Level::from((route_url.read().as_deref(), routes))
    } else {
        Level::Containers
    };
    let selection = if explicit.is_empty() && level == Level::Containers {
        snapshot
            .containers
            .iter()
            .find(|entry| entry.state == "running")
            .map(|entry| entry.id.clone())
            .unwrap_or_default()
    } else {
        explicit
    };
    let panel_selection = selection.clone();
    rsx! {
        PageShell {
            WorkspaceLayout {
                resizable: true,
                show_sidebar: true,
                sidebar: rsx! {
                    ContainerSheet {
                        selected: selection.clone(), level, onselect,
                        onlevel: move |level: Level| {
                            requested_level.set(Some(level));
                            selected.set(String::new());
                            let url = match level {
                                Level::Vm => routes.vm,
                                Level::Docker => routes.docker,
                                Level::Containers => routes.containers,
                            };
                            callbacks.on_navigate.call(url.into());
                        },
                        onsettings: move |_| settings_open.set(true),
                    }
                },
                toolbar: rsx! {
                    Header {
                        selection: selection.clone(), panel: panel(), level, routes,
                        onpanel: move |value: String| {
                            panel.set(value.clone());
                            selected.set(panel_selection.clone());
                            let location = Location::from((
                                panel_selection.clone(),
                                value,
                                state().containers.as_slice(),
                            ));
                            callbacks
                                .on_navigate
                                .call(LocationUrl::from((&location, routes)).0);
                        },
                        ondelete: move |ids| deleting.set(ids),
                    }
                },
                if !snapshot.error.is_empty() {
                    div { class: "mx-3 mb-2 rounded-md bg-destructive/10 px-3 py-2 text-xs text-destructive",
                        ErrorText { message: snapshot.error.clone() }
                    }
                }
                div { class: "flex min-h-0 flex-1 flex-col overflow-hidden",
                    ContentTransition { class: "flex min-h-0 flex-1 flex-col overflow-hidden",
                        if !bool::from(&snapshot) {
                            Service {}
                        } else if matches!(level, Level::Vm | Level::Docker) {
                            Overview { level }
                        } else if !selection.is_empty() {
                            Details {
                                selection, entries: snapshot.containers.clone(),
                                panel: panel(), log_filter, onselect,
                            }
                        } else {
                            Empty { title: translate("container-no-selection"), description: String::new() }
                        }
                    }
                }
            }
            if settings_open() { Preferences { onclose: move |_| settings_open.set(false) } }
            if !deleting().is_empty() {
                DeleteDialog { ids: deleting(), onclose: move |_| deleting.set(Vec::new()) }
            }
        }
    }
}

#[component]
fn Service() -> Element {
    let controls = use_context::<Controls>();
    let snapshot = Snapshot::from(controls);
    let pending = snapshot.starting
        || snapshot.stopping
        || snapshot.phase == "created"
        || snapshot.phase == "stopping"
        || (snapshot.running && !bool::from(&snapshot));
    rsx! {
        div { class: "flex min-h-0 flex-1 items-center justify-center", aria_busy: pending,
            div { class: "flex flex-col items-center gap-6",
                VmIllustration {}
                if pending {
                    div { class: "flex h-8 items-center gap-2 text-xs text-muted-foreground",
                        LoadingIcon { class: "size-4" }
                        span { {translate(if snapshot.stopping || snapshot.phase == "stopping" { "container-service-stopping" } else if snapshot.phase == "created" && !snapshot.starting { "container-phase-created" } else { "container-docker-starting" })} }
                    }
                } else if !snapshot.supported && !snapshot.data_directory.is_empty() {
                    p { class: "max-w-sm px-4 text-center text-xs text-muted-foreground", {translate("container-unsupported")} }
                } else {
                    Button {
                        size: ButtonSize::Sm, disabled: snapshot.busy || snapshot.data_directory.is_empty(),
                        title: translate("container-start"), aria_label: translate("container-start"),
                        onclick: move |_| {
                            let _ = Controls::from((controls, Intent::Start));
                        },
                        {translate("container-start-vm")}
                    }
                }
            }
        }
    }
}

#[component]
fn VmIllustration() -> Element {
    rsx! {
        svg { class: "h-28 w-40 text-muted-foreground/50", view_box: "0 0 160 112", fill: "none",
            role: "img", "aria-label": translate("container-description"),
            rect { x: "15", y: "8", width: "130", height: "82", rx: "9", fill: "currentColor", fill_opacity: "0.035", stroke: "currentColor", stroke_width: "2" }
            path { d: "M62 90v14m36-14v14m-48 0h60", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round" }
            g { class: "text-primary/80", stroke: "currentColor", stroke_width: "1.7", stroke_linejoin: "round",
                path { d: "m80 24 24 14v28L80 80 56 66V38Z", fill: "currentColor", fill_opacity: "0.07" }
                path { d: "m56 38 24 14 24-14M80 52v28M68 31l24 14" }
            }
        }
    }
}
