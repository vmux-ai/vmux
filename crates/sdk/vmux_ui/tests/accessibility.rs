#![cfg(feature = "dioxus")]

use dioxus::core::{ElementId, Event, Mutation, VirtualDom};
use dioxus::prelude::*;
use dioxus_html::{
    Code, EventData, Location, Modifiers, SerializedHtmlEventConverter, SerializedKeyboardData,
    SerializedMouseData,
};
use vmux_ui::components::error_boundary::ErrorBoundary as VmuxErrorBoundary;
use vmux_ui::components::focus_trap::FocusTrap;
use vmux_ui::components::roving_tabindex::{
    RovingIndexQuery, RovingIndexResult, RovingKey, RovingOrientation, RovingTabindex,
};
use vmux_ui::i18n::{AvailableLocales, CurrentLocale, Locale, LocalizedText};

#[component]
fn HealthyChild() -> Element {
    rsx! {
        div { "data-healthy-child": "", "Healthy view content" }
    }
}

#[component]
fn NormalErrorBoundaryFixture() -> Element {
    rsx! {
        VmuxErrorBoundary {
            HealthyChild {}
        }
    }
}

#[component]
fn FailingChild(should_fail: ReadSignal<bool>) -> Element {
    if should_fail() {
        let _ = "not-a-number".parse::<usize>()?;
    }
    rsx! {
        div { "data-recovered-child": "", "Recovered view content" }
    }
}

#[component]
fn LocalizedErrorBoundaryFixture() -> Element {
    let mut should_fail = use_signal(|| true);
    rsx! {
        VmuxErrorBoundary {
            FailingChild { should_fail }
        }
        button {
            "data-heal-trigger": "{should_fail}",
            onclick: move |_| should_fail.set(false),
            "Heal"
        }
    }
}

#[component]
fn CustomTitleErrorBoundaryFixture() -> Element {
    let should_fail = use_signal(|| true);
    rsx! {
        VmuxErrorBoundary {
            title: Some("Custom crash heading".to_string()),
            FailingChild { should_fail }
        }
    }
}

#[component]
fn CustomFallbackErrorBoundaryFixture() -> Element {
    let should_fail = use_signal(|| true);
    rsx! {
        VmuxErrorBoundary {
            fallback: Some(rsx! {
                div { "data-custom-fallback": "", "Custom fallback UI" }
            }),
            FailingChild { should_fail }
        }
    }
}

#[component]
fn ActiveFocusTrapFixture() -> Element {
    let mut escapes = use_signal(|| 0usize);
    rsx! {
        FocusTrap {
            active: true,
            label: Some("Settings modal".to_string()),
            on_escape: move |()| escapes.set(escapes() + 1),
            button { "Inside modal" }
        }
        div { "escapes={escapes}" }
    }
}

#[component]
fn InactiveFocusTrapFixture() -> Element {
    let mut escapes = use_signal(|| 0usize);
    rsx! {
        FocusTrap {
            active: false,
            label: Some("Inactive modal".to_string()),
            on_escape: move |()| escapes.set(escapes() + 1),
            button { "Inactive child" }
        }
        div { "escapes={escapes}" }
    }
}

#[component]
fn HorizontalRovingFixture() -> Element {
    let mut active = use_signal(|| 0usize);
    rsx! {
        RovingTabindex {
            orientation: RovingOrientation::Horizontal,
            item_count: 3,
            active_index: active(),
            on_select: move |next| active.set(next),
            role: Some("tablist".to_string()),
            label: Some("Workspace tabs".to_string()),
            span { "active={active}" }
        }
    }
}

#[component]
fn VerticalRovingFixture() -> Element {
    let mut active = use_signal(|| 1usize);
    rsx! {
        RovingTabindex {
            orientation: RovingOrientation::Vertical,
            item_count: 4,
            active_index: active(),
            on_select: move |next| active.set(next),
            role: Some("menu".to_string()),
            label: Some("Actions".to_string()),
            span { "active={active}" }
        }
    }
}

#[component]
fn BothRovingFixture() -> Element {
    let mut active = use_signal(|| 0usize);
    rsx! {
        RovingTabindex {
            orientation: RovingOrientation::Both,
            item_count: 4,
            active_index: active(),
            on_select: move |next| active.set(next),
            role: Some("grid".to_string()),
            label: Some("Grid items".to_string()),
            span { "active={active}" }
        }
    }
}

