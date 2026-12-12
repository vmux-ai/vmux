use crate::cn::cn;
use dioxus::prelude::*;

#[derive(Clone, Copy)]
struct OtpSanitizer {
    length: usize,
    numeric_only: bool,
}

impl OtpSanitizer {
    fn clean(self, raw: &str) -> String {
        raw.chars()
            .filter(|ch| {
                if self.numeric_only {
                    ch.is_ascii_digit()
                } else {
                    ch.is_ascii_alphanumeric()
                }
            })
            .map(|ch| ch.to_ascii_uppercase())
            .take(self.length)
            .collect()
    }
}

#[component]
pub fn OtpInput(
    value: String,
    on_change: EventHandler<String>,
    #[props(default = 6)] length: usize,
    #[props(default = true)] numeric_only: bool,
    #[props(default)] disabled: bool,
    #[props(default)] invalid: bool,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
) -> Element {
    let slot_count = length.clamp(1, 12);
    let sanitizer = OtpSanitizer {
        length: slot_count,
        numeric_only,
    };
    let normalized = sanitizer.clean(&value);
    let chars: Vec<char> = normalized.chars().collect();
    let active_slot = chars.len().min(slot_count - 1);
    let border_tone = if invalid {
        "border-destructive-border bg-destructive-subtle"
    } else {
        "border-control-border bg-control-bg"
    };

    rsx! {
        div {
            "data-slot": "otp-input",
            "data-disabled": disabled.then_some("true"),
            "data-invalid": invalid.then_some("true"),
            class: cn(["relative inline-flex items-center gap-1.5", class.as_str()]),
            input {
                r#type: "text",
                inputmode: if numeric_only { "numeric" } else { "text" },
                autocomplete: "one-time-code",
                disabled,
                value: "{normalized}",
                aria_label: (!aria_label.is_empty()).then_some(aria_label),
                aria_invalid: invalid.then_some("true"),
                class: "peer absolute inset-0 z-10 h-full w-full cursor-text opacity-0 disabled:cursor-not-allowed",
                onkeydown: move |event: KeyboardEvent| {
                    if disabled {
                        return;
                    }
                    let mods = event.modifiers();
                    if mods.contains(Modifiers::CONTROL)
                        || mods.contains(Modifiers::META)
                        || mods.contains(Modifiers::ALT)
                    {
                        return;
                    }
                    if let Key::Character(ref text) = event.key() {
                        let allowed = text.chars().all(|ch| {
                            if numeric_only {
                                ch.is_ascii_digit()
                            } else {
                                ch.is_ascii_alphanumeric()
                            }
                        });
                        if !allowed {
                            event.prevent_default();
                        }
                    }
                },
                oninput: move |event: FormEvent| {
                    if !disabled {
                        on_change.call(sanitizer.clean(&event.value()));
                    }
                },
            }
            for idx in 0..slot_count {
                {
                    let ch = chars.get(idx).copied();
                    let is_active = idx == active_slot && !disabled;
                    let slot_class = cn([
                        "flex h-10 w-9 items-center justify-center rounded-lg border font-mono text-sm font-semibold tabular-nums text-foreground shadow-xs transition-[border-color,box-shadow,background-color] duration-150",
                        border_tone,
                        if is_active {
                            "peer-focus-visible:border-control-border-focus peer-focus-visible:ring-2 peer-focus-visible:ring-ring/45 peer-focus:border-control-border-focus"
                        } else {
                            ""
                        },
                        if disabled { "opacity-45" } else { "" },
                    ]);
                    rsx! {
                        div {
                            key: "otp-slot-{idx}",
                            "aria-hidden": "true",
                            "data-slot": "otp-slot",
                            "data-filled": ch.is_some().then_some("true"),
                            class: slot_class,
                            if let Some(digit) = ch {
                                "{digit}"
                            }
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
    fn OtpDemo() -> Element {
        rsx! {
            OtpInput {
                aria_label: "Pairing code".to_string(),
                value: "482".to_string(),
                length: 6,
                on_change: move |_| {},
            }
        }
    }

    #[test]
    fn otp_input_renders_all_slots_and_autocomplete() {
        let mut dom = VirtualDom::new(OtpDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("autocomplete=\"one-time-code\""), "{html}");
        assert_eq!(html.matches("data-slot=\"otp-slot\"").count(), 6, "{html}");
        assert!(html.contains("value=\"482\""), "{html}");
    }
}
