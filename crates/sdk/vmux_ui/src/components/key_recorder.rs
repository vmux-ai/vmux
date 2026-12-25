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

impl RecordedChord {
    pub fn is_empty(&self) -> bool {
        self.key.is_empty()
    }

    pub fn is_cancel_key(key: &Key, modifiers: Modifiers) -> bool {
        matches!(key, Key::Escape) && modifiers.is_empty()
    }

    pub fn is_clear_key(key: &Key, modifiers: Modifiers) -> bool {
        matches!(key, Key::Backspace | Key::Delete) && modifiers.is_empty()
    }

    pub fn from_key(key: &Key, modifiers: Modifiers) -> Option<Self> {
        let normalized = Self::normalize_key(key)?;
        Some(Self {
            ctrl: modifiers.contains(Modifiers::CONTROL),
            alt: modifiers.contains(Modifiers::ALT),
            shift: modifiers.contains(Modifiers::SHIFT),
            meta: modifiers.contains(Modifiers::META),
            key: normalized,
        })
    }

    pub fn keycaps(&self, mac_symbols: bool) -> Vec<String> {
        let mut caps = Vec::with_capacity(5);
        if self.ctrl {
            caps.push(if mac_symbols { "⌃" } else { "Ctrl" }.to_string());
        }
        if self.alt {
            caps.push(if mac_symbols { "⌥" } else { "Alt" }.to_string());
        }
        if self.shift {
            caps.push(if mac_symbols { "⇧" } else { "Shift" }.to_string());
        }
        if self.meta {
            caps.push(if mac_symbols { "⌘" } else { "Meta" }.to_string());
        }
        if !self.key.is_empty() {
            caps.push(Self::display_keycap(&self.key, mac_symbols));
        }
        caps
    }

    fn normalize_key(key: &Key) -> Option<String> {
        match key {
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
            | Key::Unidentified => None,
            Key::Character(raw) => {
                if raw == " " {
                    return Some("Space".to_string());
                }
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return None;
                }
                let mut chars = trimmed.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) if ch.is_ascii_alphabetic() => {
                        Some(ch.to_ascii_uppercase().to_string())
                    }
                    _ => Some(trimmed.to_string()),
                }
            }
            other => Some(other.to_string()),
        }
    }

    fn display_keycap(key: &str, mac_symbols: bool) -> String {
        if !mac_symbols {
            return key.to_string();
        }
        match key {
            "Enter" => "↵".to_string(),
            "Tab" => "⇥".to_string(),
            "Space" => "␣".to_string(),
            "Backspace" => "⌫".to_string(),
            "Delete" => "⌦".to_string(),
            "Escape" => "⎋".to_string(),
            "ArrowUp" => "↑".to_string(),
            "ArrowDown" => "↓".to_string(),
            "ArrowLeft" => "←".to_string(),
            "ArrowRight" => "→".to_string(),
            other => other.to_string(),
        }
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
    let has_value = value.as_ref().is_some_and(|chord| !chord.is_empty());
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
                        if RecordedChord::is_cancel_key(&key, modifiers) {
                            recording.set(false);
                            if let Some(handler) = on_cancel {
                                handler.call(());
                            }
                            return;
                        }
                        if RecordedChord::is_clear_key(&key, modifiers) {
                            recording.set(false);
                            if let Some(handler) = on_clear {
                                handler.call(());
                            }
                            return;
                        }
                        if let Some(chord) = RecordedChord::from_key(&key, modifiers) {
                            recording.set(false);
                            on_record.call(chord);
                        }
                    },
                    if is_recording {
                        span { class: "truncate text-primary", "{resolved_hint}" }
                        Kbd { label: "Esc".to_string() }
                    } else if let Some(chord) = value {
                        if chord.is_empty() {
                            span { class: "truncate text-muted-foreground", "{resolved_placeholder}" }
                        } else {
                            KeySequence { keys: chord.keycaps(mac_symbols) }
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

    #[test]
    fn recorded_chord_normalizes_keys_ignores_lone_modifiers_and_formats_keycaps() {
        assert!(RecordedChord::from_key(&Key::Meta, Modifiers::META).is_none());
        assert!(RecordedChord::from_key(&Key::Shift, Modifiers::SHIFT).is_none());
        assert!(RecordedChord::is_cancel_key(
            &Key::Escape,
            Modifiers::empty()
        ));
        assert!(!RecordedChord::is_cancel_key(&Key::Escape, Modifiers::META));
        assert!(RecordedChord::is_clear_key(
            &Key::Backspace,
            Modifiers::empty()
        ));

        let chord = RecordedChord::from_key(
            &Key::Character("k".into()),
            Modifiers::META | Modifiers::SHIFT,
        )
        .expect("normalized chord");
        assert_eq!(chord.to_string(), "Shift+Meta+K");
        assert_eq!(chord.keycaps(true), vec!["⇧", "⌘", "K"]);
        assert_eq!(chord.keycaps(false), vec!["Shift", "Meta", "K"]);

        let space = RecordedChord::from_key(&Key::Character(" ".into()), Modifiers::CONTROL)
            .expect("space chord");
        assert_eq!(space.to_string(), "Ctrl+Space");
        assert_eq!(space.keycaps(true), vec!["⌃", "␣"]);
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