#[test]
fn error_boundary_passes_through_healthy_children() {
    let mut dom = VirtualDom::new(NormalErrorBoundaryFixture);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("data-healthy-child"), "{html}");
    assert!(html.contains("Healthy view content"), "{html}");
    assert!(!html.contains("data-vmux-error-boundary"), "{html}");
    assert!(!html.contains("role=\"alert\""), "{html}");
}

#[test]
fn error_boundary_renders_localized_fallback_and_recovers_on_retry() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let previous = Locale::from(CurrentLocale);
    let _ = CurrentLocale::from(&Locale::from("en-US"));

    let mut dom = VirtualDom::new(LocalizedErrorBoundaryFixture);
    let initial = dom.rebuild_to_vec();
    let rendered = dom.render_immediate_to_vec();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("data-vmux-error-boundary"), "{html}");
    assert!(html.contains("role=\"alert\""), "{html}");
    assert!(html.contains("Something went wrong"), "{html}");
    assert!(
        html.contains("An unexpected error prevented this view from rendering."),
        "{html}"
    );
    assert!(html.contains("Try again"), "{html}");
    assert!(html.contains("invalid digit"), "{html}");
    assert!(!html.contains("Recovered view content"), "{html}");

    let find_in = |edits: &[Mutation], attr_name: &str| {
        edits.iter().find_map(|edit| match edit {
            Mutation::SetAttribute { name, id, .. } if *name == attr_name => Some(*id),
            _ => None,
        })
    };
    let heal_btn = find_in(&initial.edits, "data-heal-trigger")
        .or_else(|| find_in(&rendered.edits, "data-heal-trigger"))
        .expect("heal trigger button");
    let retry_btn = find_in(&rendered.edits, "data-vmux-error-retry")
        .or_else(|| find_in(&initial.edits, "data-vmux-error-retry"))
        .expect("retry button");
    let click = || {
        Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        )
    };
    dom.runtime().handle_event("click", click(), heal_btn);
    dom.render_immediate_to_vec();
    dom.runtime().handle_event("click", click(), retry_btn);
    dom.render_immediate_to_vec();

    let recovered = dioxus_ssr::render(&dom);
    assert!(recovered.contains("data-recovered-child"), "{recovered}");
    assert!(recovered.contains("Recovered view content"), "{recovered}");
    assert!(
        !recovered.contains("data-vmux-error-boundary"),
        "{recovered}"
    );

    let _ = CurrentLocale::from(&previous);
}

#[test]
fn error_boundary_supports_custom_title_and_custom_fallback() {
    let mut titled_dom = VirtualDom::new(CustomTitleErrorBoundaryFixture);
    titled_dom.rebuild_in_place();
    titled_dom.render_immediate_to_vec();
    let titled_html = dioxus_ssr::render(&titled_dom);
    assert!(
        titled_html.contains("Custom crash heading"),
        "{titled_html}"
    );
    assert!(
        titled_html.contains("data-vmux-error-boundary"),
        "{titled_html}"
    );

    let mut fallback_dom = VirtualDom::new(CustomFallbackErrorBoundaryFixture);
    fallback_dom.rebuild_in_place();
    fallback_dom.render_immediate_to_vec();
    let fallback_html = dioxus_ssr::render(&fallback_dom);
    assert!(
        fallback_html.contains("data-custom-fallback"),
        "{fallback_html}"
    );
    assert!(
        fallback_html.contains("Custom fallback UI"),
        "{fallback_html}"
    );
    assert!(
        !fallback_html.contains("data-vmux-error-boundary"),
        "{fallback_html}"
    );
}

#[test]
fn error_boundary_fluent_keys_localize_across_all_fifteen_bundled_locales() {
    let locales: Vec<Locale> = AvailableLocales.into_iter().collect();
    assert_eq!(locales.len(), 15, "expected 15 bundled locales");
    for locale in locales {
        for key in [
            "ui-error-boundary-title",
            "ui-error-boundary-description",
            "ui-error-boundary-retry",
        ] {
            let value = String::from(LocalizedText(&locale, key));
            assert!(
                !value.trim().is_empty() && value != key,
                "missing translation for {key} in {locale}: {value:?}"
            );
        }
    }
}

