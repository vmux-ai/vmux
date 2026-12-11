#![allow(non_snake_case)]

use dioxus::prelude::*;
use std::rc::Rc;
use vmux_api::bookmark::{BookmarkPinUrlRequest, BookmarkToggleRequest, BookmarkUnpinRequest};
use vmux_ui::components::icon::Icon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::extension::ExtensionBar;
use super::remote::RemoteControl;
use super::stack::StackIcon;
use super::state::LayoutUi;
use super::tab_drag::TabDrag;
use super::window_drag::WindowDragRegion;
use crate::event::{
    HeaderBackRequest, HeaderForwardRequest, HeaderPrivacyMaskToggleRequest, HeaderReloadRequest,
    HeaderStopRequest, LayoutOverlayEvent, LayoutOverlayKind, StackNavigationState, TabStripState,
};
use controls::{HeaderAddressBar, NavButton, TeamFacepile};
use tab::{NewTabButton, Tab};

mod controls;
mod tab;

#[component]
pub(crate) fn HeaderView() -> Element {
    let layout = LayoutUi::current();
    let order = layout.use_selector(|ui| {
        ui.tab_strip
            .as_ref()
            .map(|strip| strip.order.clone())
            .unwrap_or_default()
    });
    let previous_order = use_hook(|| Rc::new(std::cell::Cell::new(None::<Vec<String>>)));
    let current_order = order();
    if previous_order
        .replace(Some(current_order.clone()))
        .is_some_and(|previous| previous != current_order)
    {
        vmux_ui::animation::Movement::transition("layout-tab-strip");
    }
    let geometry: Memo<Option<crate::event::LayoutGeometry>> = layout.use_selector(|ui| ui.layout);
    let Some(state) = geometry() else {
        return rsx! {};
    };
    if !state.header_visible() {
        return rsx! {};
    }
    let peeking = state.header_peek && !state.header_open;
    let (top, left, right, height, pad_left) = if peeking {
        (
            0.0,
            0.0,
            0.0,
            crate::event::HEADER_HEIGHT_PX,
            crate::event::TRAFFIC_LIGHTS_PAD_PX,
        )
    } else {
        (
            state.header_top(),
            state.header_left(),
            state.header_right(),
            state.header_height,
            state.tab_row_pad_left(),
        )
    };
    let header_vars = format!(
        "--vmux-header-top:{top}px;--vmux-header-left:{left}px;--vmux-header-right:{right}px;--vmux-header-height:{height}px;--vmux-tab-row-pad-left:{pad_left}px;",
    );
    let container_class = if peeking {
        "pointer-events-auto fixed top-[var(--vmux-header-top)] left-[var(--vmux-header-left)] right-[var(--vmux-header-right)] z-30 h-[var(--vmux-header-height)] overflow-hidden bg-background/95 shadow-lg backdrop-blur-md"
    } else {
        "pointer-events-auto fixed top-[var(--vmux-header-top)] left-[var(--vmux-header-left)] right-[var(--vmux-header-right)] h-[var(--vmux-header-height)] overflow-hidden"
    };
    rsx! {
        div {
            class: "{container_class}",
            style: "{header_vars}",
            div { class: "h-[76px]", HeaderContent {} }
        }
    }
}

