use crate::ui::Callbacks;
use crate::{Snapshot, Story};
use dioxus::prelude::*;
use vmux_ui::components::property_grid::{PropertyEntry, PropertyGrid};
use vmux_ui::components::split_pane::{SplitDirection, SplitPane};
use vmux_ui::components::tabs::{TabSpec, Tabs};
use vmux_ui::components::timeline::{Timeline, TimelineEntry, TimelineTone};
use vmux_ui::format::{ByteSizeFormat, DurationFormat, RelativeTimeFormat};

#[component]
pub(crate) fn LayoutKitPreview(state: Snapshot) -> Element {
    let callbacks = try_use_context::<Callbacks>().unwrap_or_default();
    let revision = state.revision;
    let direction = if state.checked {
        SplitDirection::Vertical
    } else {
        SplitDirection::Horizontal
    };
    let tabs = vec![
        TabSpec {
            id: "one".into(),
            label: "lib.rs".into(),
            closable: false,
            dirty: false,
            badge: None,
        },
        TabSpec {
            id: "two".into(),
            label: "toast.rs".into(),
            closable: true,
            dirty: true,
            badge: Some("ECS".into()),
        },
        TabSpec {
            id: "three".into(),
            label: "tabs.rs".into(),
            closable: true,
            dirty: false,
            badge: None,
        },
    ];
    let properties = vec![
        PropertyEntry {
            key: "size".into(),
            label: "Bundle size".into(),
            value: ByteSizeFormat(4_820_992).to_string(),
            monospace: true,
        },
        PropertyEntry {
            key: "build".into(),
            label: "Build time".into(),
            value: DurationFormat(1_840).to_string(),
            monospace: true,
        },
        PropertyEntry {
            key: "updated".into(),
            label: "Last updated".into(),
            value: RelativeTimeFormat(-180).to_string(),
            monospace: false,
        },
    ];
    let timeline = vec![
        TimelineEntry {
            id: "e1".into(),
            title: "Query cache hydrated".into(),
            detail: Some(DurationFormat(420).to_string()),
            timestamp: RelativeTimeFormat(-5).to_string(),
            tone: TimelineTone::Success,
        },
        TimelineEntry {
            id: "e2".into(),
            title: "Background SWR refresh".into(),
            detail: Some(ByteSizeFormat(12_800).to_string()),
            timestamp: RelativeTimeFormat(-90).to_string(),
            tone: TimelineTone::Primary,
        },
        TimelineEntry {
            id: "e3".into(),
            title: "Retry scheduled".into(),
            detail: Some("Backoff 500ms".into()),
            timestamp: RelativeTimeFormat(-7_200).to_string(),
            tone: TimelineTone::Warning,
        },
    ];

    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::SplitPane => rsx! {
                    div { class: "h-56 overflow-hidden rounded-lg bg-card ring-1 ring-border/70",
                        SplitPane {
                            ratio: 0.4,
                            direction,
                            on_ratio_change: move |next: f32| {
                                callbacks.on_click.call((revision, format!("SplitPane.ratio:{next:.2}")));
                            },
                            on_reset: move |_| {
                                callbacks.on_click.call((revision, "SplitPane.reset".into()));
                            },
                            first: rsx! {
                                div { class: "flex h-full items-center justify-center p-4 text-ui-xs text-muted-foreground", "Primary pane" }
                            },
                            second: rsx! {
                                div { class: "flex h-full items-center justify-center p-4 text-ui-xs text-muted-foreground", "Secondary pane" }
                            },
                        }
                    }
                },
                Story::Tabs => rsx! {
                    Tabs {
                        tabs,
                        active_id: state.choice.clone(),
                        on_activate: move |choice| {
                            callbacks.on_choice.call((revision, choice));
                        },
                        on_close: move |id| {
                            callbacks.on_click.call((revision, format!("Tabs.close:{id}")));
                        },
                    }
                },
                Story::PropertyGrid => rsx! {
                    PropertyGrid {
                        title: "Entity Inspector".to_string(),
                        entries: properties,
                    }
                },
                Story::Timeline => rsx! {
                    Timeline { entries: timeline }
                },
                _ => rsx! {},
            }
        }
    }
}
