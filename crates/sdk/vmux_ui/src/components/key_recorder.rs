use crate::cn::cn;
use crate::components::kbd::{Kbd, KeySequence};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::keyboard_types::Modifiers;
use dioxus::prelude::*;
use std::fmt;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RecordedChord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub key: String,
}

impl TryFrom<(&Key, Modifiers)> for RecordedChord {
    type Error = ();

    fn try_from((key, modifiers): (&Key, Modifiers)) -> Result<Self, ()> {
        let normalized = match key {
            Key::Control
            | Key::Shift
            | Key::Alt
            | Key::AltGraph
            | Key::Meta
            | Key::Super
            | Key::CapsLock
            | Key::NumLock
            | Key::ScrollLock
            | Key::Fn
            | Key::FnLock
            | Key::Dead
            | Key::Unidentified => return Err(()),
            Key::Character(raw) => {
                if raw == " " {
                    "Space".to_string()
                } else {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return Err(());
                    }
                    let mut chars = trimmed.chars();
                    match (chars.next(), chars.next()) {
                        (Some(ch), None) if ch.is_ascii_alphabetic() => {
                            ch.to_ascii_uppercase().to_string()
                        }
                        _ => trimmed.to_string(),
                    }
                }
            }
            other => other.to_string(),
        };
        Ok(Self {
            ctrl: modifiers.contains(Modifiers::CONTROL),
            alt: modifiers.contains(Modifiers::ALT),
            shift: modifiers.contains(Modifiers::SHIFT),
            meta: modifiers.contains(Modifiers::META),
            key: normalized,
        })
    }
}