#[component]
fn HeaderContent() -> Element {
    let layout = LayoutUi::current();
    let header = layout.use_selector(|ui| {
        (
            ui.stacks.clone(),
            ui.tab_strip.clone(),
            ui.header.clone(),
            ui.extensions.clone(),
            ui.remote.clone(),
            ui.active_session.clone(),
        )
    });
    let url_bar_hidden = layout.use_selector(|ui| {
        ui.layout
            .is_some_and(|geometry| geometry.url_bar_hidden && !geometry.header_peek)
    })();
    let (stacks_state, tab_strip, header, extensions, remote, active_session) = header();
    let active_loading = layout.use_selector(|state| {
        state
            .side_sheet
            .as_ref()
            .and_then(|sheet| sheet.active_page.as_ref())
            .filter(|page| page.is_loading)
            .map(|page| LoadingKey {
                stack: page.id,
                url: page.url.clone(),
                revision: state.reload_revision,
            })
    });
    let loading = LoadingFeedback::use_state(active_loading)();
    let stacks_state = stacks_state.unwrap_or_default();
    let projected_active = stacks_state
        .stacks
        .iter()
        .find(|row| row.is_active)
        .cloned();
    let tab_strip = tab_strip.unwrap_or_default();
    let crate::event::HeaderState {
        address: page_address,
        active: retained_active,
        metadata: retained_metadata,
        bookmarked: is_bookmarked,
        pinned_uuid,
        user,
        agents: _,
        profiles,
        workflows,
        active_workflow,
        privacy_masked,
    } = header;
    let active_row = projected_active.or(retained_active);
    let active_metadata = active_row
        .as_ref()
        .map(|row| vmux_ecs::PageMetadata {
            title: row.title.clone(),
            url: row.url.clone(),
            icon: row.icon.clone(),
            bg_color: row.bg_color.clone(),
        })
        .or(retained_metadata);
    let extensions = extensions.extensions;
    let stacks_error = layout.error();
    let tabs_error = stacks_error.clone();
    let tab_order = layout.use_selector(|ui| ui.tab_strip.clone().unwrap_or_default().order);
    let tab_active = layout.use_selector(|ui| {
        ui.tab_strip.as_ref().and_then(|strip| {
            strip
                .tabs
                .iter()
                .find(|row| row.tab.is_active)
                .map(|row| row.tab.id.clone())
        })
    });
    let tab_drag = TabDrag::use_state(tab_order, tab_active);
    let StackNavigationState {
        stacks: _,
        can_go_back,
        can_go_forward,
        is_zoomed: _,
    } = stacks_state;
    let TabStripState {
        tabs,
        order: _,
        drag_region_revision: tab_drag_region_revision,
    } = tab_strip;
    let tab_metrics_style = TabDrag::metrics_style();
    let active_bg_color = active_row.as_ref().and_then(|r| r.bg_color.clone());
    let active_url = active_row
        .as_ref()
        .map(|r| r.url.clone())
        .unwrap_or_default();
    let show_bookmark = !active_url.is_empty();
    let is_pinned = pinned_uuid.is_some();
    let mask_active = privacy_masked;

    let url_row_style = "";
    let url_row_class = "flex min-w-0 flex-1 shrink-0 items-center gap-1 rounded-t-[var(--radius)] border-b border-border/50 bg-shell-surface px-2 text-foreground";

    rsx! {
        div {
            class: "flex h-full min-h-0 min-w-0 flex-col text-foreground",
            ..tab_drag.listeners(),
            div {
                class: "flex min-w-0 shrink-0 items-center gap-1 pr-2",
                WindowDragRegion {
                    id: "leading",
                    revision: tab_drag_region_revision.clone(),
                    class: "h-9 shrink-0 self-stretch",
                    style: "margin-left:min(56px,var(--vmux-tab-row-pad-left));width:max(0px,calc(var(--vmux-tab-row-pad-left) - 56px));",
                }
                if let Some(err) = tabs_error {
                    span { class: "text-ui text-destructive", "{err}" }
                } else {
                    div {
                        id: "layout-tab-strip",
                        class: "flex min-w-0 flex-1 items-center gap-[var(--tab-gap)] overflow-x-auto overflow-y-hidden pl-2",
                        style: "{tab_metrics_style}",
                        for (tab_index, tab) in tabs.iter().enumerate() {
                            Tab {
                                key: "{tab.tab.id}",
                                row: tab.clone(),
                                index: tab_index,
                                drag: tab_drag,
                                loading: tab.tab.is_active && loading,
                                }
                        }
                        NewTabButton {}
                        WindowDragRegion {
                            id: "trailing",
                            revision: tab_drag_region_revision.clone(),
                            class: "h-9 min-w-0 flex-1 self-stretch",
                            style: "",
                        }
                    }
                }
                CompactStacks {}
            }
            div {
                class: "{url_row_class}",
                style: "{url_row_style}",
                "inert": url_bar_hidden.then_some(""),
                aria_hidden: url_bar_hidden,
                if let Some(err) = stacks_error {
                    span { class: "text-ui text-destructive", "{err}" }
                } else {
                    NavButton { label: translate("layout-back"), disabled: !can_go_back, onclick: move |_| { let _ = send(&HeaderBackRequest); },
                        Icon { class: "h-4 w-4",
                            path { d: "M19 12H5" }
                            path { d: "M12 19l-7-7 7-7" }
                        }
                    }
                    NavButton { label: translate("layout-forward"), disabled: !can_go_forward, onclick: move |_| { let _ = send(&HeaderForwardRequest); },
                        Icon { class: "h-4 w-4",
                            path { d: "M5 12h14" }
                            path { d: "M12 5l7 7-7 7" }
                        }
                    }
                    NavButton { label: if loading { translate("common-cancel") } else { translate("layout-reload") }, disabled: active_row.as_ref().is_none_or(|t| t.url.is_empty()), onclick: move |_| {
                        if loading { let _ = send(&HeaderStopRequest); } else { let _ = send(&HeaderReloadRequest); }
                    },
                        if loading {
                            vmux_ui::icon::LineIconView { icon: vmux_ui::icon::LineIcon::X, class: "size-4" }
                        } else {
                            Icon { class: "h-4 w-4",
                                path { d: "M21 12a9 9 0 11-3-6.7L21 8" }
                                path { d: "M21 3v5h-5" }
                            }
                        }
                    }
                    HeaderAddressBar {
                        page_address,
                        active_row: active_row.clone(),
                        bg_color: active_bg_color.clone(),
                    }
                    if active_url.starts_with("http://") || active_url.starts_with("https://") {
                        button {
                            r#type: "button",
                            aria_pressed: mask_active,
                            title: translate("browser-privacy-mask-hint"),
                            class: if mask_active {
                                "inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-full border border-border bg-foreground/[0.08] px-2 text-[10px] font-medium text-foreground transition-colors hover:bg-foreground/[0.12]"
                            } else {
                                "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-glass-hover hover:text-foreground"
                            },
                            onclick: move |_| {
                                let _ = send(&HeaderPrivacyMaskToggleRequest);
                            },
                            vmux_ui::icon::LineIconView {
                                icon: if mask_active {
                                    vmux_ui::icon::LineIcon::ShieldCheck
                                } else {
                                    vmux_ui::icon::LineIcon::Shield
                                },
                                class: "size-3.5 shrink-0".to_string(),
                            }
                            if mask_active {
                                span { class: "hidden sm:inline", {translate("browser-privacy-readonly")} }
                            }
                        }
                    }
                    if show_bookmark {
                        button {
                            r#type: "button",
                            aria_label: if is_bookmarked { translate("layout-remove-bookmark") } else { translate("layout-bookmark-page") },
                            title: if is_bookmarked { format!("{} (\u{2318}D)", translate("layout-remove-bookmark")) } else { format!("{} (\u{2318}D)", translate("layout-bookmark-page")) },
                            class: if is_bookmarked {
                                "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-foreground transition-colors hover:bg-glass-hover"
                            } else {
                                "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-glass-hover hover:text-foreground"
                            },
                            onclick: move |_| {
                                let _ = send(&BookmarkToggleRequest);
                            },
                            Icon { class: "h-4 w-4",
                                path {
                                    d: "M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z",
                                    fill: if is_bookmarked { "currentColor" } else { "none" },
                                }
                            }
                        }
                        button {
                            r#type: "button",
                            aria_label: if is_pinned { translate("layout-unpin-page") } else { translate("layout-pin-page") },
                            title: if is_pinned { translate("layout-unpin-page") } else { translate("layout-pin-page") },
                            class: if is_pinned {
                                "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-foreground transition-colors hover:bg-glass-hover"
                            } else {
                                "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-glass-hover hover:text-foreground"
                            },
                            onclick: move |_| {
                                if let Some(uuid) = pinned_uuid.clone() {
                                    let _ = send(&BookmarkUnpinRequest { uuid });
                                } else if let Some(metadata) = active_metadata.clone() {
                                    let _ = send(&BookmarkPinUrlRequest { metadata });
                                }
                            },
                            Icon { class: "h-4 w-4",
                                path { d: "M12 17v5" }
                                path { d: "M5 17h14" }
                                path { d: "M6 3h12" }
                                path {
                                    d: "M8 3v5a6 6 0 0 1-2 4v1h12v-1a6 6 0 0 1-2-4V3",
                                    fill: if is_pinned { "currentColor" } else { "none" },
                                }
                            }
                        }
                    }
                    vmux_annotation::AnnotationTray {
                        active_url: active_url.clone(),
                        active_title: active_row
                            .as_ref()
                            .map(|row| row.title.clone())
                            .unwrap_or_default(),
                        page_kind: if active_url.starts_with("git://")
                            || active_url.starts_with("vmux://git")
                        {
                            "git".to_string()
                        } else if active_url.starts_with("file://") {
                            "file".to_string()
                        } else if active_url.starts_with("http://") || active_url.starts_with("https://") {
                            "browser".to_string()
                        } else {
                            "page".to_string()
                        },
                        dismiss_revision: LayoutUi::current()
                            .use_selector(|ui| ui.overlay_dismiss_revision)(),
                        on_overlay_active: move |active| {
                            let _ = send(&LayoutOverlayEvent {
                                id: "annotation-tray".to_string(),
                                active,
                                kind: LayoutOverlayKind::Popover,
                            });
                        },
                    }
                    super::workflow::AgentWorkflowMenu {
                        workflows,
                        active_workflow,
                        active_session,
                        active_url: active_url.clone(),
                    }
                    TeamFacepile { user, profiles }
                    ExtensionBar { extensions }
                    if matches!(env!("VMUX_BUILD_PROFILE"), "dev" | "local") && remote.available { RemoteControl { remote } }
                }
            }
        }
    }
}

