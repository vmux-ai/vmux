use crate::cn::cn;
use crate::focus::FocusTrap as DomFocusTrap;
use crate::i18n::{CharacterDirection, CurrentLocale, Locale};
use crate::transport::HostEffect;
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RovingOrientation {
    #[default]
    Horizontal,
    Vertical,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RovingDirection {
    Next,
    Prev,
    First,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RovingTabindex {
    pub orientation: RovingOrientation,
    pub wrap: bool,
    pub rtl: bool,
}

impl Default for RovingTabindex {
    fn default() -> Self {
        Self {
            orientation: RovingOrientation::Horizontal,
            wrap: true,
            rtl: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RovingNext(pub Option<usize>);

impl From<(RovingTabindex, &[bool], Option<usize>, &Key)> for RovingNext {
    fn from(
        (roving, enabled, current, key): (RovingTabindex, &[bool], Option<usize>, &Key),
    ) -> Self {
        if enabled.is_empty() {
            return Self(None);
        }
        let direction = match key {
            Key::Home => RovingDirection::First,
            Key::End => RovingDirection::Last,
            Key::ArrowRight if roving.orientation != RovingOrientation::Vertical => {
                if roving.rtl {
                    RovingDirection::Prev
                } else {
                    RovingDirection::Next
                }
            }
            Key::ArrowLeft if roving.orientation != RovingOrientation::Vertical => {
                if roving.rtl {
                    RovingDirection::Next
                } else {
                    RovingDirection::Prev
                }
            }
            Key::ArrowDown if roving.orientation != RovingOrientation::Horizontal => {
                RovingDirection::Next
            }
            Key::ArrowUp if roving.orientation != RovingOrientation::Horizontal => {
                RovingDirection::Prev
            }
            _ => return Self(None),
        };
        let Some(first) = enabled.iter().position(|is_enabled| *is_enabled) else {
            return Self(None);
        };
        let Some(last) = enabled.iter().rposition(|is_enabled| *is_enabled) else {
            return Self(None);
        };
        let next = match direction {
            RovingDirection::First => Some(first),
            RovingDirection::Last => Some(last),
            RovingDirection::Next => {
                let Some(cur) = current.filter(|idx| *idx < enabled.len()) else {
                    return Self(Some(first));
                };
                for (idx, is_enabled) in enabled.iter().copied().enumerate().skip(cur + 1) {
                    if is_enabled {
                        return Self(Some(idx));
                    }
                }
                if roving.wrap {
                    return Self(Some(first));
                }
                if enabled[cur] { Some(cur) } else { Some(last) }
            }
            RovingDirection::Prev => {
                let Some(cur) = current.filter(|idx| *idx < enabled.len()) else {
                    return Self(Some(last));
                };
                for (idx, is_enabled) in enabled.iter().copied().enumerate().take(cur).rev() {
                    if is_enabled {
                        return Self(Some(idx));
                    }
                }
                if roving.wrap {
                    return Self(Some(last));
                }
                if enabled[cur] { Some(cur) } else { Some(first) }
            }
        };
        Self(next)
    }
}

#[component]
pub fn FocusTrap(
    #[props(default = true)] active: bool,
    #[props(default)] id: String,
    #[props(default)] role: Option<String>,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] aria_modal: Option<bool>,
    #[props(default)] on_escape: Option<EventHandler<()>>,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let scope_id = use_hook(|| current_scope_id().0);
    let trap_id = if id.is_empty() {
        format!("vmux-focus-trap-{scope_id}")
    } else {
        id
    };
    let effect_id = trap_id.clone();
    let drop_id = trap_id.clone();
    use_effect(use_reactive!(|(active, effect_id)| {
        let trap = DomFocusTrap {
            element_id: effect_id,
        };
        let _ = bool::from(HostEffect::from((&trap, active)));
    }));
    use_drop(move || {
        let trap = DomFocusTrap {
            element_id: drop_id,
        };
        let _ = bool::from(HostEffect::from((&trap, false)));
    });

    rsx! {
        div {
            id: "{trap_id}",
            tabindex: "-1",
            role: role.as_deref(),
            aria_label: aria_label.as_deref(),
            aria_modal: aria_modal.map(|value| if value { "true" } else { "false" }),
            "data-vmux-focus-trap": if active { "active" } else { "inactive" },
            class: cn([
                "focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                class.as_str(),
            ]),
            onkeydown: move |event: KeyboardEvent| {
                if active
                    && event.key() == Key::Escape
                    && let Some(handler) = on_escape
                {
                    event.prevent_default();
                    event.stop_propagation();
                    handler.call(());
                }
            },
            {children}
        }
    }
}

#[component]
pub fn RovingGroup(
    item_ids: Vec<String>,
    #[props(default)] disabled_ids: Vec<String>,
    active_id: String,
    on_active_change: EventHandler<String>,
    #[props(default)] orientation: RovingOrientation,
    #[props(default = true)] wrap: bool,
    #[props(default)] focus_prefix: String,
    #[props(default)] role: Option<String>,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let orientation_aria = match orientation {
        RovingOrientation::Horizontal => "horizontal",
        RovingOrientation::Vertical | RovingOrientation::Both => "vertical",
    };
    rsx! {
        div {
            role: role.as_deref(),
            aria_label: aria_label.as_deref(),
            aria_orientation: orientation_aria,
            "data-vmux-roving-group": "",
            "data-orientation": orientation_aria,
            class: cn(["focus:outline-none", class.as_str()]),
            onkeydown: move |event: KeyboardEvent| {
                if item_ids.is_empty() {
                    return;
                }
                let enabled: Vec<bool> = item_ids
                    .iter()
                    .map(|id| !disabled_ids.contains(id))
                    .collect();
                let current = item_ids.iter().position(|id| id == &active_id);
                let is_rtl = CharacterDirection::from(&Locale::from(CurrentLocale))
                    == unic_langid::CharacterDirection::RTL;
                let roving = RovingTabindex {
                    orientation,
                    wrap,
                    rtl: is_rtl,
                };
                let Some(next_idx) = RovingNext::from((roving, enabled.as_slice(), current, &event.key())).0 else {
                    return;
                };
                if let Some(target_id) = item_ids.get(next_idx) {
                    event.prevent_default();
                    on_active_change.call(target_id.clone());
                    if !focus_prefix.is_empty() {
                        let _ = bool::from(HostEffect::Focus {
                            element: format!("{focus_prefix}{target_id}"),
                        });
                    }
                }
            },
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedHtmlEventConverter, SerializedKeyboardData,
    };

    #[test]
    fn roving_tabindex_skips_disabled_wraps_and_respects_rtl() {
        let enabled = [true, false, true, false, true];
        let horiz_wrap = RovingTabindex {
            orientation: RovingOrientation::Horizontal,
            wrap: true,
            rtl: false,
        };
        let horiz_clamp = RovingTabindex {
            orientation: RovingOrientation::Horizontal,
            wrap: false,
            rtl: false,
        };
        let horiz_rtl = RovingTabindex {
            orientation: RovingOrientation::Horizontal,
            wrap: true,
            rtl: true,
        };
        let vert_wrap = RovingTabindex {
            orientation: RovingOrientation::Vertical,
            wrap: true,
            rtl: false,
        };
        let vert_clamp = RovingTabindex {
            orientation: RovingOrientation::Vertical,
            wrap: false,
            rtl: false,
        };
        assert_eq!(
            RovingNext::from((horiz_wrap, enabled.as_slice(), Some(0), &Key::ArrowRight)).0,
            Some(2)
        );
        assert_eq!(
            RovingNext::from((horiz_wrap, enabled.as_slice(), Some(4), &Key::ArrowRight)).0,
            Some(0)
        );
        assert_eq!(
            RovingNext::from((horiz_clamp, enabled.as_slice(), Some(4), &Key::ArrowRight)).0,
            Some(4)
        );
        assert_eq!(
            RovingNext::from((horiz_wrap, enabled.as_slice(), Some(0), &Key::ArrowLeft)).0,
            Some(4)
        );
        assert_eq!(
            RovingNext::from((horiz_rtl, enabled.as_slice(), Some(0), &Key::ArrowLeft)).0,
            Some(2)
        );
        assert_eq!(
            RovingNext::from((vert_wrap, enabled.as_slice(), None, &Key::ArrowDown)).0,
            Some(0)
        );
        assert_eq!(
            RovingNext::from((vert_wrap, enabled.as_slice(), None, &Key::ArrowUp)).0,
            Some(4)
        );
        assert_eq!(
            RovingNext::from((vert_clamp, enabled.as_slice(), Some(2), &Key::Home)).0,
            Some(0)
        );
        assert_eq!(
            RovingNext::from((vert_clamp, enabled.as_slice(), Some(0), &Key::End)).0,
            Some(4)
        );
        assert_eq!(
            RovingNext::from((
                vert_wrap,
                [false, false].as_slice(),
                Some(0),
                &Key::ArrowDown
            ))
            .0,
            None
        );
        assert_eq!(
            RovingNext::from((horiz_wrap, enabled.as_slice(), Some(0), &Key::ArrowDown)).0,
            None
        );
    }

    #[component]
    fn FocusTrapFixture() -> Element {
        let mut escaped = use_signal(|| 0usize);
        rsx! {
            FocusTrap {
                active: true,
                role: Some("dialog".to_string()),
                aria_modal: Some(true),
                on_escape: move |_| escaped.set(escaped() + 1),
                button { "Inside" }
            }
            div { "escaped={escaped}" }
        }
    }

    #[component]
    fn RovingGroupFixture() -> Element {
        let mut active = use_signal(|| "a".to_string());
        rsx! {
            RovingGroup {
                item_ids: vec!["a".into(), "b".into(), "c".into()],
                disabled_ids: vec!["b".into()],
                active_id: active(),
                on_active_change: move |next| active.set(next),
                orientation: RovingOrientation::Horizontal,
                role: Some("toolbar".to_string()),
                span { "active={active}" }
            }
        }
    }

    #[test]
    fn focus_trap_fires_on_escape_and_sets_modal_attributes() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(FocusTrapFixture);
        let rendered = dom.rebuild_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-focus-trap=\"active\""), "{html}");
        assert!(html.contains("role=\"dialog\""), "{html}");
        assert!(html.contains("aria-modal=\"true\""), "{html}");

        let keydown_id = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "keydown" => Some(*id),
                _ => None,
            })
            .expect("keydown listener");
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
        assert!(updated.contains("escaped=1"), "{updated}");
    }

    #[test]
    fn roving_group_advances_over_disabled_items_via_keyboard() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(RovingGroupFixture);
        let rendered = dom.rebuild_to_vec();
        let keydown_id = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "keydown" => Some(*id),
                _ => None,
            })
            .expect("roving keydown listener");
        let right = EventData::Keyboard(SerializedKeyboardData::new(
            Key::ArrowRight,
            Code::ArrowRight,
            Location::Standard,
            false,
            Modifiers::empty(),
            false,
        ));
        dom.runtime()
            .handle_event("keydown", Event::new(right.into_any(), true), keydown_id);
        dom.render_immediate_to_vec();
        let updated = dioxus_ssr::render(&dom);
        assert!(updated.contains("active=c"), "{updated}");
    }
}