#[test]
fn focus_trap_renders_active_aria_sentinels_and_handles_escape() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let mut dom = VirtualDom::new(ActiveFocusTrapFixture);
    let rendered = dom.rebuild_to_vec();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("role=\"dialog\""), "{html}");
    assert!(html.contains("aria-modal=\"true\""), "{html}");
    assert!(html.contains("aria-label=\"Settings modal\""), "{html}");
    assert!(html.contains("tabindex=\"-1\""), "{html}");
    assert!(html.contains("data-focus-trap=\"active\""), "{html}");
    assert!(
        html.contains("data-focus-trap-sentinel=\"start\""),
        "{html}"
    );
    assert!(html.contains("data-focus-trap-sentinel=\"end\""), "{html}");
    assert!(html.contains("Inside modal"), "{html}");

    let keydown_id = rendered
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::NewEventListener { name, id } if *name == "keydown" => Some(*id),
            _ => None,
        })
        .expect("focus trap keydown listener");
    let esc = EventData::Keyboard(SerializedKeyboardData::new(
        Key::Escape,
        Code::Escape,
        Location::Standard,
        false,
        Modifiers::empty(),
        false,
    ));
    dom.runtime()
        .handle_event("keydown", Event::new(esc.into_any(), true), keydown_id);
    dom.render_immediate_to_vec();
    let updated = dioxus_ssr::render(&dom);
    assert!(updated.contains("escapes=1"), "{updated}");
}

#[test]
fn focus_trap_inactive_omits_sentinels_modal_flag_and_ignores_escape() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let mut dom = VirtualDom::new(InactiveFocusTrapFixture);
    let rendered = dom.rebuild_to_vec();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("role=\"dialog\""), "{html}");
    assert!(!html.contains("aria-modal=\"true\""), "{html}");
    assert!(html.contains("tabindex=\"-1\""), "{html}");
    assert!(html.contains("data-focus-trap=\"inactive\""), "{html}");
    assert!(!html.contains("data-focus-trap-sentinel"), "{html}");
    assert!(html.contains("Inactive child"), "{html}");

    let keydown_id = rendered
        .edits
        .iter()
        .find_map(|edit| match edit {
            Mutation::NewEventListener { name, id } if *name == "keydown" => Some(*id),
            _ => None,
        })
        .expect("focus trap keydown listener");
    let esc = EventData::Keyboard(SerializedKeyboardData::new(
        Key::Escape,
        Code::Escape,
        Location::Standard,
        false,
        Modifiers::empty(),
        false,
    ));
    dom.runtime()
        .handle_event("keydown", Event::new(esc.into_any(), true), keydown_id);
    dom.render_immediate_to_vec();
    let updated = dioxus_ssr::render(&dom);
    assert!(updated.contains("escapes=0"), "{updated}");
}

#[test]
fn roving_index_query_conversion_satisfies_table_invariants() {
    let cases = [
        (RovingOrientation::Horizontal, RovingKey::Next, 0, 0, None),
        (RovingOrientation::Horizontal, RovingKey::Prev, 0, 0, None),
        (RovingOrientation::Vertical, RovingKey::First, 0, 0, None),
        (RovingOrientation::Both, RovingKey::Last, 0, 0, None),
        (
            RovingOrientation::Horizontal,
            RovingKey::Next,
            1,
            0,
            Some(0),
        ),
        (
            RovingOrientation::Horizontal,
            RovingKey::Prev,
            1,
            0,
            Some(0),
        ),
        (RovingOrientation::Vertical, RovingKey::First, 1, 0, Some(0)),
        (RovingOrientation::Both, RovingKey::Last, 1, 0, Some(0)),
        (
            RovingOrientation::Horizontal,
            RovingKey::Next,
            4,
            0,
            Some(1),
        ),
        (
            RovingOrientation::Horizontal,
            RovingKey::Next,
            4,
            3,
            Some(0),
        ),
        (
            RovingOrientation::Horizontal,
            RovingKey::Prev,
            4,
            0,
            Some(3),
        ),
        (
            RovingOrientation::Horizontal,
            RovingKey::Prev,
            4,
            2,
            Some(1),
        ),
        (RovingOrientation::Vertical, RovingKey::First, 4, 3, Some(0)),
        (RovingOrientation::Vertical, RovingKey::Last, 4, 0, Some(3)),
        (RovingOrientation::Vertical, RovingKey::Next, 3, 2, Some(0)),
        (RovingOrientation::Vertical, RovingKey::Prev, 3, 0, Some(2)),
        (RovingOrientation::Both, RovingKey::Next, 5, 4, Some(0)),
        (RovingOrientation::Both, RovingKey::Prev, 5, 0, Some(4)),
        (RovingOrientation::Both, RovingKey::Next, 3, 99, Some(0)),
        (RovingOrientation::Both, RovingKey::Prev, 3, 99, Some(1)),
    ];
    for (orientation, key, count, active, expected) in cases {
        let result = RovingIndexResult::from(RovingIndexQuery {
            orientation,
            key,
            count,
            active,
        });
        assert_eq!(
            result,
            RovingIndexResult(expected),
            "orientation={orientation:?} key={key:?} count={count} active={active}"
        );
    }
}