#[component]
fn CompactStacks() -> Element {
    let layout = LayoutUi::current();
    let state = layout.use_selector(|ui| {
        (
            ui.layout,
            ui.side_sheet
                .as_ref()
                .and_then(|sheet| sheet.active_pane.clone()),
        )
    })();
    let recent_zen = use_hook(|| Rc::new(std::cell::Cell::new(false)));
    let (geometry, pane) = state;
    let mut progress = 0.0;
    let mut zen = false;
    if let Some(geometry) = geometry {
        zen = geometry.zen;
        if zen {
            recent_zen.set(true);
        } else if geometry.side_sheet_width >= geometry.side_sheet_content_width {
            recent_zen.set(false);
        }
        if recent_zen.get() {
            progress = (1.0
                - geometry.side_sheet_width / geometry.side_sheet_content_width.max(1.0))
            .clamp(0.0, 1.0);
        }
    }
    let hidden = !zen || progress <= 0.0;
    let style = format!("max-width:{}%;opacity:{};", progress * 40.0, progress);
    rsx! {
        div { class: "flex min-w-0 items-center gap-1 overflow-x-auto", style,
            "inert": hidden.then_some(""),
            aria_hidden: hidden,
            if let Some(pane) = pane {
            for stack in pane.stacks {
                button {
                    key: "compact-stack-{stack.id}",
                    r#type: "button",
                    title: stack.title.clone(),
                    aria_label: stack.title.clone(),
                    aria_pressed: stack.is_active,
                    class: if stack.is_active { "flex h-7 shrink-0 items-center gap-1 rounded-md bg-shell-surface px-2 text-xs" } else { "flex h-7 shrink-0 items-center gap-1 rounded-md px-2 text-xs text-muted-foreground hover:bg-shell-surface/60" },
                    onclick: move |_| { let _ = send(&crate::event::SideSheetStackActivateRequest { pane_id: pane.id, stack_id: stack.id }); },
                    StackIcon { icon: stack.icon.clone(), url: stack.url.clone(), title: stack.title.clone() }
                    span { class: "max-w-24 truncate", "{stack.title}" }
                }
            }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct LoadingKey {
    stack: u64,
    url: String,
    revision: u64,
}

struct LoadingFeedback;

impl LoadingFeedback {
    fn use_state(active: Memo<Option<LoadingKey>>) -> Memo<bool> {
        let feedback = use_resource(move || {
            let key = active();
            async move {
                if key.is_some() {
                    vmux_ui::platform::Platform::sleep(150).await;
                }
                key
            }
        });
        use_memo(move || {
            active().is_some()
                && feedback.state()() == UseResourceState::Ready
                && *feedback.read() == Some(active())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, future::Future, rc::Rc};

    #[derive(Clone, Default, PartialEq)]
    struct FeedbackProbe(Rc<RefCell<Option<(Signal<u64>, Memo<bool>)>>>);

    #[component]
    fn ReloadFeedback(probe: FeedbackProbe) -> Element {
        let revision = use_signal(|| 1);
        let active = use_memo(move || {
            Some(LoadingKey {
                stack: 7,
                url: "vmux://start/".to_string(),
                revision: revision(),
            })
        });
        let feedback = LoadingFeedback::use_state(active);
        *probe.0.borrow_mut() = Some((revision, feedback));
        rsx! { span { "data-loading": feedback().to_string() } }
    }

    struct FeedbackHarness {
        dom: VirtualDom,
        probe: FeedbackProbe,
    }

    impl FeedbackHarness {
        fn start() -> Self {
            let probe = FeedbackProbe::default();
            let mut dom = VirtualDom::new_with_props(
                ReloadFeedback,
                ReloadFeedbackProps {
                    probe: probe.clone(),
                },
            );
            dom.rebuild_to_vec();
            let mut harness = Self { dom, probe };
            harness.settle();
            harness
        }

        fn settle(&mut self) {
            for _ in 0..8 {
                let mut context = std::task::Context::from_waker(std::task::Waker::noop());
                let _ = std::pin::pin!(self.dom.wait_for_work()).poll(&mut context);
                self.dom.render_immediate_to_vec();
            }
        }

        fn reload(&mut self) {
            let (mut revision, _) = self.probe.0.borrow().unwrap();
            self.dom.runtime().in_scope(ScopeId::ROOT, || {
                let next = *revision.peek() + 1;
                revision.set(next);
            });
            self.settle();
        }

        fn visible(&self) -> bool {
            let (_, feedback) = self.probe.0.borrow().unwrap();
            *feedback.peek()
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn another_reload_of_the_same_page_does_not_reuse_the_previous_indicator() {
        let mut harness = FeedbackHarness::start();
        assert!(!harness.visible());
        tokio::time::sleep(std::time::Duration::from_millis(170)).await;
        harness.settle();
        assert!(harness.visible());
        harness.reload();
        assert!(!harness.visible());
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        harness.settle();
        assert!(!harness.visible());
        tokio::time::sleep(std::time::Duration::from_millis(140)).await;
        harness.settle();
        assert!(harness.visible());
    }
}
