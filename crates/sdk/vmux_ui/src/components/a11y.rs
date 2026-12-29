use crate::cn::cn;
use crate::focus::FocusTrap as DomFocusTrap;
use crate::transport::HostBinding;
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RovingOrientation {
    #[default]
    Horizontal,
    Vertical,
    Both,
}

impl RovingOrientation {
    pub const fn aria_value(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
            Self::Both => "vertical",
        }
    }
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

impl RovingTabindex {
    pub const fn new(orientation: RovingOrientation, wrap: bool, rtl: bool) -> Self {
        Self {
            orientation,
            wrap,
            rtl,
        }
    }

    pub fn direction_for_key(self, key: &Key) -> Option<RovingDirection> {
        match key {
            Key::Home => Some(RovingDirection::First),
            Key::End => Some(RovingDirection::Last),
            Key::ArrowRight => match self.orientation {
                RovingOrientation::Horizontal | RovingOrientation::Both => Some(if self.rtl {
                    RovingDirection::Prev
                } else {
                    RovingDirection::Next
                }),
                RovingOrientation::Vertical => None,
            },
            Key::ArrowLeft => match self.orientation {
                RovingOrientation::Horizontal | RovingOrientation::Both => Some(if self.rtl {
                    RovingDirection::Next
                } else {
                    RovingDirection::Prev
                }),
                RovingOrientation::Vertical => None,
            },
            Key::ArrowDown => match self.orientation {
                RovingOrientation::Vertical | RovingOrientation::Both => {
                    Some(RovingDirection::Next)
                }
                RovingOrientation::Horizontal => None,
            },
            Key::ArrowUp => match self.orientation {
                RovingOrientation::Vertical | RovingOrientation::Both => {
                    Some(RovingDirection::Prev)
                }
                RovingOrientation::Horizontal => None,
            },
            _ => None,
        }
    }

    pub fn first_enabled(enabled: &[bool]) -> Option<usize> {
        enabled.iter().position(|is_enabled| *is_enabled)
    }

    pub fn last_enabled(enabled: &[bool]) -> Option<usize> {
        enabled.iter().rposition(|is_enabled| *is_enabled)
    }

    pub fn next_index(self, enabled: &[bool], current: Option<usize>, key: &Key) -> Option<usize> {
        if enabled.is_empty() {
            return None;
        }
        let direction = self.direction_for_key(key)?;
        let first = Self::first_enabled(enabled)?;
        let last = Self::last_enabled(enabled)?;
        match direction {
            RovingDirection::First => Some(first),
            RovingDirection::Last => Some(last),
            RovingDirection::Next => {
                let Some(cur) = current.filter(|idx| *idx < enabled.len()) else {
                    return Some(first);
                };
                for (idx, is_enabled) in enabled.iter().copied().enumerate().skip(cur + 1) {
                    if is_enabled {
                        return Some(idx);
                    }
                }
                if self.wrap {
                    return Some(first);
                }
                if enabled[cur] { Some(cur) } else { Some(last) }
            }
            RovingDirection::Prev => {
                let Some(cur) = current.filter(|idx| *idx < enabled.len()) else {
                    return Some(last);
                };
                for (idx, is_enabled) in enabled.iter().copied().enumerate().take(cur).rev() {
                    if is_enabled {
                        return Some(idx);
                    }
                }
                if self.wrap {
                    return Some(last);
                }
                if enabled[cur] { Some(cur) } else { Some(first) }
            }
        }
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
        let trap = DomFocusTrap::new(effect_id);
        if active {
            trap.activate();
        } else {
            trap.deactivate();
        }
    }));
    use_drop(move || {
        DomFocusTrap::new(drop_id).deactivate();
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
    rsx! {
        div {
            role: role.as_deref(),
            aria_label: aria_label.as_deref(),
            aria_orientation: orientation.aria_value(),
            "data-vmux-roving-group": "",
            "data-orientation": orientation.aria_value(),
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
                let is_rtl = crate::i18n::Locale::current().direction()
                    == unic_langid::CharacterDirection::RTL;
                let roving = RovingTabindex::new(orientation, wrap, is_rtl);
                let Some(next_idx) = roving.next_index(&enabled, current, &event.key()) else {
                    return;
                };
                if let Some(target_id) = item_ids.get(next_idx) {
                    event.prevent_default();
                    on_active_change.call(target_id.clone());
                    if !focus_prefix.is_empty() {
                        HostBinding::focus_element(&format!("{focus_prefix}{target_id}"));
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
        let horiz_wrap = RovingTabindex::new(RovingOrientation::Horizontal, true, false);
        let horiz_clamp = RovingTabindex::new(RovingOrientation::Horizontal, false, false);
        let horiz_rtl = RovingTabindex::new(RovingOrientation::Horizontal, true, true);
        let vert_wrap = RovingTabindex::new(RovingOrientation::Vertical, true, false);
        let vert_clamp = RovingTabindex::new(RovingOrientation::Vertical, false, false);
        assert_eq!(
            horiz_wrap.next_index(&enabled, Some(0), &Key::ArrowRight),
            Some(2)
        );
        assert_eq!(
            horiz_wrap.next_index(&enabled, Some(4), &Key::ArrowRight),
            Some(0)
        );
        assert_eq!(
            horiz_clamp.next_index(&enabled, Some(4), &Key::ArrowRight),
            Some(4)
        );
        assert_eq!(
            horiz_wrap.next_index(&enabled, Some(0), &Key::ArrowLeft),
            Some(4)
        );
        assert_eq!(
            horiz_rtl.next_index(&enabled, Some(0), &Key::ArrowLeft),
            Some(2)
        );
        assert_eq!(
            vert_wrap.next_index(&enabled, None, &Key::ArrowDown),
            Some(0)
        );
        assert_eq!(vert_wrap.next_index(&enabled, None, &Key::ArrowUp), Some(4));
        assert_eq!(
            vert_clamp.next_index(&enabled, Some(2), &Key::Home),
            Some(0)
        );
        assert_eq!(vert_clamp.next_index(&enabled, Some(0), &Key::End), Some(4));
        assert_eq!(
            vert_wrap.next_index(&[false, false], Some(0), &Key::ArrowDown),
            None
        );
        assert_eq!(
            horiz_wrap.next_index(&enabled, Some(0), &Key::ArrowDown),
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