#[test]
fn roving_tabindex_renders_aria_attributes_and_handles_orientation_keys() {
    dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
    let send_key = |dom: &mut VirtualDom, id: ElementId, key: Key, code: Code| {
        let data = EventData::Keyboard(SerializedKeyboardData::new(
            key,
            code,
            Location::Standard,
            false,
            Modifiers::empty(),
            false,
        ));
        dom.runtime()
            .handle_event("keydown", Event::new(data.into_any(), true), id);
        dom.render_immediate_to_vec();
    };
    let find_keydown = |edits: &[Mutation]| {
        edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "keydown" => Some(*id),
                _ => None,
            })
            .expect("roving keydown listener")
    };

    let mut horiz = VirtualDom::new(HorizontalRovingFixture);
    let horiz_edits = horiz.rebuild_to_vec();
    let horiz_html = dioxus_ssr::render(&horiz);
    assert!(horiz_html.contains("role=\"tablist\""), "{horiz_html}");
    assert!(
        horiz_html.contains("aria-label=\"Workspace tabs\""),
        "{horiz_html}"
    );
    assert!(
        horiz_html.contains("aria-orientation=\"horizontal\""),
        "{horiz_html}"
    );
    assert!(
        horiz_html.contains("data-roving-orientation=\"horizontal\""),
        "{horiz_html}"
    );
    let horiz_key = find_keydown(&horiz_edits.edits);
    send_key(&mut horiz, horiz_key, Key::ArrowDown, Code::ArrowDown);
    assert!(dioxus_ssr::render(&horiz).contains("active=0"));
    send_key(&mut horiz, horiz_key, Key::ArrowLeft, Code::ArrowLeft);
    assert!(dioxus_ssr::render(&horiz).contains("active=2"));
    send_key(&mut horiz, horiz_key, Key::ArrowRight, Code::ArrowRight);
    assert!(dioxus_ssr::render(&horiz).contains("active=0"));
    send_key(&mut horiz, horiz_key, Key::End, Code::End);
    assert!(dioxus_ssr::render(&horiz).contains("active=2"));
    send_key(&mut horiz, horiz_key, Key::Home, Code::Home);
    assert!(dioxus_ssr::render(&horiz).contains("active=0"));

    let mut vert = VirtualDom::new(VerticalRovingFixture);
    let vert_edits = vert.rebuild_to_vec();
    let vert_html = dioxus_ssr::render(&vert);
    assert!(vert_html.contains("role=\"menu\""), "{vert_html}");
    assert!(
        vert_html.contains("aria-orientation=\"vertical\""),
        "{vert_html}"
    );
    let vert_key = find_keydown(&vert_edits.edits);
    send_key(&mut vert, vert_key, Key::ArrowRight, Code::ArrowRight);
    assert!(dioxus_ssr::render(&vert).contains("active=1"));
    send_key(&mut vert, vert_key, Key::ArrowUp, Code::ArrowUp);
    assert!(dioxus_ssr::render(&vert).contains("active=0"));
    send_key(&mut vert, vert_key, Key::ArrowUp, Code::ArrowUp);
    assert!(dioxus_ssr::render(&vert).contains("active=3"));
    send_key(&mut vert, vert_key, Key::ArrowDown, Code::ArrowDown);
    assert!(dioxus_ssr::render(&vert).contains("active=0"));

    let mut both = VirtualDom::new(BothRovingFixture);
    let both_edits = both.rebuild_to_vec();
    let both_html = dioxus_ssr::render(&both);
    assert!(both_html.contains("role=\"grid\""), "{both_html}");
    assert!(
        both_html.contains("data-roving-orientation=\"both\""),
        "{both_html}"
    );
    let both_key = find_keydown(&both_edits.edits);
    send_key(&mut both, both_key, Key::ArrowRight, Code::ArrowRight);
    assert!(dioxus_ssr::render(&both).contains("active=1"));
    send_key(&mut both, both_key, Key::ArrowDown, Code::ArrowDown);
    assert!(dioxus_ssr::render(&both).contains("active=2"));
    send_key(&mut both, both_key, Key::ArrowLeft, Code::ArrowLeft);
    assert!(dioxus_ssr::render(&both).contains("active=1"));
    send_key(&mut both, both_key, Key::ArrowUp, Code::ArrowUp);
    assert!(dioxus_ssr::render(&both).contains("active=0"));
}