impl fmt::Display for RecordedChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for (active, label) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.meta, "Meta"),
        ] {
            if active {
                if !first {
                    f.write_str("+")?;
                }
                f.write_str(label)?;
                first = false;
            }
        }
        if !self.key.is_empty() {
            if !first {
                f.write_str("+")?;
            }
            f.write_str(&self.key)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRecorderConflict {
    pub command_id: String,
    pub command_label: String,
    pub message: String,
}

#[component]
pub fn KeyRecorder(
    #[props(default)] value: Option<RecordedChord>,
    #[props(default)] conflict: Option<KeyRecorderConflict>,
    #[props(default = true)] mac_symbols: bool,
    #[props(default)] disabled: bool,
    #[props(default)] placeholder: String,
    #[props(default)] recording_hint: String,
    #[props(default)] clear_label: String,
    #[props(default)] aria_label: String,
    on_record: EventHandler<RecordedChord>,
    #[props(default)] on_clear: Option<EventHandler<()>>,
    #[props(default)] on_cancel: Option<EventHandler<()>>,
    #[props(default)] class: String,
) -> Element {
    let mut recording = use_signal(|| false);
    let resolved_placeholder = if placeholder.is_empty() {
        translate("shortcuts-try-hint")
    } else {
        placeholder
    };
    let resolved_hint = if recording_hint.is_empty() {
        translate("shortcuts-waiting")
    } else {
        recording_hint
    };
    let resolved_clear = if clear_label.is_empty() {
        translate("shortcuts-clear")
    } else {
        clear_label
    };
    let resolved_aria = if aria_label.is_empty() {
        translate("shortcuts-try-title")
    } else {
        aria_label
    };
    let is_recording = recording() && !disabled;
    let has_value = value.as_ref().is_some_and(|chord| !chord.key.is_empty());
    let trigger_class = if is_recording {
        "flex h-8 min-w-40 flex-1 cursor-pointer items-center justify-between gap-2 rounded-lg border border-primary bg-control-bg-focus px-2.5 text-ui-xs text-foreground ring-2 ring-ring/35 outline-none"
    } else if conflict.is_some() {
        "flex h-8 min-w-40 flex-1 cursor-pointer items-center justify-between gap-2 rounded-lg border border-warning-border bg-control-bg px-2.5 text-ui-xs text-foreground transition-colors hover:border-warning focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45"
    } else {
        "flex h-8 min-w-40 flex-1 cursor-pointer items-center justify-between gap-2 rounded-lg border border-control-border bg-control-bg px-2.5 text-ui-xs text-foreground transition-colors hover:border-control-border-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45"
    };

    rsx! {
        div {
            "data-vmux-key-recorder": "",
            "data-recording": if is_recording { "true" } else { "false" },
            class: cn(["flex flex-col gap-1.5", class.as_str()]),
            div { class: "flex items-center gap-1.5",
                button {
                    r#type: "button",
                    disabled,
                    aria_label: "{resolved_aria}",
                    aria_pressed: is_recording,
                    "data-vmux-key-recorder-trigger": "",
                    class: trigger_class,
                    onclick: move |_| {
                        if !disabled {
                            recording.set(!is_recording);
                        }
                    },
                    onblur: move |_| {
                        if recording() {
                            recording.set(false);
                            if let Some(handler) = on_cancel {
                                handler.call(());
                            }
                        }
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        if disabled {
                            return;
                        }
                        if !recording() {
                            if matches!(event.key(), Key::Enter) {
                                event.prevent_default();
                                recording.set(true);
                            }
                            return;
                        }
                        event.prevent_default();
                        event.stop_propagation();
                        let key = event.key();
                        let modifiers = event.modifiers();
                        if matches!(key, Key::Escape) && modifiers.is_empty() {
                            recording.set(false);
                            if let Some(handler) = on_cancel {
                                handler.call(());
                            }
                            return;
                        }
                        if matches!(key, Key::Backspace | Key::Delete) && modifiers.is_empty() {
                            recording.set(false);
                            if let Some(handler) = on_clear {
                                handler.call(());
                            }
                            return;
                        }
                        if let Ok(chord) = RecordedChord::try_from((&key, modifiers)) {
                            recording.set(false);
                            on_record.call(chord);
                        }
                    },
                    if is_recording {
                        span { class: "truncate text-primary", "{resolved_hint}" }
                        Kbd { label: "Esc".to_string() }
                    } else if let Some(chord) = value {
                        if chord.key.is_empty() {
                            span { class: "truncate text-muted-foreground", "{resolved_placeholder}" }
                        } else {
                            {
                                let mut caps = Vec::with_capacity(5);
                                if chord.ctrl {
                                    caps.push(if mac_symbols { "⌃" } else { "Ctrl" }.to_string());
                                }
                                if chord.alt {
                                    caps.push(if mac_symbols { "⌥" } else { "Alt" }.to_string());
                                }
                                if chord.shift {
                                    caps.push(if mac_symbols { "⇧" } else { "Shift" }.to_string());
                                }
                                if chord.meta {
                                    caps.push(if mac_symbols { "⌘" } else { "Meta" }.to_string());
                                }
                                let keycap = if mac_symbols {
                                    match chord.key.as_str() {
                                        "Enter" => "↵",
                                        "Tab" => "⇥",
                                        "Space" => "␣",
                                        "Backspace" => "⌫",
                                        "Delete" => "⌦",
                                        "Escape" => "⎋",
                                        "ArrowUp" => "↑",
                                        "ArrowDown" => "↓",
                                        "ArrowLeft" => "←",
                                        "ArrowRight" => "→",
                                        other => other,
                                    }
                                    .to_string()
                                } else {
                                    chord.key.clone()
                                };
                                caps.push(keycap);
                                rsx! { KeySequence { keys: caps } }
                            }
                        }
                    } else {
                        span { class: "truncate text-muted-foreground", "{resolved_placeholder}" }
                    }
                }
                if has_value && !disabled {
                    if let Some(clear_handler) = on_clear {
                        button {
                            r#type: "button",
                            aria_label: "{resolved_clear}",
                            title: "{resolved_clear}",
                            "data-vmux-key-recorder-clear": "",
                            class: "flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                            onclick: move |_| {
                                recording.set(false);
                                clear_handler.call(());
                            },
                            LineIconView { icon: LineIcon::X, class: "size-3.5".to_string() }
                        }
                    }
                }
            }
            if let Some(conflict_info) = conflict {
                {
                    let banner_text = if conflict_info.message.is_empty() {
                        conflict_info.command_label.clone()
                    } else {
                        conflict_info.message.clone()
                    };
                    rsx! {
                        div {
                            role: "alert",
                            "data-vmux-key-conflict": "{conflict_info.command_id}",
                            class: "flex items-center gap-1.5 rounded-md border border-warning-border bg-warning-subtle px-2.5 py-1.5 text-ui-xs text-warning",
                            LineIconView { icon: LineIcon::AlertCircle, class: "size-3.5 shrink-0".to_string() }
                            span { class: "min-w-0 truncate", "{banner_text}" }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn ChordRenderFixture(chord: RecordedChord, mac_symbols: bool) -> Element {
        rsx! {
            KeyRecorder {
                value: Some(chord),
                mac_symbols,
                on_record: EventHandler::new(|_| {}),
            }
        }
    }

    #[test]
    fn recorded_chord_normalizes_keys_ignores_lone_modifiers_and_formats_keycaps() {
        assert!(RecordedChord::try_from((&Key::Meta, Modifiers::META)).is_err());
        assert!(RecordedChord::try_from((&Key::Shift, Modifiers::SHIFT)).is_err());

        let chord = RecordedChord::try_from((
            &Key::Character("k".into()),
            Modifiers::META | Modifiers::SHIFT,
        ))
        .expect("normalized chord");
        assert_eq!(chord.to_string(), "Shift+Meta+K");

        let mut mac_dom = VirtualDom::new_with_props(
            ChordRenderFixture,
            ChordRenderFixtureProps {
                chord: chord.clone(),
                mac_symbols: true,
            },
        );
        mac_dom.rebuild_in_place();
        let mac_html = dioxus_ssr::render(&mac_dom);
        assert!(
            mac_html.contains("⇧") && mac_html.contains("⌘") && mac_html.contains(">K<"),
            "{mac_html}"
        );

        let mut text_dom = VirtualDom::new_with_props(
            ChordRenderFixture,
            ChordRenderFixtureProps {
                chord,
                mac_symbols: false,
            },
        );
        text_dom.rebuild_in_place();
        let text_html = dioxus_ssr::render(&text_dom);
        assert!(
            text_html.contains("Shift") && text_html.contains("Meta") && text_html.contains(">K<"),
            "{text_html}"
        );

        let space = RecordedChord::try_from((&Key::Character(" ".into()), Modifiers::CONTROL))
            .expect("space chord");
        assert_eq!(space.to_string(), "Ctrl+Space");
        let mut space_dom = VirtualDom::new_with_props(
            ChordRenderFixture,
            ChordRenderFixtureProps {
                chord: space,
                mac_symbols: true,
            },
        );
        space_dom.rebuild_in_place();
        let space_html = dioxus_ssr::render(&space_dom);
        assert!(
            space_html.contains("⌃") && space_html.contains("␣"),
            "{space_html}"
        );
    }

    #[component]
    fn KeyRecorderFixture() -> Element {
        let chord = RecordedChord {
            ctrl: false,
            alt: false,
            shift: false,
            meta: true,
            key: "/".into(),
        };
        rsx! {
            KeyRecorder {
                value: Some(chord),
                conflict: Some(KeyRecorderConflict {
                    command_id: "help.shortcuts".into(),
                    command_label: "Show Keyboard Shortcuts".into(),
                    message: "Already bound to Show Keyboard Shortcuts".into(),
                }),
                on_record: EventHandler::new(|_| {}),
                on_clear: EventHandler::new(|_| {}),
            }
        }
    }

    #[test]
    fn key_recorder_renders_kbd_keycaps_clear_button_and_conflict_alert() {
        let mut dom = VirtualDom::new(KeyRecorderFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("<kbd"), "{html}");
        assert!(html.contains("⌘"), "{html}");
        assert!(html.contains("/"), "{html}");
        assert!(html.contains("data-vmux-key-recorder-clear"), "{html}");
        assert!(html.contains("role=\"alert\""), "{html}");
        assert!(
            html.contains("data-vmux-key-conflict=\"help.shortcuts\""),
            "{html}"
        );
    }
}