#[cfg(feature = "tui")]
mod tui_accessibility {
    use bevy_app::App;
    use bevy_ecs::prelude::With;
    use dioxus::prelude::*;
    use vmux_ecs::UiSurface;
    use vmux_ui::components::error_boundary::ErrorBoundary as VmuxErrorBoundary;
    use vmux_ui::components::focus_trap::FocusTrap;
    use vmux_ui::components::roving_tabindex::{RovingOrientation, RovingTabindex};
    use vmux_ui::primitives::{Column, Text};
    use vmux_ui::tui::{
        CellGrid, Palette, TuiKeyCode, TuiKeyEvent, TuiPage, TuiPageMount, TuiPlugin, TuiSession,
        TuiTerminalInput,
    };

    #[component]
    fn TuiFailingPane() -> Element {
        let _ = "bad".parse::<usize>()?;
        rsx! { Text { text: "unreachable".to_string() } }
    }

    #[component]
    fn TuiErrorBoundaryPage() -> Element {
        rsx! {
            VmuxErrorBoundary {
                title: Some("TUI Crash Card".to_string()),
                TuiFailingPane {}
            }
        }
    }

    #[component]
    fn TuiFocusAndRovingPage() -> Element {
        let mut active = use_signal(|| 0usize);
        let mut open = use_signal(|| true);
        rsx! {
            Column {
                Text { text: format!("open={} active={}", open(), active()) }
                if open() {
                    FocusTrap {
                        active: true,
                        label: Some("TUI Modal".to_string()),
                        on_escape: move |()| open.set(false),
                        Text { text: "Trapped Modal".to_string() }
                    }
                } else {
                    RovingTabindex {
                        orientation: RovingOrientation::Horizontal,
                        item_count: 3,
                        active_index: active(),
                        on_select: move |next| active.set(next),
                        Text { text: "Roving Row".to_string() }
                    }
                }
            }
        }
    }

    fn render_tui_text(app: &mut App) -> String {
        let world = app.world_mut();
        let grid = world
            .query_filtered::<&CellGrid, With<TuiSession>>()
            .single(world)
            .expect("tui session grid");
        String::from(grid)
    }

    #[test]
    fn error_boundary_renders_fallback_card_in_tui() {
        let mut app = App::new();
        app.add_plugins(TuiPlugin::headless(80, 24).with_palette(Palette::default()));
        app.world_mut().spawn((
            UiSurface::new("vmux://a11y-eb/", "ErrorBoundary", &[]),
            (
                TuiPage::default(),
                TuiPageMount(TuiErrorBoundaryPage as fn() -> _),
            ),
        ));
        app.update();
        app.update();
        let rendered = render_tui_text(&mut app);
        assert!(rendered.contains("TUI Crash Card"), "tui:\n{rendered}");
    }

    #[test]
    fn focus_trap_and_roving_tabindex_work_in_tui() {
        let mut app = App::new();
        app.add_plugins(TuiPlugin::headless(80, 24).with_palette(Palette::default()));
        app.world_mut().spawn((
            UiSurface::new("vmux://a11y-ft/", "FocusTrap", &[]),
            (
                TuiPage::default(),
                TuiPageMount(TuiFocusAndRovingPage as fn() -> _),
            ),
        ));
        app.update();
        app.update();
        let initial = render_tui_text(&mut app);
        assert!(initial.contains("Trapped Modal"), "tui:\n{initial}");
        assert!(initial.contains("open=true"), "tui:\n{initial}");

        app.world_mut()
            .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Esc)));
        app.update();
        app.update();
        let after_esc = render_tui_text(&mut app);
        assert!(after_esc.contains("open=false"), "tui:\n{after_esc}");
        assert!(after_esc.contains("Roving Row"), "tui:\n{after_esc}");
    }
}
